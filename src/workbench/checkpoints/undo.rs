//! Returns the files of one turn to how they were before it, after one review.
use super::*;

const EDITED: &str = "changed since this turn";
const MIXED: &str = "also edited by something else during this turn";
const NO_COPY: &str = "changed, but has no copy";

#[derive(Debug, PartialEq)]
pub(crate) struct Undo {
    turn: (Uuid, usize),
    /// `before` is the file now and `after` what comes back. Deletions are last.
    steps: Vec<Change>,
    stay: Vec<(PathBuf, &'static str)>,
}

/// Compares the turn's copies with the files now. Writes nothing.
pub(in crate::workbench) fn plan(
    root: &Path,
    store: &Path,
    turn: (Uuid, usize),
) -> Result<Undo, String> {
    let data = journal(root, &location(root, store)?)?;
    let gone = "The checkpoints of this turn are gone. Nothing was changed.";
    let covered = data.turns.iter().find(|c| c.turn == turn).ok_or(gone)?;
    if !covered.whole {
        return Err("Some checkpoints of this turn are incomplete or were replaced, so its start is unknown. Nothing was changed.".into());
    }
    let uncopied = data.uncopied(turn);
    let (mut steps, mut stay) = (Vec::new(), Vec::new());
    for part in net(data.changes(turn)) {
        if uncopied.contains(part.path) {
            continue;
        }
        let now = look(root, part.path);
        let reason = match &now {
            _ if part.split => MIXED,
            Ok(now) if now.as_ref() == part.before => continue,
            Ok(now) if now.as_ref() == part.after => {
                steps.push(Change {
                    path: part.path.to_owned(),
                    before: part.after.cloned(),
                    after: part.before.cloned(),
                });
                continue;
            }
            _ => EDITED,
        };
        stay.push((part.path.to_owned(), reason));
    }
    stay.extend(uncopied.iter().map(|p| (p.to_path_buf(), NO_COPY)));
    stay.sort();
    stay.dedup();
    steps.sort_by_key(|s| s.after.is_none());
    if steps.is_empty() {
        let mut text = String::from("Nothing to undo. ");
        if stay.is_empty() {
            text.push_str("The files are already as they were before this turn.");
        } else {
            text.push_str("These files stay as they are:\n");
            list(&mut text, &stay);
        }
        return Err(text);
    }
    Ok(Undo { turn, steps, stay })
}
fn list(out: &mut String, stay: &[(PathBuf, &str)]) {
    for (path, reason) in stay {
        out.push_str(&format!("  {} · {reason}\n", plain(path)));
    }
}
fn files(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

impl Undo {
    pub(in crate::workbench) fn describe(&self) -> String {
        let mut out = format!(
            "Return {} to before this turn. Each is still exactly as the turn left it.\n",
            files(self.steps.len())
        );
        type Kind = fn(&Change) -> bool;
        let kinds: [(&str, Kind); 3] = [
            ("Change back", |s| s.before.is_some() && s.after.is_some()),
            ("Bring back, deleted by this turn", |s| s.before.is_none()),
            ("Delete, created by this turn", |s| s.after.is_none()),
        ];
        for (title, kind) in kinds {
            let steps = self.steps.iter().filter(|s| kind(s)).collect::<Vec<_>>();
            if !steps.is_empty() {
                out.push_str(&format!("\n{title}\n"));
                for step in steps {
                    out.push_str(&format!("  {}\n", step.path.display()));
                }
            }
        }
        if !self.stay.is_empty() {
            out.push_str("\nStay as they are\n");
            list(&mut out, &self.stay);
        }
        out.push_str("\nWorking files only. The Git index, commits, branch, chat and empty folders stay, and the model is not told. Files that something else changed while a command ran count as this turn’s. Recovery keeps a copy of what this removes until newer checkpoints replace it.\n\n− now / + after undo\n");
        let (diff, clipped) = diff(&net(self.steps.iter()));
        out.push_str(&diff);
        if clipped {
            out.push_str("Diff shortened. Every file is listed above.\n");
        }
        out
    }
    pub(in crate::workbench) fn apply(self, root: &Path, store: &Path) -> Result<(), String> {
        repository(root)?;
        let file = location(root, store)?;
        let _alone = lock(&file);
        if plan(root, store, self.turn)? != self {
            return Err("Something changed since this review. Nothing was undone. Choose Undo this turn again to see the files as they are now.".into());
        }
        let none = |e: String| format!("Nothing was undone. {e}");
        let (mut data, ready) = self.start(root, &file).map_err(none)?;
        let mut done = Vec::new();
        let mut fault = None;
        for (step, tmp) in ready {
            if let Err(e) = step.write(root, tmp) {
                fault = Some(format!("{}: {e}", step.path.display()));
                break;
            }
            done.push(step.path.clone());
        }
        let count = done.len();
        data.points[0].open = None;
        data.points[0].files.truncate(count);
        if count == 0 {
            data.points.remove(0);
        }
        if let Some(c) = data.turns.iter_mut().find(|c| c.turn == self.turn) {
            c.undone.retain(|p| !done.contains(p));
            c.undone.extend(done);
            c.cut &= fault.is_some();
        }
        let saved = data.save(&file);
        if let Some(e) = fault {
            return Err(if count == 0 {
                none(e)
            } else {
                format!(
                    "Undid {count} of {}, then stopped. {e} Choose Undo this turn again for the rest.",
                    files(self.steps.len())
                )
            });
        }
        saved
            .map_err(|e| format!("The files are back, but Molt could not note it in the chat. {e}"))
    }
    /// Keeps what this removes, and then writes every replacement beside its
    /// place. No project file changes yet.
    fn start(&self, root: &Path, file: &Path) -> Result<(Journal, Vec<Ready<'_>>), String> {
        let old = journal(root, file)?;
        let mut data = old.clone();
        // On disk before the first file with this ID exists. If Molt is killed,
        // that is how the next start knows which files are its own.
        let id = Uuid::new_v4();
        data.points.insert(
            0,
            Point {
                label: "Undo of a turn".into(),
                when: molt::now(),
                files: self.steps.clone(),
                skipped: 0,
                uncopied: Vec::new(),
                joined: 0,
                turn: None,
                undid: Some(self.turn),
                open: Some(id),
            },
        );
        data.trim();
        data.save(file)?;
        let steps = self.steps.iter().enumerate();
        let ready = steps
            .map(|(n, step)| Ok((step, step.prepare(root, Some(&waiting(id, n)))?)))
            .collect::<Result<Vec<_>, String>>();
        ready.map(|ready| (data, ready)).inspect_err(|_| {
            // Without room even for this, the next read closes the point.
            let _ = old.save(file);
        })
    }
}
type Ready<'a> = (&'a Change, Option<tempfile::NamedTempFile>);

/// The name of the file that waits to replace the one of step `n`.
fn waiting(id: Uuid, n: usize) -> String {
    format!(".molt-undo-{}-{n}.tmp", id.simple())
}
/// Closes the record of an undo that never finished, for example because Molt
/// was killed: notes which files are back, and deletes the ones that still
/// waited. Returns whether there was one. The caller makes sure that none runs.
pub(super) fn settle(root: &Path, data: &mut Journal) -> bool {
    // A folder that is away says nothing about its files.
    if root.canonicalize().as_deref().ok() != Some(root) {
        return false;
    }
    let mut found = false;
    let Journal { points, turns, .. } = data;
    points.retain_mut(|point| {
        let Some(id) = point.open.take() else {
            return true;
        };
        found = true;
        for (n, step) in point.files.iter().enumerate() {
            sweep(root, step, &waiting(id, n));
        }
        // Keep the copy of every file that is no longer as the turn left it.
        let all = point.files.len();
        let mut back = Vec::new();
        point.files.retain(|step| {
            let now = look(root, &step.path);
            if now.as_ref() == Ok(&step.after) {
                back.push(step.path.clone());
            }
            now.as_ref() != Ok(&step.before)
        });
        let cut = point.files.len() < all;
        if cut {
            point.label.push_str(", cut off");
        }
        if let Some(c) = turns.iter_mut().find(|c| Some(c.turn) == point.undid) {
            c.undone.retain(|p| !back.contains(p));
            c.undone.extend(back);
            c.cut = cut;
        }
        !point.files.is_empty()
    });
    found
}
/// Deletes the file that waited for one step. The name alone is not enough: it
/// must also hold what Molt was writing, as far as it got.
fn sweep(root: &Path, step: &Change, name: &str) {
    let Some(image) = step.after.as_ref().filter(|_| eligible(&step.path)) else {
        return;
    };
    // It waits in the nearest folder that existed then.
    let mut dir = root.to_owned();
    let mut below = step.path.parent().into_iter().flat_map(Path::components);
    loop {
        let full = dir.join(name);
        if matches!(bytes(&full), Ok(Some((b, _))) if image.text.as_bytes().starts_with(&b)) {
            let _ = fs::remove_file(full);
        }
        let Some(part) = below.next() else {
            return;
        };
        dir.push(part);
        if !dir
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && !linked(&m))
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fixture;
    use super::*;

    fn put(root: &Path, name: &str, text: &str) {
        let full = root.join(name);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }
    fn text(root: &Path, name: &str) -> Option<String> {
        fs::read_to_string(root.join(name)).ok()
    }
    impl Fixture {
        fn plan(&self, start: usize) -> Result<Undo, String> {
            plan(&self.root, &self.vault, (self.chat, start))
        }
        fn undo(&self, start: usize) -> Result<(), String> {
            self.plan(start)?.apply(&self.root, &self.vault)
        }
        fn turn(&self, start: usize) -> Turn {
            let file = location(&self.root, &self.vault).unwrap();
            let turns = turns(&journal(&self.root, &file).unwrap());
            turns.into_iter().find(|t| t.start == start).unwrap()
        }
    }

    #[test]
    fn a_turn_goes_back_as_a_whole_with_created_and_deleted_files() {
        let f = Fixture::new(&["a.txt", "kept.txt"]);
        let r = f.root.as_path();
        for name in ["old/deep/one.txt", "old/two é.txt"] {
            put(r, name, "tracked\n");
            run(r, &["add", "--", name]).unwrap();
        }
        // The person's own file, which Git does not know yet.
        put(r, "notes/draft.txt", "mine\n");
        put(r, "gone.txt", "mine too\n");
        let index = run(r, &["ls-files", "--stage"]).unwrap();
        f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            put(r, "new/mod.rs", "first\n");
            put(r, "notes/draft.txt", "changed\n");
        });
        f.command(0, 3, |r| {
            put(r, "new/mod.rs", "second\n");
            put(r, "brief.txt", "created and deleted\n");
            fs::remove_dir_all(r.join("old")).unwrap();
        });
        let turns = f.command(0, 5, |r| {
            fs::remove_file(r.join("brief.txt")).unwrap();
            fs::remove_file(r.join("gone.txt")).unwrap();
            put(r, "with space.txt", "x");
        });
        let turn = &turns[0];
        assert!(turn.whole && !turn.lost && turn.created == 2);
        assert_eq!(turn.files.len(), 7);
        assert!(
            turn.patch
                .contains("--- /dev/null\n+++ b/new/mod.rs\n@@ -0,0 +1,1 @@\n+second\n")
        );

        let undo = f.plan(0).unwrap();
        let review = undo.describe();
        assert!(review.starts_with("Return 7 files to before this turn."));
        for part in [
            "\nChange back\n  a.txt\n  notes/draft.txt\n",
            "\nBring back, deleted by this turn\n  gone.txt\n  old/deep/one.txt\n  old/two é.txt\n",
            "\nDelete, created by this turn\n  new/mod.rs\n  with space.txt\n",
            "-two\n+one\n",
            "-second\n",
            "+mine too\n",
        ] {
            assert!(review.contains(part), "{part}\n{review}");
        }
        assert!(!review.contains("Stay as they are") && !review.contains("kept.txt"));
        undo.apply(r, &f.vault).unwrap();
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
        assert_eq!(text(r, "notes/draft.txt").unwrap(), "mine\n");
        assert_eq!(text(r, "gone.txt").unwrap(), "mine too\n");
        assert_eq!(text(r, "old/deep/one.txt").unwrap(), "tracked\n");
        assert_eq!(text(r, "old/two é.txt").unwrap(), "tracked\n");
        assert!(text(r, "new/mod.rs").is_none() && text(r, "with space.txt").is_none());
        assert_eq!(run(r, &["ls-files", "--stage"]).unwrap(), index);
        let turn = f.turn(0);
        assert_eq!((turn.undone, turn.files.len()), (7, 7));
        // Nothing is left to do a second time.
        assert!(f.plan(0).unwrap_err().contains("already as they were"));

        // Recovery still has what the undo removed.
        let points = load(r, &f.vault).unwrap();
        assert_eq!(points[0].label, "Undo of a turn");
        let removed = points[0]
            .files
            .iter()
            .find(|c| c.path == Path::new("new/mod.rs"));
        removed.unwrap().restore(r, &f.vault).unwrap();
        assert_eq!(text(r, "new/mod.rs").unwrap(), "second\n");
        assert_eq!(f.turn(0).undone, 6);
        f.undo(0).unwrap();
        assert!(text(r, "new/mod.rs").is_none());
        assert_eq!(f.turn(0).undone, 7);
    }

    #[test]
    fn newer_edits_stay_and_an_edit_after_the_review_stops_everything() {
        let f = Fixture::new(&["a.txt", "b.txt", "c.txt"]);
        let r = f.root.as_path();
        f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            put(r, "b.txt", "two\n");
            put(r, "new.txt", "new\n");
            put(r, "other.txt", "new\n");
            fs::remove_file(r.join("c.txt")).unwrap();
        });
        put(r, "b.txt", "PERSON\n");
        put(r, "new.txt", "new\nPERSON\n");
        put(r, "c.txt", "PERSON\n");
        let undo = f.plan(0).unwrap();
        let review = undo.describe();
        for name in ["b.txt", "new.txt", "c.txt"] {
            assert!(review.contains(&format!("  {name} · changed since this turn\n")));
        }
        // Between the review and the click, any difference refuses the whole undo.
        let edits: [(&str, Option<&str>); 4] = [
            ("a.txt", Some("LATE\n")),
            ("other.txt", None),
            ("b.txt", Some("two\n")),
            ("c.txt", None),
        ];
        for (name, late) in edits {
            let before = text(r, name);
            match late {
                Some(late) => put(r, name, late),
                None => fs::remove_file(r.join(name)).unwrap(),
            }
            let names = ["a.txt", "b.txt", "c.txt", "new.txt", "other.txt"];
            let now = names.map(|n| text(r, n));
            let stale = Undo {
                turn: undo.turn,
                steps: undo.steps.clone(),
                stay: undo.stay.clone(),
            };
            let error = stale.apply(r, &f.vault).unwrap_err();
            assert!(error.contains("Nothing was undone"), "{error}");
            assert_eq!(names.map(|n| text(r, n)), now);
            assert_eq!(load(r, &f.vault).unwrap().len(), 1);
            put(r, name, &before.unwrap());
        }
        undo.apply(r, &f.vault).unwrap();
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
        assert!(text(r, "other.txt").is_none());
        for name in ["b.txt", "new.txt", "c.txt"] {
            assert!(text(r, name).unwrap().contains("PERSON"));
        }
        let turn = f.turn(0);
        assert_eq!((turn.undone, turn.files.len()), (2, 5));
        let error = f.plan(0).unwrap_err();
        assert!(error.starts_with("Nothing to undo.") && error.contains("c.txt · changed"));
    }

    #[test]
    fn a_file_that_was_there_before_is_never_called_new() {
        let f = Fixture::new(&["a.txt", "Upper.txt"]);
        let r = f.root.as_path();
        put(r, ".gitignore", "data.txt\n/cache/\n");
        put(r, "data.txt", "MINE\n");
        put(r, "cache/deep/kept.txt", "MINE\n");
        put(r, "nested/kept.txt", "MINE\n");
        run(&r.join("nested"), &["init"]).unwrap();
        run(r, &["add", "--", ".gitignore"]).unwrap();
        let turns = f.command(0, 1, |r| {
            // Git lists all of these only from now on.
            put(r, ".gitignore", "nothing\n");
            fs::remove_dir_all(r.join("nested/.git")).unwrap();
            fs::rename(r.join("Upper.txt"), r.join("upper.txt")).unwrap();
            run(r, &["add", "--all"]).unwrap();
            put(r, "real.txt", "new\n");
        });
        assert!(turns[0].lost);
        for name in [
            "data.txt",
            "cache/deep/kept.txt",
            "nested/kept.txt",
            ".gitignore",
        ] {
            assert!(turns[0].uncopied.iter().any(|n| n == name), "{name}");
        }
        f.undo(0).unwrap();
        assert!(text(r, "real.txt").is_none());
        for name in ["data.txt", "cache/deep/kept.txt", "nested/kept.txt"] {
            assert_eq!(text(r, name).unwrap(), "MINE\n", "{name}");
        }
        // Whatever the file system thinks of letter case, the text is still there.
        assert!(text(r, "Upper.txt").or(text(r, "upper.txt")).is_some());
    }

    #[test]
    fn long_turns_and_later_turns_undo_to_the_right_start() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let r = f.root.as_path();
        for n in 0..11 {
            f.command(0, 1 + n * 2, |r| {
                put(r, "a.txt", &format!("step {n}\n"));
                put(r, &format!("new {n}.txt"), "new\n");
            });
        }
        for n in 0..9 {
            f.command(100, 101 + n * 2, |r| {
                put(r, "a.txt", &format!("later {n}\n"));
                put(r, "new 3.txt", "later\n");
            });
        }
        // The older turn cannot take back what a later one changed again.
        let review = f.plan(0).unwrap().describe();
        assert!(review.contains("  a.txt · changed since this turn\n"));
        assert!(review.contains("  new 3.txt · changed since this turn\n"));
        f.undo(100).unwrap();
        assert_eq!(text(r, "a.txt").unwrap(), "step 10\n");
        assert_eq!(text(r, "new 3.txt").unwrap(), "new\n");
        f.undo(0).unwrap();
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
        let names = fs::read_dir(r).unwrap().count();
        assert_eq!(names, 3, "only .git, a.txt and b.txt are left");
    }

    #[test]
    fn joined_commands_keep_their_order_on_disk() {
        let f = Fixture::new(&["a.txt"]);
        let r = f.root.as_path();
        // Created by the turn, edited by the person, deleted by the turn.
        f.command(0, 1, |r| put(r, "new.txt", "turn\n"));
        put(r, "new.txt", "PERSON\n");
        f.command(0, 3, |r| fs::remove_file(r.join("new.txt")).unwrap());
        for n in 0..POINTS {
            f.command(0, 5 + n * 2, |r| put(r, "a.txt", &format!("step {n}\n")));
        }
        let points = load(r, &f.vault).unwrap();
        let kept = points.last().unwrap();
        let twice = kept.files.iter().filter(|c| c.path == Path::new("new.txt"));
        let twice = twice.map(|c| (c.before.is_some(), c.after.is_some()));
        assert!(kept.joined > 0 && twice.eq([(false, true), (true, false)]));
        // The same text again, but this file is the person's.
        put(r, "new.txt", "turn\n");
        let review = f.plan(0).unwrap().describe();
        let stays = "  new.txt · also edited by something else during this turn\n";
        assert!(review.contains(stays), "{review}");
        f.undo(0).unwrap();
        assert_eq!(text(r, "new.txt").unwrap(), "turn\n");
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
    }

    #[test]
    fn joined_commands_remember_an_edit_before_changes_that_cancel_out() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let r = f.root.as_path();
        f.command(0, 1, |r| put(r, "b.txt", "turn\n"));
        put(r, "b.txt", "PERSON\n");
        f.command(0, 3, |r| put(r, "b.txt", "other\n"));
        f.command(0, 5, |r| put(r, "b.txt", "PERSON\n"));
        for n in 0..POINTS {
            f.command(0, 7 + n * 2, |r| put(r, "a.txt", &format!("step {n}\n")));
        }
        put(r, "b.txt", "turn\n");
        let review = f.plan(0).unwrap().describe();
        let stays = "  b.txt · also edited by something else during this turn\n";
        assert!(review.contains(stays), "{review}");
        f.undo(0).unwrap();
        assert_eq!(text(r, "b.txt").unwrap(), "turn\n");
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
    }

    #[test]
    fn unclear_files_stay_and_an_unknown_start_refuses() {
        let f = Fixture::new(&["a.txt", "b.txt", "c.txt"]);
        let r = f.root.as_path();
        put(r, ".github/ci.yml", "old\n");
        put(r, "logo.png", "\0old");
        run(r, &["add", "--", ".github/ci.yml", "logo.png"]).unwrap();
        f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            put(r, "b.txt", "two\n");
            put(r, "c.txt", "two\n");
            put(r, ".github/ci.yml", "new and longer\n");
            put(r, "logo.png", "\0new and longer");
            put(r, "icon.png", "\0new");
        });
        // Not the turn's own edit, so its start is unclear for this file.
        put(r, "b.txt", "PERSON\n");
        f.command(0, 3, |r| {
            put(r, "b.txt", "PERSON\nthree\n");
            // Without a copy once, the file stays even if it is text again later.
            put(r, "c.txt", "\0binary");
        });
        f.command(0, 5, |r| put(r, "c.txt", "two\n"));
        let undo = f.plan(0).unwrap();
        let review = undo.describe();
        for line in [
            "  .github/ci.yml · changed, but has no copy\n",
            "  logo.png · changed, but has no copy\n",
            "  icon.png · changed, but has no copy\n",
            "  c.txt · changed, but has no copy\n",
            "  b.txt · also edited by something else during this turn\n",
        ] {
            assert!(review.contains(line), "{line}\n{review}");
        }
        undo.apply(r, &f.vault).unwrap();
        assert_eq!(text(r, "a.txt").unwrap(), "one\n");
        assert_eq!(text(r, "b.txt").unwrap(), "PERSON\nthree\n");
        assert_eq!(text(r, "c.txt").unwrap(), "two\n");
        assert!(r.join("icon.png").exists());

        // Another chat, another folder, and a journal from an older build.
        assert!(plan(r, &f.vault, (Uuid::new_v4(), 0)).is_err());
        f.write(10, 11, "again\n");
        let file = location(r, &f.vault).unwrap();
        let mut old: serde_json::Value = read_json(&file).unwrap();
        for turn in old["turns"].as_array_mut().unwrap() {
            turn.as_object_mut().unwrap().remove("whole").unwrap();
        }
        fs::write(&file, old.to_string()).unwrap();
        assert!(f.plan(10).unwrap_err().contains("its start is unknown"));
        forget(r, &f.vault, false).unwrap();
        assert!(f.plan(10).unwrap_err().contains("are gone"));
        assert_eq!(text(r, "a.txt").unwrap(), "again\n");
    }

    #[test]
    fn too_many_unlisted_names_turn_undo_off_but_never_stop_a_command() {
        let f = Fixture::new(&["a.txt"]);
        let r = f.root.as_path();
        let turns = f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            for n in 0..=UNCOPIED {
                put(r, &format!("{n}.bin"), "\0");
            }
        });
        assert!(turns[0].lost && !turns[0].whole);
        assert!(f.plan(0).is_err());
        // Text past the limit has no copy, before or after a command.
        for n in 0..50 {
            put(r, &format!("large {n:02}.txt"), &"x".repeat(100_000));
        }
        let turns = f.command(4, 5, |r| {
            put(r, "a.txt", "three\n");
            put(r, "large 00.txt", "small\n");
            put(r, "large 49.txt", "small\n");
        });
        let turn = turns.iter().find(|t| t.start == 4).unwrap();
        assert!(turn.whole && turn.lost);
        assert_eq!(turn.files, ["a.txt", "large 00.txt"]);
        assert_eq!(turn.uncopied, ["large 49.txt"]);
        // More names than Git may print here.
        let long = "n".repeat(200);
        for n in 0..1400 {
            put(r, &format!("{long}{n}.bin"), "\0");
        }
        let turns = f.command(8, 9, |r| put(r, "a.txt", "four\n"));
        let turn = turns.iter().find(|t| t.start == 8).unwrap();
        assert!(turn.lost && !turn.whole && turn.files == ["a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn links_modes_and_failures_leave_a_true_record() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let mode = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let r = f.root.as_path();
        put(r, "dir/in.txt", "one\n");
        run(r, &["add", "--", "dir/in.txt"]).unwrap();
        f.command(0, 1, |r| {
            mode(&r.join("a.txt"), 0o755);
            put(r, "b.txt", "two\n");
            put(r, "dir/in.txt", "two\n");
            put(r, "dir/new.txt", "new\n");
        });
        // The folder is a link now. Nothing behind it may change.
        let outside = f.vault.join("dir");
        fs::rename(r.join("dir"), &outside).unwrap();
        symlink(&outside, r.join("dir")).unwrap();
        let undo = f.plan(0).unwrap();
        assert!(undo.describe().contains("  dir/in.txt · changed since"));
        undo.apply(r, &f.vault).unwrap();
        let bits = r.join("a.txt").metadata().unwrap().permissions().mode();
        assert_eq!(bits & 0o777, 0o644);
        assert_eq!(text(&outside, "in.txt").unwrap(), "two\n");
        assert_eq!(text(&outside, "new.txt").unwrap(), "new\n");
        fs::remove_file(r.join("dir")).unwrap();
        fs::rename(&outside, r.join("dir")).unwrap();
        f.undo(0).unwrap();
        assert_eq!(f.turn(0).undone, 4);

        // Root can write anywhere, so the rest needs an ordinary user, as in CI.
        mode(&f.vault, 0o500);
        let ordinary = fs::write(f.vault.join("probe"), "").is_err();
        mode(&f.vault, 0o700);
        if !ordinary {
            return;
        }
        f.command(4, 5, |r| {
            put(r, "b.txt", "three\n");
            put(r, "dir/new.txt", "new\n");
        });
        // No room for the copy: change nothing.
        mode(&f.vault, 0o500);
        let error = f.undo(4).unwrap_err();
        mode(&f.vault, 0o700);
        assert!(error.starts_with("Nothing was undone."), "{error}");
        assert_eq!(text(r, "b.txt").unwrap(), "three\n");
        assert_eq!(f.turn(4).undone, 0);
        // Half-way: say how far it came, and finish later.
        mode(&r.join("dir"), 0o500);
        let error = f.undo(4).unwrap_err();
        mode(&r.join("dir"), 0o700);
        assert!(error.starts_with("Undid 1 of 2 files, then stopped. dir/new.txt"));
        assert_eq!(text(r, "b.txt").unwrap(), "one\n");
        assert_eq!(f.turn(4).undone, 1);
        assert_eq!(load(r, &f.vault).unwrap()[0].files.len(), 1);
        f.undo(4).unwrap();
        assert!(text(r, "dir/new.txt").is_none());
        assert_eq!(f.turn(4).undone, 2);
    }

    /// Everything in the project except Git's folder, in order.
    fn names(root: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut dirs = vec![root.to_owned()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(root).unwrap().to_owned();
                if name == Path::new(".git") {
                    continue;
                }
                if path.is_dir() && !path.is_symlink() {
                    dirs.push(path);
                } else {
                    found.push(name.to_str().unwrap().replace('\\', "/"));
                }
            }
        }
        found.sort();
        found
    }
    impl Fixture {
        /// Leaves an undo as a kill would after `count` files, and returns the
        /// temporary files that still wait.
        fn kill(&self, start: usize, count: usize) -> Vec<PathBuf> {
            let undo = self.plan(start).unwrap();
            let file = location(&self.root, &self.vault).unwrap();
            let (_, ready) = undo.start(&self.root, &file).unwrap();
            let mut left = Vec::new();
            for (n, (step, tmp)) in ready.into_iter().enumerate() {
                if n < count {
                    step.write(&self.root, tmp).unwrap();
                } else if let Some(tmp) = tmp {
                    left.push(tmp.keep().unwrap().1);
                }
            }
            left
        }
    }

    #[test]
    fn an_undo_that_was_killed_is_noted_and_cleaned_up_at_any_point() {
        let files = ["a.txt", "b.txt", "locked.txt"];
        // Two edits, one of them to a read-only file, a deleted folder and two
        // new files. The kill comes after each number of them.
        for count in 0..=5 {
            let f = Fixture::new(&files);
            let r = f.root.as_path();
            put(r, "old/deep/one é.txt", &"é".repeat(9_000));
            run(r, &["add", "--", "old"]).unwrap();
            // Windows drops the read-only mark when a file takes its place.
            let lock = |on: bool| {
                if cfg!(windows) {
                    return;
                }
                let path = r.join("locked.txt");
                let mut bits = path.metadata().unwrap().permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                bits.set_readonly(on);
                fs::set_permissions(path, bits).unwrap();
            };
            lock(true);
            let before = names(r);
            f.command(0, 1, |r| {
                lock(false);
                put(r, "a.txt", "two\n");
                put(r, "locked.txt", "two\n");
                fs::remove_dir_all(r.join("old")).unwrap();
                put(r, "new/one.txt", "new\n");
                put(r, "two.txt", "new\n");
            });
            // The person's own files, one with a name like Molt's.
            put(r, ".tmpA1b2C3", "one\n");
            put(r, ".molt-undo-mine-0.tmp", "one\n");
            assert_eq!(f.turn(0).files.len(), 5);
            let left = f.kill(0, count);
            assert_eq!(left.len(), 3_usize.saturating_sub(count));
            assert!(left.iter().all(|p| p.exists()));
            assert_eq!(f.turn(0).undone, 0, "nothing noted yet");

            let turns = turns(&settled(r, &f.vault).unwrap());
            assert!(left.iter().all(|p| !p.exists()), "{count}: {left:?}");
            let turn = &turns[0];
            assert_eq!((turn.undone, turn.cut), (count, count < 5));
            let points = load(r, &f.vault).unwrap();
            let kept = points.iter().find(|p| p.undid.is_some());
            assert_eq!(kept.map_or(0, |p| p.files.len()), count);
            assert!(kept.is_none_or(|p| p.label.ends_with(", cut off") == (count < 5)));
            // Settled once. Reading again changes nothing.
            let file = location(r, &f.vault).unwrap();
            let saved = fs::read(&file).unwrap();
            load(r, &f.vault).unwrap();
            assert_eq!(fs::read(&file).unwrap(), saved);

            if count < 5 {
                f.undo(0).unwrap();
            }
            let turn = f.turn(0);
            assert_eq!((turn.undone, turn.files.len(), turn.cut), (5, 5, false));
            assert_eq!(text(r, "locked.txt").unwrap(), "one\n");
            let bits = r.join("locked.txt").metadata().unwrap().permissions();
            assert!(bits.readonly() || cfg!(windows));
            let mut after = before.clone();
            after.extend([".molt-undo-mine-0.tmp".into(), ".tmpA1b2C3".into()]);
            after.sort();
            assert_eq!(names(r), after, "{count}");
            lock(false);
        }
    }

    #[test]
    fn cleaning_up_after_a_kill_deletes_only_what_molt_wrote() {
        let f = Fixture::new(&["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
        let r = f.root.as_path();
        f.command(0, 1, |r| {
            for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"] {
                put(r, name, "two\n");
            }
        });
        let left = f.kill(0, 1);
        assert_eq!(left.len(), 4);
        // Half-written, changed by someone else, longer, and a folder.
        fs::write(&left[0], "on").unwrap();
        fs::write(&left[1], "mine\n").unwrap();
        fs::write(&left[2], "one\nand more\n").unwrap();
        fs::remove_file(&left[3]).unwrap();
        fs::create_dir(&left[3]).unwrap();
        // Edits after the kill: one to a file that was back, one to another.
        put(r, "a.txt", "PERSON\n");
        put(r, "e.txt", "PERSON\n");
        let turns = turns(&settled(r, &f.vault).unwrap());
        let there = left.iter().map(|p| p.exists()).collect::<Vec<_>>();
        assert_eq!(there, [false, true, true, true]);
        assert_eq!(fs::read_to_string(&left[1]).unwrap(), "mine\n");
        assert_eq!((turns[0].undone, turns[0].cut), (0, true));
        // What the undo replaced in an edited file keeps its copy.
        let points = load(r, &f.vault).unwrap();
        let kept = points[0].files.iter().map(|c| c.path.clone());
        assert_eq!(
            kept.collect::<Vec<_>>(),
            [Path::new("a.txt"), Path::new("e.txt")]
        );
        f.undo(0).unwrap();
        for name in ["a.txt", "e.txt"] {
            assert_eq!(text(r, name).unwrap(), "PERSON\n");
        }
        assert_eq!((f.turn(0).undone, f.turn(0).cut), (3, false));
    }

    #[test]
    fn a_folder_that_is_away_keeps_its_unfinished_undo() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let r = f.root.as_path();
        f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            put(r, "b.txt", "two\n");
        });
        let left = f.kill(0, 1);
        let away = r.with_extension("away");
        fs::rename(r, &away).unwrap();
        settled(r, &f.vault).unwrap();
        fs::rename(&away, r).unwrap();
        assert!(left[0].exists() && !f.turn(0).cut);
        // The next command settles it too, so its own changes stay apart.
        let turns = f.command(4, 5, |r| put(r, "b.txt", "three\n"));
        assert!(!left[0].exists());
        assert!(turns[0].cut && turns[0].undone == 1);
        assert_eq!((turns[1].files.len(), turns[1].lost), (1, false));
    }

    #[test]
    fn nothing_changes_when_a_replacement_cannot_be_prepared() {
        let f = Fixture::new(&["a.txt", "b.txt"]);
        let r = f.root.as_path();
        for n in 0..POINTS {
            f.write(n * 4, n * 4 + 1, &format!("{n}\n"));
        }
        let start = (POINTS - 1) * 4;
        let mut undo = f.plan(start).unwrap();
        // Not as the review saw it, so the second replacement is refused.
        let mut other = undo.steps[0].clone();
        other.path = "b.txt".into();
        undo.steps.push(other);
        let file = location(r, &f.vault).unwrap();
        let (saved, files) = (fs::read(&file).unwrap(), names(r));
        assert!(undo.start(r, &file).is_err());
        // Not even the oldest checkpoint gave way.
        assert_eq!(fs::read(&file).unwrap(), saved);
        assert_eq!(names(r), files);
    }

    #[test]
    fn older_builds_can_still_read_a_journal_with_created_files() {
        let f = Fixture::new(&["a.txt"]);
        f.command(0, 1, |r| {
            put(r, "a.txt", "two\n");
            put(r, "new.txt", "new\n");
        });
        f.undo(0).unwrap();
        // The fields of a change as builds before this one require them.
        #[derive(Deserialize)]
        struct Old {
            points: Vec<OldPoint>,
        }
        #[derive(Deserialize)]
        struct OldPoint {
            files: Vec<OldChange>,
        }
        #[derive(Deserialize)]
        struct OldChange {
            path: PathBuf,
            before: Image,
            after: Option<Image>,
        }
        let old: Old = read_json(&location(&f.root, &f.vault).unwrap()).unwrap();
        let turn = &old.points[1].files;
        assert!(turn.len() == 1 && turn[0].path == Path::new("a.txt"));
        assert!(turn[0].before.text == "one\n" && turn[0].after.is_some());
    }
}
