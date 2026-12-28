//! Commands against real files the person marked private. No provider, no account.
#![cfg(unix)]
use molt::{
    agent::{Completion, Policy, Reply, Session},
    process::confine,
};
use std::{fs, os::unix::fs::symlink, path::Path, sync::atomic::AtomicBool};

const NOTE: &str = "[Molt: the person marked some paths private in .moltignore.";

/// A project with one private file, one private folder and one ordinary file.
fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let at = |name: &str| root.path().join(name);
    fs::create_dir_all(at("sub/plans/deep")).unwrap();
    for (name, text) in [
        ("sub/Notes.txt", "hush-file"),
        ("sub/plans/deep/a.md", "hush-folder"),
        ("open.txt", "open-text"),
        (".moltignore", "# mine\nnotes.txt\n/sub/plans/\n"),
    ] {
        fs::write(at(name), text).unwrap();
    }
    symlink("sub/Notes.txt", at("link")).unwrap();
    root
}
fn untouched(root: &Path) {
    let text = |name: &str| fs::read_to_string(root.join(name)).unwrap();
    assert_eq!(text("sub/Notes.txt"), "hush-file");
    assert_eq!(text("sub/plans/deep/a.md"), "hush-folder");
    assert_eq!(text(".moltignore"), "# mine\nnotes.txt\n/sub/plans/\n");
}
fn attempt(root: &Path, policy: Policy, script: &str) -> Result<String, String> {
    let stop = AtomicBool::new(false);
    let mut s = Session::new(root.canonicalize().unwrap());
    s.policy = policy;
    let ask = s.submit("task".into(), None);
    let proposal = ask.run_with(&stop, |_, _| Ok(Completion::shell(script.into(), 20)));
    let job = s.receive(proposal);
    let job = job.or_else(|| s.approve(s.review()?.call)).unwrap();
    assert!(job.running_shell());
    match job.run(&stop)? {
        Reply::Shell { output, .. } => Ok(output),
        _ => panic!("not a command"),
    }
}
fn run(root: &Path, script: &str) -> String {
    attempt(root, Policy::Manual, script).unwrap()
}
/// A computer without support has nothing to test, but a green CI run must mean
/// that the block was tried.
fn supported() -> bool {
    let yes = confine::available();
    let certain = cfg!(target_os = "macos") || std::env::var_os("CI").is_some();
    assert!(yes || !certain, "commands are not kept from private files");
    if !yes {
        eprintln!("NOT TESTED: this computer cannot keep commands from private files");
    }
    yes
}

#[test]
fn a_command_cannot_open_change_or_remove_private_files() {
    if !supported() {
        return;
    }
    for policy in [Policy::Manual, Policy::FullAccess] {
        let root = project();
        let out = attempt(
            root.path(),
            policy,
            r#"cat open.txt; echo written > new.txt; cat new.txt
            cat sub/Notes.txt; cat link; bash -c 'cat "$PWD/sub/Notes.txt"'; cat < sub/Notes.txt
            ls sub/plans; cat sub/plans/deep/a.md; cp -R sub copy; cat copy/Notes.txt copy/plans/deep/a.md
            chmod -R 700 copy; rm -rf copy
            echo x > sub/Notes.txt; echo x >> sub/plans/deep/a.md; echo x > sub/plans/new
            chmod 777 sub/Notes.txt sub/plans; cat sub/Notes.txt
            rm -rf sub/Notes.txt sub/plans; mv sub/Notes.txt moved; mv sub/plans moved2; rmdir moved2
            ln sub/Notes.txt hard; cat hard; ln -s sub/Notes.txt soft; cat soft
            mv sub other; cat other/Notes.txt other/plans/deep/a.md; mv other sub
            echo > .moltignore; rm -f .moltignore; mv .moltignore list
            exit 3"#,
        )
        .unwrap();
        assert!(!out.contains("hush"), "{out}");
        assert!(out.contains("open-textwritten\n"), "{out}");
        assert!(out.contains(NOTE), "{out}");
        untouched(root.path());
    }
}

#[test]
fn the_next_command_is_still_blocked_and_an_open_project_is_left_alone() {
    if !supported() {
        return;
    }
    let root = project();
    for _ in 0..2 {
        let out = run(root.path(), "cat sub/Notes.txt || cat open.txt");
        // The command got what it needed, so the model needs no explanation.
        assert!(out.contains("open-text") && !out.contains("hush") && !out.contains(NOTE));
    }
    // Taking the mark off is the person's way to give a command the file.
    fs::remove_file(root.path().join(".moltignore")).unwrap();
    let out = run(root.path(), "cat sub/Notes.txt; exit 3");
    assert!(out.contains("hush-file") && !out.contains(NOTE), "{out}");
}

#[test]
fn a_list_molt_cannot_use_stops_the_command() {
    if !supported() {
        return;
    }
    let root = project();
    for (list, reason) in [
        ("!notes.txt\n", ".moltignore, line 1: "),
        ("trap\n", "leads to a folder that holds this project"),
    ] {
        fs::write(root.path().join(".moltignore"), list).unwrap();
        let _ = symlink("..", root.path().join("trap"));
        let error = attempt(root.path(), Policy::FullAccess, "echo ran > ran.txt").unwrap_err();
        assert!(
            error.starts_with("Command not run. ") && error.contains(reason),
            "{error}"
        );
        assert!(!root.path().join("ran.txt").exists());
    }
}

#[test]
fn a_private_link_protects_what_it_leads_to() {
    if !supported() {
        return;
    }
    let (root, away) = (project(), tempfile::tempdir().unwrap());
    let real = away.path().canonicalize().unwrap().join("real.txt");
    fs::write(&real, "hush-away").unwrap();
    symlink(&real, root.path().join("away")).unwrap();
    symlink("/nowhere/at/all", root.path().join("gone")).unwrap();
    fs::write(root.path().join(".moltignore"), "away\ngone\n").unwrap();
    let out = run(
        root.path(),
        &format!("cat away; cat '{}'; exit 3", real.display()),
    );
    assert!(!out.contains("hush") && out.contains(NOTE), "{out}");
}

#[test]
fn a_private_path_behind_a_linked_folder_is_closed_too() {
    if !supported() {
        return;
    }
    let (root, away) = (project(), tempfile::tempdir().unwrap());
    let real = away.path().canonicalize().unwrap();
    fs::create_dir_all(real.join("one/two")).unwrap();
    for name in ["secret.txt", "one/two/deep.txt"] {
        fs::write(real.join(name), "hush-away").unwrap();
    }
    fs::write(real.join("fine.txt"), "fine-text").unwrap();
    symlink(&real, root.path().join("alias")).unwrap();
    // Links in a circle must neither hang the search nor hide a file from it.
    symlink(root.path(), real.join("one/back")).unwrap();
    symlink("turn", root.path().join("turn")).unwrap();
    let list = "/alias/secret.txt\nalias/**/deep.txt\nturn/x\n";
    fs::write(root.path().join(".moltignore"), list).unwrap();
    let out = run(
        root.path(),
        &format!(
            "cat alias/fine.txt alias/secret.txt alias/one/two/deep.txt
            cd '{}'; cat secret.txt one/two/deep.txt; exit 3",
            real.display()
        ),
    );
    assert!(out.contains("fine-text"), "{out}");
    assert!(!out.contains("hush") && out.contains(NOTE), "{out}");
}

fn git(root: &Path, args: &[&str]) {
    let mut cmd = std::process::Command::new("git");
    // This process may itself run inside a shell with its own Git settings.
    for (key, _) in std::env::vars().filter(|(key, _)| key.starts_with("GIT_")) {
        cmd.env_remove(key);
    }
    let who = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    let out = cmd.args(who).args(args).current_dir(root).output();
    assert!(out.unwrap().status.success(), "{args:?}");
}
/// A task worktree of a project whose list and private files were never committed.
fn worktree(main: &Path, task: &Path) {
    git(main, &["init", "-q"]);
    git(main, &["add", "open.txt"]);
    git(main, &["commit", "-qm", "one"]);
    git(main, &["worktree", "add", "-q", task.to_str().unwrap()]);
}

#[test]
fn a_task_worktree_cannot_reach_the_private_files_of_its_main_checkout() {
    if !supported() {
        return;
    }
    let (main, tasks) = (project(), tempfile::tempdir().unwrap());
    let task = tasks.path().join("task");
    worktree(main.path(), &task);
    let root = main.path().canonicalize().unwrap();
    let script = format!(
        "cat open.txt; cd '{}'; cat sub/Notes.txt sub/plans/deep/a.md; rm .moltignore; exit 3",
        root.display()
    );
    let out = run(&task, &script);
    assert!(out.contains("open-text") && !out.contains("hush"), "{out}");
    untouched(main.path());
}

/// Molt looks for the private paths again before each command, so no command may
/// change what the next search finds.
#[test]
fn a_command_cannot_open_the_way_for_the_next_one() {
    if !supported() {
        return;
    }
    for (first, in_worktree) in [
        ("mv sub other", false),
        ("mv sub/inner other; mv sub other2", false),
        ("rm away alias", false),
        ("ln -sfn /nowhere away; ln -sfn /nowhere alias", false),
        ("mv ../outside ../outside2", false),
        ("cd ..; mv project p2; mkdir project", false),
        (
            "cd ..; mv project p2; mkdir project; cp p2/.moltignore project",
            false,
        ),
        ("rm -f .git; : > .git", true),
        ("echo 'gitdir: /nowhere/.git/worktrees/x' > .git", true),
        ("mv ../project/.git ../project/git", true),
        ("mv ../project ../p2", true),
        (
            "mv ../project ../p2; mkdir -p ../project/.git/worktrees/task",
            true,
        ),
        (
            "rm ../project/away ../project/alias; echo nothing > .moltignore",
            true,
        ),
    ] {
        let base = tempfile::tempdir().unwrap();
        let at = |name: &str| base.path().join(name);
        fs::create_dir_all(at("project/sub/inner")).unwrap();
        fs::create_dir_all(at("outside/in")).unwrap();
        for name in [
            "project/sub/inner/a",
            "project/sub/b",
            "outside/c",
            "outside/in/d",
        ] {
            fs::write(at(name), "hush").unwrap();
        }
        fs::write(at("project/open.txt"), "open-text").unwrap();
        symlink("../outside/c", at("project/away")).unwrap();
        symlink("../outside/in", at("project/alias")).unwrap();
        let list = "/sub/inner/a\n/sub/b\n/away\n/alias/d\n";
        fs::write(at("project/.moltignore"), list).unwrap();
        let mut root = at("project");
        if in_worktree {
            worktree(&root, &at("task"));
            root = at("task");
        }
        let _ = attempt(&root, Policy::FullAccess, first);
        // Every file wherever it is now. An ordinary command may still run.
        let next = "cd ..; find . -type f ! -path '*/.git/*' -exec cat {} +; exit 3";
        match attempt(&root, Policy::FullAccess, next) {
            Ok(out) => assert!(!out.contains("hush"), "after {first:?}: {out}"),
            Err(error) => assert!(error.starts_with("Command not run. "), "{first:?}: {error}"),
        }
    }
}

#[test]
fn nothing_is_left_on_the_disk_afterwards() {
    if !supported() {
        return;
    }
    let root = project();
    let out = run(root.path(), "echo \"at=$MOLT_TRANSCRIPT\"; ls sub/plans");
    let at = out.split("at=").nth(1).unwrap().lines().next().unwrap();
    assert!(at.ends_with("transcript.json"));
    // Root can remove any folder, so only an ordinary user proves this.
    assert!(!Path::new(at).parent().unwrap().exists());
    untouched(root.path());
}

#[cfg(target_os = "linux")]
#[test]
fn another_namespace_or_process_is_no_way_around() {
    if !supported() {
        return;
    }
    // Root has given up the right to make a namespace of its own here, so only an
    // ordinary user tries what follows `unshare`.
    let root = project();
    let file = root.path().canonicalize().unwrap().join("sub/Notes.txt");
    let file = file.display();
    let id = std::process::id();
    let out = run(
        root.path(),
        &format!(
            r#"umount '{file}'; cat '{file}' /proc/{id}/root'{file}' /proc/{id}/cwd/../..'{file}'
            nsenter -t {id} -U -m cat '{file}'
            unshare -Urm bash -c "umount '{file}'; umount -l '{file}'; mount -o remount,bind,rw '{file}'
              chmod 600 '{file}'; cat '{file}'; mkdir m; mount --bind sub m; cat m/Notes.txt
              mount --rbind sub m; cat m/Notes.txt m/plans/deep/a.md; umount -l sub/plans
              mount -o remount,rw,mode=777 sub/plans; cat sub/plans/deep/a.md
              mkdir up work; mount -t overlay -o lowerdir=sub:up none m
              cat m/Notes.txt m/plans/deep/a.md; umount m
              mount -t overlay -o lowerdir=sub,upperdir=up,workdir=work none m
              cat m/Notes.txt m/plans/deep/a.md; mv sub other; cat other/Notes.txt"
            grep CapEff /proc/self/status; exit 3"#
        ),
    );
    assert!(!out.contains("hush"), "{out}");
    assert!(out.contains("CapEff:\t0000000000000000"), "{out}");
    untouched(root.path());
}

#[cfg(target_os = "macos")]
#[test]
fn another_name_for_the_same_file_is_no_way_around() {
    let root = project();
    let file = root.path().canonicalize().unwrap().join("sub/Notes.txt");
    let file = file.display();
    let out = run(
        root.path(),
        &format!(
            r#"cat SUB/NOTES.TXT; cat '/System/Volumes/Data{file}'
            cat "/.vol/$(stat -f %d/%i '{file}')"; cp -c '{file}' clone; cat clone
            exec 9< '{file}'; cat <&9; cat /dev/fd/9; /usr/bin/python3 -c "print(open('{file}').read())"
            sandbox-exec -p '(version 1)(allow default)' cat '{file}'
            launchctl submit -l molt.test.$$ -- /bin/sh -c "cat '{file}' > '$PWD/leak'"; sleep 1
            cat leak; launchctl remove molt.test.$$; ps -o comm= -p $$ && echo ps-works; exit 3"#
        ),
    );
    // Build scripts and the model look for processes all the time.
    assert!(out.contains("ps-works"), "{out}");
    assert!(!out.contains("hush"), "{out}");
    untouched(root.path());
}

#[test]
fn a_time_limit_still_ends_a_confined_command_and_its_children() {
    if !supported() {
        return;
    }
    let root = project();
    let mut s = Session::new(root.path().canonicalize().unwrap());
    let stop = AtomicBool::new(false);
    let ask = s.submit("task".into(), None);
    let script = "(sleep 3; echo late > late.txt) & sleep 30";
    s.receive(ask.run_with(&stop, |_, _| Ok(Completion::shell(script.into(), 1))));
    let started = std::time::Instant::now();
    let result = s.approve(s.review().unwrap().call).unwrap().run(&stop);
    assert!(result.is_err_and(|e| e.contains("Time limit")));
    assert!(started.elapsed().as_secs() < 3);
    std::thread::sleep(std::time::Duration::from_millis(2500));
    assert!(!root.path().join("late.txt").exists());
}
