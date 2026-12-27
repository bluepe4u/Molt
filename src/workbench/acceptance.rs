//! All projects, remotes (none), storage and provider replies are test-local.
use super::*;
use crate::{
    Chat, Molt, Store,
    agent::{Completion, Reply, Session},
};
use std::{fs, time::Instant};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    vault: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        let root = base.join("project one");
        let vault = base.join("vault");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&vault).unwrap();
        run(&root, &["init"]).unwrap();
        for (name, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
            ("commit.gpgsign", "false"),
            ("core.hooksPath", ".disabled-hooks"),
        ] {
            run(&root, &["config", "--local", name, value]).unwrap();
        }
        fs::write(root.join("text.txt"), "one\n").unwrap();
        fs::write(root.join(".gitignore"), "ignored.tmp\n").unwrap();
        run(&root, &["add", "--", "text.txt", ".gitignore"]).unwrap();
        run(&root, &["commit", "-m", "seed"]).unwrap();
        Self {
            _temp: tmp,
            root,
            vault,
        }
    }
    fn task(&self, task: &str) -> Tree {
        Tree {
            parent: self.root.clone(),
            origin: None,
            task: task.into(),
        }
    }
    fn capture(&self) -> Capture {
        Capture::begin(
            &self.root,
            &self.vault,
            "Test · call 1".into(),
            &AtomicBool::new(false),
        )
        .unwrap()
    }
}
#[test]
fn checkpoint_exclusions_restore_stale_delete_and_forget() {
    let f = Fixture::new();
    let r = &f.root;
    let file = r.join("text.txt");
    let erased = r.join("deleted.txt");
    fs::write(&erased, "before deletion").unwrap();
    for name in [
        ".env",
        "account.pem",
        "credentials.json",
        "private_key.txt",
        "Service-Account.json",
        "untracked.txt",
    ] {
        fs::write(r.join(name), "excluded").unwrap();
    }
    fs::write(r.join("binary.dat"), [0, 3, 4]).unwrap();
    fs::write(
        r.join("fixture.txt"),
        "  -----BEGIN PRIVATE KEY-----\nsynthetic",
    )
    .unwrap();
    fs::write(r.join("big.txt"), vec![b'x'; 128 * 1024 + 1]).unwrap();
    run(
        r,
        &[
            "add",
            "-f",
            "--",
            "binary.dat",
            "big.txt",
            "deleted.txt",
            ".env",
            "account.pem",
            "credentials.json",
            "private_key.txt",
            "Service-Account.json",
            "fixture.txt",
        ],
    )
    .unwrap();
    assert!(Capture::begin(r, r, "invalid".into(), &AtomicBool::new(false)).is_err());
    assert!(Capture::begin(r, &f.vault, "stopped".into(), &AtomicBool::new(true)).is_err());
    let capture = f.capture();
    fs::write(&file, "two\n").unwrap();
    fs::remove_file(&erased).unwrap();
    fs::write(r.join(".env"), "changed").unwrap();
    fs::write(r.join("untracked.txt"), "changed").unwrap();
    capture.finish().unwrap();
    let points = checkpoints::load(r, &f.vault).unwrap();
    let point = &points[0];
    // The untracked file is covered as well. A changed secret has no copy.
    assert_eq!(point.files.len(), 3);
    assert_eq!(point.files[2].path, Path::new("untracked.txt"));
    assert_eq!(point.uncopied, [Path::new(".env")]);
    assert_eq!(point.skipped, 9);
    let edit = &point.files[1];
    assert!(edit.preview().contains("- one\n+ two"));
    let deletion = &point.files[0];
    fs::write(&erased, "new occupant").unwrap();
    assert!(deletion.restore(r, &f.vault).is_err());
    fs::remove_file(&erased).unwrap();
    deletion.restore(r, &f.vault).unwrap();
    assert_eq!(fs::read_to_string(&erased).unwrap(), "before deletion");
    fs::write(&file, "newer").unwrap();
    assert!(edit.restore(r, &f.vault).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "newer");
    fs::write(&file, "two\n").unwrap();
    edit.restore(r, &f.vault).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "one\n");
    assert_eq!(fs::read_to_string(r.join(".env")).unwrap(), "changed");
    checkpoints::forget(r, &f.vault, false).unwrap();
    fs::write(&file, "two\n").unwrap();
    assert!(edit.restore(r, &f.vault).is_err());
    assert!(checkpoints::load(r, &f.vault).unwrap().is_empty());
}
#[cfg(unix)]
#[test]
fn restore_refuses_linked_parent_or_file() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let r = &f.root;
    let dir = r.join("source");
    fs::create_dir(&dir).unwrap();
    let path = dir.join("main.rs");
    fs::write(&path, "old").unwrap();
    run(r, &["add", "--", "source"]).unwrap();
    let capture = f.capture();
    fs::write(&path, "new").unwrap();
    capture.finish().unwrap();
    let points = checkpoints::load(r, &f.vault).unwrap();
    let edit = &points[0].files[0];
    let outside = f.vault.join("main.rs");
    fs::rename(&path, &outside).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(edit.restore(r, &f.vault).is_err());
    fs::remove_file(&path).unwrap();
    fs::remove_dir(&dir).unwrap();
    symlink(&f.vault, &dir).unwrap();
    assert!(edit.restore(r, &f.vault).is_err());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "new");
}
#[test]
fn hunk_review_is_exact_and_index_only() {
    let f = Fixture::new();
    let r = &f.root;
    let file = r.join("name [1].txt");
    let old = (0..25).map(|i| format!("line {i}\n")).collect::<String>();
    fs::write(&file, &old).unwrap();
    run(r, &["add", "--", "name [1].txt"]).unwrap();
    run(r, &["commit", "-m", "base"]).unwrap();
    let edited = old
        .replace("line 0\n", "first\n")
        .replace("line 24\n", "second\n");
    fs::write(&file, &edited).unwrap();
    let text = changes::diff(r, false).unwrap();
    let hunks = changes::hunks(&text);
    assert_eq!(hunks.len(), 2);
    let selected = |index| changes::Hunk::select(&text, hunks[index], false).unwrap();
    let stale = selected(0);
    let second = selected(1);
    assert!(!second.patch.contains("+first"));
    second.apply(r).unwrap();
    assert!(stale.apply(r).is_err());
    let cached = changes::diff(r, true).unwrap();
    assert!(cached.contains("+second"));
    assert!(!cached.contains("+first"));
    changes::Hunk::select(&cached, changes::hunks(&cached)[0], true)
        .unwrap()
        .apply(r)
        .unwrap();
    assert!(changes::diff(r, true).unwrap().is_empty());
    assert_eq!(fs::read_to_string(&file).unwrap(), edited);
    for xy in ["DD", "AU", "UD", "UA", "DU", "AA", "UU"] {
        assert!(changes::conflict(xy));
    }
    assert!(!changes::conflict("MM"));
}
#[test]
fn cleanup_refuses_unowned_dirty_ignored_hidden_and_moved_head() {
    let f = Fixture::new();
    let head = projects::commit(&f.root).unwrap();
    for name in ["-option", "../escape", "a/b", "", ".git", "a:b"] {
        assert!(f.task(name).path().is_err());
    }
    let mut tree = f.task("one");
    let root = tree.create(&head).unwrap();
    assert!(tree.create(&head).is_err());
    assert!(tree.remove(&f.root, &head).is_err());
    assert!(f.task("two").remove(&root, &head).is_err());
    for name in ["untracked.txt", "ignored.tmp"] {
        fs::write(root.join(name), "mine").unwrap();
        assert!(tree.remove(&root, &head).is_err());
        fs::remove_file(root.join(name)).unwrap();
    }
    run(&root, &["update-index", "--assume-unchanged", "text.txt"]).unwrap();
    assert!(tree.remove(&root, &head).is_err());
    run(
        &root,
        &["update-index", "--no-assume-unchanged", "text.txt"],
    )
    .unwrap();
    fs::write(root.join("text.txt"), "mine").unwrap();
    assert!(tree.remove(&root, &head).is_err());
    run(&root, &["commit", "-am", "rescue"]).unwrap();
    assert!(tree.remove(&root, &head).is_err());
    tree.remove(&root, &projects::commit(&root).unwrap())
        .unwrap();
    assert!(!root.exists());
    assert_eq!(
        run(&f.root, &["show", "molt/one:text.txt"]).unwrap(),
        "mine"
    );
}
fn propose(session: &mut Session, script: &str) {
    session.submit("offline task".into(), None);
    session.receive(Ok(Reply::Model(Completion::shell(script.to_owned(), 60))));
    assert!(session.review().is_some());
}
#[test]
fn two_chats_stop_one_restart_inspect_both_diffs_and_fork() {
    let f = Fixture::new();
    let ctx = Context::default();
    let mut app = Molt::new(&ctx, Some(f.root.clone()));
    app.store = Some(Store::open(&f.vault, ctx.clone()).unwrap().0);
    let head = projects::commit(&f.root).unwrap();
    for task in ["alpha", "beta"] {
        let mut tree = f.task(task);
        let path = tree.create(&head).unwrap();
        app.complete_write(&ctx, f.root.clone(), Ok(Effect::Created(path, tree)));
        app.select(app.chats[0].id);
    }
    assert_eq!(app.chats.len(), 3);
    for idx in [1, 2] {
        let chat = &mut app.chats[idx];
        chat.checkpoint = true;
        let script = if cfg!(windows) {
            format!(
                "Set-Content -Encoding Ascii text.txt task{idx}{}",
                if idx == 1 {
                    "; Start-Sleep -Seconds 40"
                } else {
                    ""
                }
            )
        } else {
            format!(
                "echo task{idx} > text.txt{}",
                if idx == 1 { "; sleep 40" } else { "" }
            )
        };
        propose(&mut chat.session, &script);
        assert!(chat.session.fork().is_none());
        assert!(chat.session.approve(2).is_none());
    }
    app.select(app.chats[1].id);
    let job = app.chats[1].session.approve(1).unwrap();
    app.launch(&ctx, app.active, job);
    assert!(app.writer());
    app.new_chat(app.session().cwd().to_owned());
    assert!(app.writer());
    app.select(app.chats[2].id);
    assert!(!app.writer());
    assert!(app.session().review().unwrap().command.contains("task2"));
    let job = app.chats[2].session.approve(1).unwrap();
    app.launch(&ctx, app.active, job);
    let end = Instant::now() + Duration::from_secs(30);
    app.select(app.chats[1].id);
    while !fs::read_to_string(app.session().cwd().join("text.txt"))
        .unwrap_or_default()
        .contains("task1")
    {
        assert!(Instant::now() < end, "first shell did not write");
        thread::sleep(Duration::from_millis(25));
    }
    app.stop();
    app.select(app.chats[2].id);
    while !app.workers.is_empty() {
        app.poll(&ctx);
        assert!(Instant::now() < end);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.chats[1].session.history.last().unwrap().text, "Stopped");
    assert!(
        app.session()
            .history
            .iter()
            .any(|e| e.role == crate::agent::Role::Output)
    );
    app.fork_chat(app.chats[2].id);
    assert_ne!(app.active, app.chats[2].id);
    assert_eq!(app.session().meter.calls, 0);
    assert!(app.session().usage.is_empty());
    assert!(!app.chats[&app.active].checkpoint);
    assert_eq!(
        app.session().context_len(),
        app.chats[2].session.context_len()
    );
    drop(app);
    let (_store, mut saved) = Store::open(&f.vault, ctx).unwrap();
    for idx in [1, 2] {
        let chat = &mut saved.chats[idx];
        assert!(!chat.checkpoint);
        assert!(chat.session.approve(1).is_none());
        let tree = chat.tree.as_ref().unwrap();
        let root = chat.session.cwd();
        assert_eq!(tree.path().unwrap(), root);
        let Data::Text(diff) = query(root, &View::Diff(false)).unwrap() else {
            panic!()
        };
        assert!(diff.contains(&format!("+task{idx}")));
        assert!(!diff.contains(&format!("+task{}", 3 - idx)));
        assert_eq!(checkpoints::load(root, &f.vault).unwrap()[0].files.len(), 1);
    }
    assert!(changes::diff(&f.root, false).unwrap().is_empty());
    assert!(
        !serde_json::to_string(&Chat::new(f.root.clone()))
            .unwrap()
            .contains("checkpoint")
    );
}

#[test]
fn interrupted_copy_is_durable_read_only_and_cannot_be_replaced() {
    let f = Fixture::new();
    drop(f.capture());
    fs::write(f.root.join("text.txt"), "unexpected").unwrap();
    let saved = checkpoints::pending(&f.root, &f.vault).unwrap().unwrap();
    assert_eq!(saved.files().next(), Some((Path::new("text.txt"), "one\n")));
    let refused = Capture::begin(&f.root, &f.vault, "second".into(), &AtomicBool::new(false));
    // Recovery's button says "Discard interrupted copy…", so the way out uses that word.
    assert!(refused.is_err_and(|e| e.contains("discard the interrupted copy")));
    assert!(checkpoints::load(&f.root, &f.vault).unwrap().is_empty());
    checkpoints::forget(&f.root, &f.vault, true).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("text.txt")).unwrap(),
        "unexpected"
    );
    f.capture().finish().unwrap();
    assert!(checkpoints::pending(&f.root, &f.vault).unwrap().is_none());
}

#[test]
fn inbox_settles_a_clean_task_only_after_merge_to_original_parent_or_cleanup() {
    let f = Fixture::new();
    let ctx = Context::default();
    let mut app = Molt::new(&ctx, Some(f.root.clone()));
    let parent = app.active;
    let base = projects::commit(&f.root).unwrap();
    let source = run(&f.root, &["symbolic-ref", "--short", "HEAD"]).unwrap();
    let mut tree = f.task("topic");
    let root = tree.create(&base).unwrap();
    assert!(tree.merged_tip(&root).is_err(), "new branch is not a merge");
    fs::write(root.join("text.txt"), "topic change\n").unwrap();
    run(&root, &["commit", "-am", "task"]).unwrap();
    let tip = projects::commit(&root).unwrap();
    run(&f.root, &["checkout", "-b", "different", &tree.branch()]).unwrap();
    assert!(
        tree.merged_tip(&root).is_err(),
        "current checkout isn't the parent"
    );
    run(&f.root, &["checkout", source.trim()]).unwrap();
    run(&f.root, &["merge", "--ff-only", &tree.branch()]).unwrap();
    fs::write(root.join("not-done.txt"), "still working").unwrap();
    assert!(tree.merged_tip(&root).is_err());
    fs::remove_file(root.join("not-done.txt")).unwrap();
    let restored: Tree = serde_json::from_value(serde_json::to_value(&tree).unwrap()).unwrap();
    app.complete_write(
        &ctx,
        f.root.clone(),
        Ok(Effect::Created(root.clone(), restored)),
    );
    let task = app.active;
    app.new_chat(root.clone());
    let pin = app.active;
    app.chats[&pin].title = "reference".into();
    app.chats[&pin].pinned = true;
    app.select(parent);
    let end = Instant::now() + Duration::from_secs(15);
    while !app.chats[&task].settled {
        app.update_inbox(&ctx);
        assert!(Instant::now() < end, "no merge result");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.chats[&task].merged_tip.as_ref(), Some(&tip));
    assert!(app.chats[&pin].in_inbox() && root.exists());
    app.select(task);
    tree.remove(&root, &tip).unwrap();
    app.complete_write(&ctx, root, Ok(Effect::Removed(tree)));
    assert!(app.chats[&task].settled && app.chats[&task].retired);
    assert!(app.chats[&pin].in_inbox() && app.chats[&pin].retired);
    assert_eq!(app.session().cwd(), f.root);
}

#[test]
fn missing_paths_and_invalid_branch_names_have_actionable_messages() {
    let f = Fixture::new();
    for path in ["denied.txt", "plan-only-52.txt", "missing/nested.txt"] {
        let Err(message) = query(&f.root, &View::Preview(path.into())) else {
            panic!()
        };
        assert!(message.contains("not found in this project") && !message.contains("os error"));
    }
    assert!(branch_error("bad branch").unwrap().contains("hyphens"));
    for name in [
        "", "-option", "HEAD", "a..b", "hi?", "a//b", ".bad", "a/.bad", "a.lock/b", "a@{1}", "a.",
        "a/", "a:b", "a\\b", "a\nb",
    ] {
        assert!(branch_error(name).is_some(), "{name}");
    }
    for name in ["deep-test", "feature/topic-2", "v0.8.0"] {
        assert!(branch_error(name).is_none());
        run(&f.root, &["check-ref-format", "--branch", name]).unwrap();
    }
    let action = Action::Git(vec!["switch".into(), "-c".into(), "deep-test".into()]);
    let effect = Write::start(&Context::default(), f.root.clone(), None, action)
        .finish()
        .unwrap()
        .unwrap();
    assert!(matches!(effect, Effect::Refresh(View::Branches)));
    let Data::Text(branches) = query(&f.root, &View::Branches).unwrap() else {
        panic!()
    };
    assert!(branches.lines().any(|line| line == "* deep-test"));
}
#[test]
fn private_files_are_never_copied_into_a_checkpoint() {
    let f = Fixture::new();
    let r = &f.root;
    fs::create_dir(r.join("plans")).unwrap();
    for name in ["plans/a.txt", "notes.txt"] {
        fs::write(r.join(name), "hush before\n").unwrap();
    }
    run(r, &["add", "--", "plans", "notes.txt"]).unwrap();
    // Neither is a private file that Git does not track yet.
    fs::write(r.join("plans/new.txt"), "hush before\n").unwrap();
    fs::write(r.join(".moltignore"), "/Plans\nnotes.txt\n").unwrap();
    let copies = || {
        fs::read_dir(&f.vault)
            .unwrap()
            .map(|e| fs::read_to_string(e.unwrap().path()).unwrap())
            .collect::<String>()
    };
    let capture = f.capture();
    assert!(copies().contains("one") && !copies().contains("hush"));
    let private = [
        "notes.txt",
        "plans/a.txt",
        "plans/created.txt",
        "plans/new.txt",
    ];
    for name in private.iter().chain(&["text.txt"]) {
        fs::write(r.join(name), "hush after\n").unwrap();
    }
    // The command cannot take a file off the list to have it copied.
    fs::remove_file(r.join(".moltignore")).unwrap();
    capture.finish().unwrap();
    let points = checkpoints::load(r, &f.vault).unwrap();
    let paths = points[0].files.iter().map(|c| c.path.as_path());
    assert_eq!(paths.collect::<Vec<_>>(), [Path::new("text.txt")]);
    // The person still learns that they changed, and so did the list.
    let mut named = points[0].uncopied.clone();
    named.sort();
    assert_eq!(named[0], Path::new(".moltignore"));
    assert_eq!(named[1..], private.map(PathBuf::from));
    assert_eq!(copies().matches("hush").count(), 1);
    // A list that cannot be used stops the command, not the protection.
    fs::write(r.join(".moltignore"), "notes.txt\n!notes.txt\n").unwrap();
    let failed = Capture::begin(r, &f.vault, "broken".into(), &AtomicBool::new(false));
    assert!(failed.is_err_and(|e| e.starts_with(".moltignore, line 2: ")));
    assert!(!copies().contains("broken"));
}
#[test]
fn marking_a_file_changes_only_the_list_and_refuses_an_unusable_one() {
    let f = Fixture::new();
    let r = &f.root;
    let list = r.join(".moltignore");
    let mark = |path: &str, folder, private| {
        Action::Private(Mark {
            path: path.into(),
            folder,
            private,
            back: View::Changes,
        })
        .apply(r, None)
        .map(|_| ())
    };
    mark("text.txt", false, true).unwrap();
    let text = fs::read_to_string(&list).unwrap();
    assert!(text.starts_with("# ") && text.ends_with("\n/text.txt\n"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Readable like any project file, then left as the person set it.
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&list), mode(&r.join("text.txt")));
        fs::set_permissions(&list, fs::Permissions::from_mode(0o600)).unwrap();
        mark("plans", true, true).unwrap();
        assert_eq!(mode(&list), 0o600);
        mark("plans", true, false).unwrap();
    }
    assert_eq!(fs::read_to_string(&list).unwrap(), text);
    let private = files::Private::load(r).unwrap();
    assert!(private.listed(Path::new("text.txt")));
    mark("text.txt", false, false).unwrap();
    assert!(!fs::read_to_string(&list).unwrap().contains("text"));
    fs::write(&list, "?.txt\n").unwrap();
    assert!(mark("text.txt", false, true).is_err());
    assert_eq!(fs::read_to_string(&list).unwrap(), "?.txt\n");
    #[cfg(unix)]
    {
        let outside = f.vault.join("list");
        fs::write(&outside, "a.txt\n").unwrap();
        fs::remove_file(&list).unwrap();
        std::os::unix::fs::symlink(&outside, &list).unwrap();
        assert!(mark("text.txt", false, true).is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "a.txt\n");
    }
    // Nothing is left behind, and Git sees no other change.
    let status = run(r, &["status", "--porcelain"]).unwrap();
    assert_eq!(status, "?? .moltignore\n");
}
