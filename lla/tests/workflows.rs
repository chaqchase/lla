//! Cross-mode acceptance fixtures. All file changes, Git state and settings are disposable.
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;
struct Fixture {
    dir: TempDir,
    home: TempDir,
}
impl Fixture {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
            home: TempDir::new().unwrap(),
        }
    }
    fn path(&self, p: &str) -> PathBuf {
        self.dir.path().join(p)
    }
    fn write(&self, p: &str, text: &str) {
        let p = self.path(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap()
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_lla"));
        let h = self.home.path();
        c.current_dir(self.dir.path())
            .args(args)
            .env("HOME", h)
            .env("USERPROFILE", h)
            .env("APPDATA", h.join("AppData/Roaming"))
            .env("LOCALAPPDATA", h.join("AppData/Local"))
            .env("XDG_CONFIG_HOME", h.join(".config"))
            .env("XDG_CACHE_HOME", h.join(".cache"))
            .env("XDG_DATA_HOME", h.join(".local"))
            // Windows known folders do not follow HOME or APPDATA overrides.
            .env("LLA_JUMP_DIR", h.join("jump data"))
            .env("NO_COLOR", "1")
            .env_remove("LLA_CONFIG");
        c
    }
    fn out(&self, args: &[&str]) -> Output {
        self.cmd(args).output().unwrap()
    }
    fn run(&self, args: &[&str]) -> String {
        let o = self.out(args);
        assert!(o.status.success(), "{args:?} {o:?}");
        String::from_utf8(o.stdout).unwrap()
    }
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.run(args)).unwrap()
    }
    fn git(&self, root: &str, args: &[&str]) {
        let o = Command::new("git")
            .current_dir(self.path(root))
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{args:?} {o:?}");
    }
}
fn names(rows: &Value) -> Vec<String> {
    let mut out: Vec<_> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            Path::new(r["path"].as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    out.sort();
    out
}
fn rg() -> bool {
    Command::new("rg").arg("--version").output().is_ok()
}
#[test]
fn one_frame_and_partial_root_errors() {
    let f = Fixture::new();
    f.write("a/foo, bar", "a");
    f.write("b/田.rs", "b");
    #[cfg(unix)]
    f.write("b/line\n\"x\"", "c");
    let n = if cfg!(unix) { 3 } else { 2 };
    for flag in ["--json", "--ndjson", "--csv"] {
        let o = f.out(&["a", "missing", "b", flag]);
        assert!(!o.status.success());
        assert!(String::from_utf8_lossy(&o.stderr).contains("missing"));
        assert!(!o.stdout.contains(&27));
        match flag {
            "--json" => assert_eq!(
                serde_json::from_slice::<Value>(&o.stdout)
                    .unwrap()
                    .as_array()
                    .unwrap()
                    .len(),
                n
            ),
            "--csv" => assert_eq!(
                csv::Reader::from_reader(&o.stdout[..])
                    .records()
                    .map(Result::unwrap)
                    .count(),
                n
            ),
            _ => assert_eq!(
                String::from_utf8(o.stdout)
                    .unwrap()
                    .lines()
                    .map(serde_json::from_str::<Value>)
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap()
                    .len(),
                n
            ),
        }
    }
    assert_eq!(
        f.json(&["a", "b", "--json", "--pretty", "-f", ".none"]),
        serde_json::json!([])
    );
    assert_eq!(
        f.run(&["a", "b", "--csv", "-f", ".none"]).lines().count(),
        1
    );
    assert!(!f.out(&["--json", "--print0"]).status.success());
    assert!(!f.out(&["--watch"]).status.success());
    assert!(!f.out(&["--watch", "--json"]).status.success());
}
#[cfg(unix)]
#[test]
fn nul_paths_are_exact_bytes() {
    use std::os::unix::ffi::OsStrExt;
    let f = Fixture::new();
    let name: &[u8] = if cfg!(target_os = "macos") {
        b"a\n\xce\xb1.rs"
    } else {
        b"a\n\xff.rs"
    };
    let file = f.dir.path().join(std::ffi::OsStr::from_bytes(name));
    fs::write(&file, "ok").unwrap();
    let out = f.out(&["--print0"]);
    assert_eq!(out.stdout, [b"./", name, b"\0"].concat());
}
#[test]
fn filters_and_context_ancestors() {
    let f = Fixture::new();
    for p in [
        "src/main.rs",
        "web/main.rs",
        "src/Config.toml",
        "src/drop.txt",
        ".hidden/old.rs",
        "ignore/a.rs",
    ] {
        f.write(p, "first")
    }
    f.write(".gitignore", "ignore/\n");
    #[cfg(unix)]
    std::os::unix::fs::symlink("src", f.path("link")).unwrap();
    for root in [".", f.dir.path().to_str().unwrap()] {
        for filter in [".rs,.toml", "glob:*.{rs,toml}", ".rs OR .toml"] {
            let rows = f.json(&[
                root,
                "-t",
                "--json",
                "--no-dotfiles",
                "--respect-gitignore",
                "-f",
                filter,
            ]);
            assert_eq!(
                names(&rows),
                ["Config.toml", "main.rs", "main.rs"],
                "{root} {filter} {rows}"
            );
        }
    }
    let tree = f.run(&["-t", "--no-dotfiles", "-f", ".rs"]);
    assert!(
        tree.contains("src") && tree.contains("web") && tree.matches("main.rs").count() == 2,
        "{tree}"
    );
    for bad in ["glob:[", "regex:("] {
        assert!(!f.out(&["-f", bad]).status.success())
    }
    f.write(".lla.toml", "[listers.recursive]\nmax_entries=2\n");
    let partial = f.out(&["-t", "--strict", "--json"]);
    assert!(!partial.status.success(), "{partial:?}");
    assert!(String::from_utf8_lossy(&partial.stderr).contains("2"));
    assert!(serde_json::from_slice::<Value>(&partial.stdout)
        .unwrap()
        .is_array());
}
#[test]
fn scoped_search_and_empty_sets() {
    if !rg() {
        return;
    }
    let f = Fixture::new();
    f.write("src/一, two.rs", "\t田 TODO, \"x\"\n-TODO\n");
    f.write("src/b.txt", "TODO");
    f.write("src/private/x.rs", "TODO");
    f.write("src/.git/bad.rs", "TODO");
    f.write("src/.gitignore", "private/\n");
    for root in ["src", f.path("src").to_str().unwrap()] {
        let out = f.run(&[root, "--search", "TODO", "-f", ".rs", "--color", "never"]);
        assert_eq!(out.matches("File:").count(), 1, "{out}");
        assert!(
            out.contains("1 │") && out.contains("^^^^") && !out.contains('\x1b'),
            "{out}"
        );
        let csv = f.run(&[
            root,
            "--search",
            "TODO",
            "-f",
            ".rs",
            "--csv",
            "--no-gitignore",
        ]);
        let rows = csv::Reader::from_reader(csv.as_bytes())
            .records()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(rows.len(), 3, "{csv}");
        assert!(rows.iter().any(|r| &r[4] == "\t田 TODO, \"x\""));
        let empty = f.run(&[root, "--search", "TODO", "-f", ".absent", "--json"]);
        assert!(!empty.contains("\"type\":\"match\""));
        assert!(empty.contains("summary"));
    }
    assert!(f
        .run(&["src", "--search", "-TODO", "--ndjson"])
        .contains("\"type\":\"match\""));
    assert!(!f.out(&["src", "--search", "regex:("]).status.success());
    let o = f
        .cmd(&["src", "--search", "x"])
        .env("PATH", f.home.path())
        .output()
        .unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stderr).contains("ripgrep"));
}
#[test]
fn search_uses_bounded_path_batches() {
    if !rg() {
        return;
    }
    let f = Fixture::new();
    for n in 0..530 {
        f.write(&format!("root/{n:04}-{}.rs", "a".repeat(115)), "TODO")
    }
    let data = f.run(&["root", "--search", "TODO", "--ndjson"]);
    assert_eq!(data.matches("\"type\":\"match\"").count(), 530);
    assert!(data.matches("\"type\":\"summary\"").count() >= 2);
}
#[test]
fn git_review_tree_deletions_renames_and_same_size_edits() {
    let f = Fixture::new();
    f.write("repo/src/file name.rs", "port=3000");
    f.write("repo/old.txt", "rename");
    f.write("repo/lost", "gone");
    f.git("repo", &["init", "-q"]);
    f.git("repo", &["add", "."]);
    f.git("repo", &["commit", "-qm", "chore: create fixture"]);
    f.write("repo/src/file name.rs", "port=4000");
    f.git("repo", &["add", "."]);
    f.write("repo/src/file name.rs", "port=5000");
    f.git("repo", &["mv", "old.txt", "new name.txt"]);
    fs::remove_file(f.path("repo/lost")).unwrap();
    f.write("repo/untracked", "TODO");
    let rows = f.json(&["repo", "--changed", "--json"]);
    assert_eq!(
        names(&rows),
        ["file name.rs", "lost", "new name.txt", "untracked"]
    );
    let get = |p: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|r| r["path"].as_str().unwrap().ends_with(p))
            .unwrap()
    };
    assert_eq!(get("lost")["exists"], false);
    assert!(get("lost")["metadata"].is_null());
    assert_eq!(get("new name.txt")["previous_path"], "old.txt");
    for key in ["index", "worktree"] {
        assert_eq!(get("file name.rs")[key], "M")
    }
    assert_eq!(
        names(&f.json(&["repo/src", "--changed", "--since", "HEAD", "--json"])),
        ["file name.rs"]
    );
    assert!(!f
        .out(&["repo", "--changed", "--since", "no-such-ref"])
        .status
        .success());
    assert!(!f.out(&["--changed"]).status.success());
    assert!(!f.run(&["repo", "--changed", "--print0"]).contains("lost"));
    assert!(f.run(&["repo", "--changed", "-t"]).contains("file name.rs"));
    for dir in ["repo", "repo/src"] {
        assert!(f.run(&["diff", dir, "--git"]).contains("file name.rs"));
    }
    let diff = f.run(&["diff", "repo/src/file name.rs", "--git"]);
    assert!(
        diff.contains("port=3000") && diff.contains("port=5000"),
        "{diff}"
    );
    let git = f.json(&["repo", "-G", "--json"]);
    let folder = git
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "src")
        .unwrap();
    assert!(
        folder["git_status"].as_str().unwrap().contains('M'),
        "{folder}"
    );
    if rg() {
        assert!(f
            .run(&["repo", "--changed", "--search", "5000"])
            .contains("file name.rs"))
    }
    f.git(
        "repo",
        &["worktree", "add", "--detach", "../linked", "HEAD"],
    );
    f.write("linked/src/file name.rs", "port=6000");
    assert!(f
        .run(&["diff", "linked/src", "--git"])
        .contains("file name.rs"));
    f.git("linked", &["restore", "src/file name.rs"]);
    f.write("linked/added", "new");
    f.write("fresh/other", "new");
    f.git("fresh", &["init", "-q"]);
    assert_eq!(
        names(&f.json(&["fresh", "linked", "--changed", "--json"])),
        ["added", "other"]
    );
}
#[test]
fn snapshot_and_exact_compare() {
    let f = Fixture::new();
    f.write("left/config", "port=3000");
    f.write("right/config", "port=4000");
    let fast = f.run(&["diff", "left", "right"]);
    assert!(
        fast.contains("size") && fast.contains("No differences"),
        "{fast}"
    );
    assert!(f
        .run(&["diff", "left", "right", "--exact"])
        .contains("config"));
    let save = [
        "snapshot",
        "save",
        "left",
        "--output",
        "left/files.json",
        "--hash",
        "--json",
    ];
    assert_eq!(f.json(&save)["entries"], 1);
    assert!(!f.out(&save).status.success());
    let diff = ["snapshot", "diff", "left/files.json", "left", "--json"];
    assert_eq!(f.json(&diff)["changes"], serde_json::json!({}));
    let t = f
        .path("left/config")
        .metadata()
        .unwrap()
        .modified()
        .unwrap();
    f.write("left/config", "port=4000");
    fs::File::options()
        .write(true)
        .open(f.path("left/config"))
        .unwrap()
        .set_modified(t)
        .unwrap();
    assert_eq!(f.json(&diff)["changes"]["config"], "content");
    f.run(&["snapshot", "save", "right", "--output", "b.json", "--hash"]);
    assert_eq!(
        f.json(&["snapshot", "diff", "left/files.json", "b.json", "--json"])["changes"]["config"],
        "content"
    );
    f.write("left/files.json", "{");
    assert!(!f.out(&diff).status.success());
}
#[test]
fn jump_and_builtins() {
    let f = Fixture::new();
    for d in ["client api", "api 田"] {
        f.write(&format!("{d}/f"), "");
        f.run(&["jump", "--add", d]);
    }
    assert!(f.run(&["jump", "田"]).trim().ends_with("api 田"));
    let o = f.out(&["jump", "api"]);
    assert!(
        !o.status.success() && o.stdout.is_empty() && !o.stderr.is_empty(),
        "{o:?}"
    );
    f.write("project/file", "x");
    assert!(f.run(&["./project"]).contains("file"));
    for shell in ["bash", "zsh", "fish", "powershell"] {
        let setup = f.run(&["shell-init", shell]);
        assert!(setup.contains("jump "), "{setup}");
    }
}

#[test]
fn project_does_not_escape_a_nested_worktree() {
    let f = Fixture::new();
    f.write("package.json", r#"{"workspaces":["*"]}"#);
    f.write("inner/.git", "gitdir: ../empty");
    f.write("inner/src/file", "test");
    let view = f.json(&["project", "inner/src", "--json"]);
    assert!(view["ecosystems"].as_array().unwrap().is_empty(), "{view}");
    assert!(Path::new(view["root"].as_str().unwrap()).ends_with("inner/src"));
}

#[test]
fn quoted_patterns_paths_and_presets_are_consistent() {
    let f = Fixture::new();
    for path in [
        "src/A OR B, file.rs",
        "src/not.txt",
        "src/ignore/hidden.rs",
        "src/other.toml",
    ] {
        f.write(path, "TODO\n")
    }
    let blocked = serde_json::to_string(&f.path("src/ignore")).unwrap();
    f.write(".lla.toml",&format!("exclude_paths=[{blocked}]\n[filter.presets.recent]\nfilter='.rs,.toml'\nmodified='>7d'\nsize='>1'\nrefine=['NOT other']\n"));
    for root in ["src", f.path("src").to_str().unwrap()] {
        let only = f.json(&["--preset", "recent", root, "-t", "--json"]);
        assert_eq!(names(&only), ["A OR B, file.rs"]);
        let either = f.json(&[root, "-f", r#""A OR B, file" OR .toml"#, "--json"]);
        assert_eq!(names(&either), ["A OR B, file.rs", "other.toml"]);
        if rg() {
            let matches = f.run(&[root, "--preset", "recent", "--search", "TODO", "--ndjson"]);
            assert_eq!(
                matches.matches("\"type\":\"match\"").count(),
                1,
                "{matches}"
            );
        }
    }
}

#[test]
fn conflict_and_comparison_against_reference() {
    let f = Fixture::new();
    f.write("repo/line.txt", "before\n");
    f.git("repo", &["init", "-q", "-b", "main"]);
    f.git("repo", &["add", "."]);
    f.git("repo", &["commit", "-qm", "chore: seed merge"]);
    f.git("repo", &["checkout", "-qb", "other"]);
    f.write("repo/line.txt", "theirs\n");
    f.git("repo", &["commit", "-qam", "chore: update on branch"]);
    let rows = f.json(&["repo", "--changed", "--since", "main", "--json"]);
    assert_eq!(rows[0]["comparison"], "M");
    assert_eq!(rows[0]["index"], ".");
    f.git("repo", &["checkout", "-q", "main"]);
    f.write("repo/line.txt", "ours\n");
    f.git("repo", &["commit", "-qam", "chore: update on main"]);
    let merge = Command::new("git")
        .env("HOME", f.home.path())
        .current_dir(f.path("repo"))
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "merge",
            "other",
        ])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let conflicts = f.json(&["repo", "--changed", "--json"]);
    assert_eq!(conflicts[0]["index"], "U", "{conflicts}");
    assert_eq!(conflicts[0]["worktree"], "U");
    let csv = f.run(&["repo", "--changed", "--csv"]);
    let mut records = csv::Reader::from_reader(csv.as_bytes());
    assert_eq!(records.headers().unwrap().len(), 7);
    assert_eq!(&records.records().next().unwrap().unwrap()[2], "U");
}

#[test]
fn snapshots_distinguish_unknown_paths_from_removals() {
    let f = Fixture::new();
    f.write("data/old", "small");
    #[cfg(unix)]
    std::os::unix::fs::symlink("old", f.path("data/link")).unwrap();
    f.run(&["snapshot", "save", "data", "--output", "saved.json"]);
    fs::remove_file(f.path("data/old")).unwrap();
    f.write("data/new", "tiny");
    #[cfg(unix)]
    {
        fs::remove_file(f.path("data/link")).unwrap();
        std::os::unix::fs::symlink("new", f.path("data/link")).unwrap();
    }
    let args = ["snapshot", "diff", "saved.json", "data", "--json"];
    let result = f.json(&args);
    assert_eq!(result["changes"]["old"], "removed");
    assert_eq!(result["changes"]["new"], "added");
    assert_eq!(result["hashed"], false);
    #[cfg(unix)]
    assert_eq!(result["changes"]["link"], "type or target");
    let mut value: Value =
        serde_json::from_slice(&fs::read(f.path("saved.json")).unwrap()).unwrap();
    value["complete"] = false.into();
    value["skipped"] = serde_json::json!(["inaccessible"]);
    f.write("saved.json", &value.to_string());
    let partial = f.out(&args);
    assert!(!partial.status.success());
    let data: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(data["changes"]["new"], "unknown");
    value["entries"]["../outside"] = value["entries"]["old"].clone();
    f.write("saved.json", &value.to_string());
    assert!(!f.out(&args).status.success());
}

#[test]
fn legacy_jump_store_and_shortcut_collision() {
    let f = Fixture::new();
    f.write("api α/lib.rs", "");
    f.run(&["jump", "--add", "api α"]);
    let path = f.home.path().join("jump data").join("jump.json");
    assert!(path.is_file());
    let store = serde_json::json!({"history":[f.path("api α")],"bookmarks":[f.path("missing")]});
    fs::write(&path, store.to_string()).unwrap();
    assert!(f.run(&["jump", "api"]).trim().ends_with("api α"));
    assert_eq!(fs::read_to_string(&path).unwrap(), store.to_string());
    f.write(
        ".lla.toml",
        "[shortcuts]\nproject={plugin_name='absent', action='help'}\n",
    );
    let o = f.out(&["project"]);
    assert!(
        String::from_utf8_lossy(&o.stderr).contains("--builtin project"),
        "{o:?}"
    );
    assert!(f.json(&["--builtin", "project", "--json"])["root"].is_string());
}

#[cfg(unix)]
#[test]
fn git_status_and_reference_compare_are_shared_across_sibling_roots() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    for file in ["repo/a/x", "repo/b/y"] {
        f.write(file, "before\n")
    }
    f.git("repo", &["init", "-q"]);
    f.git("repo", &["add", "."]);
    f.git("repo", &["commit", "-qm", "chore: seed sibling roots"]);
    for file in ["repo/a/x", "repo/b/y"] {
        f.write(file, "after\n")
    }
    f.write(
        "bin/git",
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$HOME/git-calls"
PATH="$ORIGINAL_PATH"
export PATH
exec git "$@"
"#,
    );
    fs::set_permissions(f.path("bin/git"), fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let wrapped =
        std::env::join_paths(std::iter::once(f.path("bin")).chain(std::env::split_paths(&path)))
            .unwrap();
    let output = f
        .cmd(&["repo/a", "repo/b", "--changed", "--since", "HEAD", "--json"])
        .env("ORIGINAL_PATH", &path)
        .env("PATH", wrapped)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        names(&serde_json::from_slice(&output.stdout).unwrap()),
        ["x", "y"]
    );
    let calls = fs::read_to_string(f.home.path().join("git-calls")).unwrap();
    assert_eq!(calls.matches("status --porcelain").count(), 1, "{calls}");
    assert_eq!(calls.matches("diff --name-status").count(), 1, "{calls}");
}

#[test]
fn human_reports_have_the_same_content_with_or_without_color() {
    let f = Fixture::new();
    f.write("Cargo.toml", "[package]\nname='sample'\nversion='1.0.0'\n");
    f.write("src/demo.rs", "fn main() {}\n");
    f.write("backup/demo.rs", "fn main() { run(); }\n");
    f.run(&[
        "snapshot",
        "save",
        "src",
        "--output",
        "before.json",
        "--hash",
    ]);
    for args in [
        &["project"][..],
        &["doctor"],
        &["config"],
        &["config", "diff", "--default"],
        &["plugin", "search", "file_hash"],
        &["plugin", "fields"],
        &["jump", "--list"],
        &["scan", "--pins"],
        &["scan", "--history"],
        &["scan", "--baselines"],
        &["diff", "src", "backup", "--exact"],
        &["snapshot", "diff", "before.json", "backup"],
        &["doctor", "--help"],
    ] {
        let render = |mode: &str| {
            let out = f
                .cmd(&["--color", mode])
                .args(args)
                .env("COLUMNS", "54")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?} {out:?}");
            out.stdout
        };
        let plain = render("never");
        assert!(!plain.is_empty() && !plain.contains(&27), "{args:?}");
        let styled = render("always");
        assert!(styled.contains(&27), "{args:?}");
        let stripped = strip_ansi_escapes::strip(styled).unwrap();
        assert_eq!(
            String::from_utf8(stripped).unwrap(),
            String::from_utf8(plain).unwrap(),
            "{args:?}"
        );
    }
}

#[test]
fn forced_color_does_not_decorate_data_or_shell_code() {
    let f = Fixture::new();
    f.write("src/one.txt", "sample");
    f.write("Cargo.toml", "[package]\nname='example'\n");
    for args in [
        &["project", "--json"][..],
        &["doctor", "--json"],
        &["scan", "--pins", "--json"],
        &["scan", "--history", "--json"],
        &["scan", "--baselines", "--json"],
        &["src", "--json"],
        &["src", "--csv"],
        &["src", "--ndjson"],
        &["src", "--print0"],
        &["shortcut", "export"],
        &["shell-init", "bash"],
        &["completion", "zsh"],
    ] {
        let out = f.cmd(&["--color=always"]).args(args).output().unwrap();
        assert!(
            out.status.success() && !out.stdout.contains(&27),
            "{args:?} {out:?}"
        );
        if args.contains(&"--json") || args.contains(&"--ndjson") {
            serde_json::from_slice::<Value>(&out.stdout).unwrap();
        } else {
            assert_eq!(out.stdout, f.out(args).stdout, "{args:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn reports_use_custom_theme_and_respect_monochrome_settings() {
    let f = Fixture::new();
    f.write("package.json", "{}");
    let settings = f.home.path().join(".config/lla");
    fs::create_dir_all(settings.join("themes")).unwrap();
    fs::write(
        settings.join("themes/report.toml"),
        "name='report'\n[colors]\ndirectory='bright_magenta'\n",
    )
    .unwrap();
    fs::write(settings.join("config.toml"), "theme='report'\n").unwrap();
    let run = |args: &[&str]| {
        let out = f
            .cmd(args)
            .env_remove("NO_COLOR")
            .env("CLICOLOR_FORCE", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?} {out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    for args in [
        &["project"][..],
        &["doctor"],
        &["plugin", "fields"],
        &["config"],
        &["scan", "--pins"],
        &["project", "--help"],
    ] {
        let actual = run(args);
        assert!(actual.contains("95m"), "{args:?} {actual:?}");
        let plain = f.cmd(args).env_remove("CLICOLOR_FORCE").output().unwrap();
        assert!(plain.status.success() && !plain.stdout.contains(&27));
    }
    let invalid = f.out(&["--color=always", "--invalid-flag"]);
    assert_eq!(invalid.status.code(), Some(2));
    assert!(invalid.stdout.is_empty() && invalid.stderr.contains(&27));
    // Strip SGR sequences without losing clap's tab-indented suggestions.
    let styled = String::from_utf8(invalid.stderr).unwrap();
    assert_eq!(
        console::strip_ansi_codes(&styled).as_bytes(),
        f.out(&["--color=never", "--invalid-flag"]).stderr
    );
    fs::write(settings.join("config.toml"), "theme='none'\n").unwrap();
    assert!(!run(&["doctor"]).contains('\x1b'));
    assert!(run(&["--color=always", "doctor"]).contains('\x1b'));
    assert!(!run(&["--no-color", "project", "--help"]).contains('\x1b'));
}
