//! Native read fixtures only: no live workspace or model.
use molt::files::Inspect;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn fixture() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}
fn answer(root: &Path, request: &str) -> String {
    Inspect::parse(request)
        .unwrap_or_else(|| panic!("not parsed: {request}"))
        .run(root)
        .unwrap_or_else(|e| panic!("{request}: {e}"))
}
#[test]
fn exact_text_forms() {
    let (_dir, root) = fixture();
    fs::create_dir(root.join("src")).unwrap();
    assert_eq!(answer(&root, "pwd"), root.display().to_string());
    assert_eq!(answer(&root, "ls"), "src/");
    for file in [
        "a.rs",
        "a.py",
        "a.js",
        "a.jsx",
        "a.ts",
        "a.tsx",
        "a.css",
        "a.html",
        "a.go",
        "a.java",
        "a.c",
        "a.cpp",
        "a.h",
        "a.md",
        "a.rb",
        "a.swift",
        "Cargo.toml",
        "package.json",
        "a.yaml",
        "a.yml",
        "a.txt",
        "a.sh",
        "a.sql",
        "a.lock",
        "a.ini",
        "a.cfg",
        "a.xml",
        "Makefile",
        "Dockerfile",
        "README",
        "LICENSE",
        ".gitignore",
        ".editorconfig",
    ] {
        fs::write(root.join("src").join(file), file).unwrap();
        assert_eq!(answer(&root, &format!("cat src/{file}")), file);
    }
    assert!(answer(&root, "ls src").contains("a.rs"));
    fs::write(root.join("lines.txt"), "one\r\ntwo\nthree\nfour").unwrap();
    for (request, expected) in [
        ("head -n 2 lines.txt", "one\r\ntwo\n"),
        ("tail -n 2 lines.txt", "three\nfour"),
        ("sed -n '2,3p' lines.txt", "two\nthree\n"),
        ("sed -n '8,9p' lines.txt", ""),
        ("tail -n 5 lines.txt", "one\r\ntwo\nthree\nfour"),
    ] {
        assert_eq!(answer(&root, request), expected);
    }
}
#[test]
fn refuse_near_misses() {
    for script in [
        "pwd ",
        "pwd\n",
        "ls .",
        "ls -la",
        "ls .git",
        "ls a/.",
        "ls ../a",
        "ls a//b",
        "ls /tmp",
        "ls C:/tmp",
        "cat .gitignore/main.rs",
        "cat a; rm b",
        "cat a.txt; rm b",
        "cat  a.txt",
        "cat a.txt b.txt",
        "cat file.pdf",
        "cat a/./b.rs",
        "cat -a.txt",
        "cat ~/file.rs",
        "cat a.txt\nwhoami",
        "cat a.txt | sh",
        "head -1 a.txt",
        "head -n +2 a.txt",
        "tail -n -2 a.txt",
        "tail -n 0 a.txt",
        "tail -n 4294967296 a.txt",
        "sed -n 1,2p a.txt",
        "sed -n '2,1p' a.txt",
        "sed -n '1,2e' a.txt",
        "sed -n '1,2p;w out' a.txt",
        "grep -rn x $(...)",
        "grep -rn `pwd`",
        "grep -rn x ../a",
        "grep -rn x .git",
        "grep -rn -e foo",
        "grep -rn -i",
        "grep -rn x a b",
        "grep -rn x >out",
        "grep -rn x;pwd",
        "grep -rn 'x'|cat",
        "grep -rn x target",
        "git diff --output=f",
        "git -c alias.foo=!sh foo",
        "git status",
        "git status --short -b",
        "git diff --stat --stat",
        "git diff file",
        "git log --oneline -n -1",
        "git show --stat --help",
        "git show --stat HEAD:file",
        "git show --stat HEAD..main",
        "git show --stat ../file",
        "git show --stat HEAD@{1}",
        "git show --stat HEAD~2",
        "git show --stat HEAD;pwd",
        "git show --stat $(pwd)",
        "git show --stat HEAD -- file",
        "git show --stat HEAD\n",
    ] {
        assert!(Inspect::parse(script).is_none(), "{script}");
    }
}
#[test]
fn search_scope_and_sensitive_names() {
    let (_dir, root) = fixture();
    for name in [
        ".env",
        ".env.local.txt",
        "cert.pem",
        "cert.KEY",
        "id_ed25519.txt",
        "userCredentials.json",
        "login.credential.json",
        "client.API_KEY.yaml",
        "private-key.txt",
        "access-token.json",
        "service-account.json",
        "local.env",
        "local.env.json",
        "passwords.txt",
        "Keys.pfx",
        "client.SECRET.yaml",
        ".profile",
    ] {
        for script in [
            format!("ls {name}"),
            format!("cat {name}"),
            format!("head -n 1 {name}"),
            format!("tail -n 1 {name}/a.rs"),
            format!("grep -rn a {name}"),
        ] {
            assert!(Inspect::parse(&script).is_none(), "{script}");
        }
        fs::write(root.join(name), "A.b private").unwrap();
    }
    assert!(answer(&root, "ls").is_empty());
    for name in [
        ".git",
        ".private",
        "node_modules",
        "target",
        "vendor",
        "build",
        "dist",
        "secret-folder",
        "id_backup",
    ] {
        let sub = root.join(name);
        fs::create_dir(&sub).unwrap();
        fs::write(sub.join("a.txt"), "A.b private").unwrap();
    }
    fs::create_dir(root.join("src")).unwrap();
    let file = Path::new("src").join("a.rs");
    fs::write(root.join(&file), "AxB\nA.b text\na.b\n").unwrap();
    assert_eq!(
        answer(&root, "grep -rn a.b"),
        format!("{}:3:a.b\n", file.display())
    );
    assert_eq!(
        answer(&root, "grep -rn -i a.b src"),
        format!("{}:2:A.b text\n{}:3:a.b\n", file.display(), file.display())
    );
    assert_eq!(
        answer(&root, "grep -rn 'A.b text' src/a.rs"),
        format!("{}:2:A.b text\n", file.display())
    );
}
#[test]
fn search_reports_the_same_path_for_every_scope() {
    let (_dir, root) = fixture();
    let folder = Path::new("src").join("nested");
    fs::create_dir_all(root.join(&folder)).unwrap();
    let file = folder.join("a.rs");
    fs::write(root.join(&file), "needle").unwrap();
    let expected = format!("{}:1:needle\n", file.display());
    for scope in ["", " src", " src/nested", " src/nested/a.rs"] {
        assert_eq!(answer(&root, &format!("grep -rn needle{scope}")), expected);
    }
}
#[test]
fn byte_entry_and_match_caps() {
    let (_dir, root) = fixture();
    let file = root.join("a.txt");
    fs::write(&file, "x".repeat(32768)).unwrap();
    assert_eq!(answer(&root, "cat a.txt").len(), 32768);
    assert!(answer(&root, "grep -rn x").len() <= 32768);
    for data in ["x".repeat(32769), "x\0y".to_string()] {
        fs::write(&file, data).unwrap();
        assert!(Inspect::parse("cat a.txt").unwrap().run(&root).is_err());
        assert!(answer(&root, "grep -rn x").is_empty());
    }
    fs::write(&file, "x\n".repeat(501)).unwrap();
    let out = answer(&root, "grep -rn x");
    assert_eq!(out.matches(":x\n").count(), 500);
    assert!(out.contains("truncated"));
    for i in 0..1000 {
        fs::write(root.join(format!("{i}.txt")), "").unwrap();
    }
    for script in ["ls", "grep -rn x"] {
        assert!(Inspect::parse(script).unwrap().run(&root).is_err());
    }
}
#[cfg(unix)]
#[test]
fn links_and_special_files_are_not_read() {
    use std::os::unix::{fs::symlink, net::UnixListener};
    let (dir, root) = fixture();
    let outside = tempfile::tempdir().unwrap();
    let private = outside.path().join("a.txt");
    fs::write(&private, "private").unwrap();
    symlink(&private, root.join("link.txt")).unwrap();
    symlink(outside.path(), root.join("sub")).unwrap();
    fs::hard_link(&private, root.join("hard.txt")).unwrap();
    let _socket = UnixListener::bind(dir.path().join("sock.txt")).unwrap();
    for script in [
        "cat link.txt",
        "ls sub",
        "tail -n 1 sub/a.txt",
        "grep -rn private sub",
        "cat sock.txt",
        "cat hard.txt",
    ] {
        assert!(
            Inspect::parse(script).unwrap().run(&root).is_err(),
            "{script}"
        );
    }
    assert!(answer(&root, "grep -rn private").is_empty());
}

fn git(root: &Path, args: &[&str]) {
    let result = Command::new(molt::provider::executable("git").unwrap())
        .current_dir(root)
        .env_clear()
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.invalid",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
#[test]
fn git_is_read_only_and_does_not_launch_helpers() {
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    fs::create_dir(root.join("nested")).unwrap();
    let files = [
        "a.txt",
        ".env.local",
        "nested/id_rsa",
        "nested/secret.txt",
        "nested/credentials.json",
        "nested/credential.json",
        "nested/private_key.txt",
        "nested/API-key.yaml",
        "nested/auth.tokens.json",
        "nested/service_account.json",
        "nested/passwords.txt",
        "nested/dev.env",
        "nested/deploy.p12",
        "nested/test.key",
        "sample.pem",
    ];
    for (i, text) in ["original", "staged", "working"].iter().enumerate() {
        for file in files {
            fs::write(
                root.join(file),
                if file == "a.txt" {
                    text.to_string()
                } else {
                    format!("private-{text}")
                },
            )
            .unwrap();
        }
        if i < 2 {
            git(&root, &["add", "."]);
        }
        if i == 0 {
            git(&root, &["commit", "-qm", "initial"]);
        }
    }
    fs::write(root.join(".gitattributes"), "*.txt diff=unsafe\n").unwrap();
    for key in [
        "core.pager",
        "pager.log",
        "diff.external",
        "diff.unsafe.command",
        "diff.unsafe.textconv",
        "core.fsmonitor",
    ] {
        git(&root, &["config", key, "echo bad > marker"]);
    }
    let hook = root.join(".git/hooks/post-index-change");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho bad > marker\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(&root, &["branch", "fixture-branch"]);
    let index = root.join(".git/index");
    let original = fs::read(&index).unwrap();
    for (request, expected) in [
        ("git status --short", "a.txt"),
        ("git diff", "working"),
        ("git diff --stat", "a.txt"),
        ("git diff --cached", "staged"),
        ("git diff --cached --stat", "a.txt"),
        ("git diff --stat --cached", "a.txt"),
        ("git log --oneline -n 2", "initial"),
        ("git show --stat HEAD", "initial"),
    ] {
        let out = answer(&root, request);
        assert!(out.contains(expected), "{request}: {out}");
        assert!(!out.contains("private-"), "{request}: {out}");
        for name in &files[1..] {
            assert!(!out.contains(name), "{request}: {out}");
        }
        assert!(!root.join("marker").exists());
        assert_eq!(fs::read(&index).unwrap(), original);
    }
    for (request, expected) in [
        ("git branch", "fixture-branch"),
        ("git branch -a", "fixture-branch"),
        ("git branch --show-current", ""),
        ("git status -sb", "## "),
        ("git log --oneline -10", "initial"),
        ("git log -1 --oneline", "initial"),
    ] {
        let result = Inspect::parse_plan(request).unwrap().run(&root).unwrap();
        assert!(
            !result.trim().is_empty() && result.contains(expected),
            "{request}: {result}"
        );
        assert!(!result.contains("secret.txt"));
        assert_eq!(fs::read(&index).unwrap(), original);
        assert!(!root.join("marker").exists());
    }
    fs::write(root.join("a.txt"), "🦀".repeat(15000)).unwrap();
    let out = answer(&root, "git diff");
    assert!(out.len() <= 32768 && out.ends_with("[output truncated]"));
    git(
        &root,
        &["config", "filter.unsafe.clean", "echo bad > marker"],
    );
    fs::write(root.join(".gitattributes"), "*.txt filter=unsafe\n").unwrap();
    assert!(Inspect::parse("git diff").unwrap().run(&root).is_err());
    assert!(!root.join("marker").exists());
    assert!(
        Inspect::parse("git status --short")
            .unwrap()
            .run(&root.join("nested"))
            .is_err()
    );
}

#[test]
fn plan_discovery_and_search_stay_filtered_and_never_expand_the_shared_subset() {
    let (_dir, root) = fixture();
    for folder in ["src", "target", ".hidden", "node_modules", "my-secrets"] {
        fs::create_dir(root.join(folder)).unwrap();
        fs::write(root.join(folder).join("file.rs"), "A.b hello").unwrap();
    }
    for name in [
        ".env",
        "id_private.rs",
        "credentials.rs",
        "archive.bin",
        "secret.md",
    ] {
        fs::write(root.join(name), "A.b hello").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("src"), root.join("other")).unwrap();
    let name = Path::new("src").join("file.rs");
    let name = name.display();
    for (script, expected) in [
        ("rg --files", format!("{name}\n")),
        ("rg --files -g '*.rs' src", format!("{name}\n")),
        ("find . -type f -name 'file.*'", format!("{name}\n")),
        ("find ./src -name '*.md'", String::new()),
        ("rg -in 'a.b hello' .", format!("{name}:1:A.b hello\n")),
        ("rg -n \"A.b\" src", format!("{name}:1:A.b hello\n")),
        ("rg 'a.b' src", String::new()),
        ("ls -la src", "file.rs".into()),
        ("head -10 src/file.rs", "A.b hello".into()),
    ] {
        assert!(Inspect::parse(script).is_none(), "{script}");
        assert_eq!(
            Inspect::parse_plan(script).unwrap().run(&root).unwrap(),
            expected,
            "{script}"
        );
    }
}

#[test]
fn plan_never_interprets_extra_arguments_or_script_fragments() {
    for script in [
        "ls -la ../",
        "ls -la .git",
        "ls -la; rm marker",
        "ls -la > marker",
        "rg --files --hidden",
        "rg --files -g '../*'",
        "rg --pre sh needle",
        "rg -n needle | sh",
        "rg -n \"$(pwd)\"",
        "rg secret .env",
        "rg needle ../src",
        "rg -n x src && pwd",
        "find . -delete",
        "find . -name '*.rs' -exec sh {} ;",
        "find / -type f",
        "find . -name '*';pwd",
        "cat a.rs | head -2 | sh",
        "cat a.rs | tail -0",
        "cat secret.txt | head -10",
        "head -3 /etc/passwd",
        "git branch feature",
        "git branch -D main",
        "git branch --show-current && git push",
        "git status --porcelain -uall",
        "git log --oneline -0",
        "git log --oneline --output=x",
    ] {
        assert!(Inspect::parse_plan(script).is_none(), "{script}");
    }
}

#[test]
fn automatic_reads_withhold_private_key_blocks_before_selection_or_search() {
    let (_dir, root) = fixture();
    git(&root, &["init", "-q"]);
    let data =
        "-----BEGIN OPENSSH PRIVATE KEY-----\nsynthetic-only\n-----END OPENSSH PRIVATE KEY-----\n";
    fs::write(root.join("fixture.txt"), data).unwrap();
    fs::write(root.join("normal.txt"), "safe-only").unwrap();
    git(&root, &["add", "."]);
    for script in [
        "cat fixture.txt",
        "sed -n '2,2p' fixture.txt",
        "tail -n 2 fixture.txt",
        "git diff --cached",
    ] {
        let err = Inspect::parse_plan(script).unwrap().run(&root).unwrap_err();
        assert!(!err.contains("synthetic-only"));
    }
    for script in ["rg only", "grep -rn only"] {
        let results = Inspect::parse_plan(script).unwrap().run(&root).unwrap();
        assert!(results.contains("safe-only"));
        assert!(!results.contains("synthetic-only"));
    }
    // A person's explicit workbench read remains separate from automatic sharing.
    assert_eq!(
        molt::files::read(&root, Path::new("fixture.txt"), 1024).unwrap(),
        data
    );
}
