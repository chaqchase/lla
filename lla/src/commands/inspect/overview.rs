//! Read declared dependencies and toolchains without interpreting build files.
use super::{available, display};
use crate::{error::Result, formatter::git::GitFormatter, scan};
use lla_plugin_utils::project::{ecosystems, lockfiles, nearest};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize)]
struct Ecosystem {
    name: &'static str,
    dependencies: Option<usize>,
    lockfiles: Vec<PathBuf>,
    lock_state: &'static str,
    declared: Option<String>,
    tool: &'static str,
    available: Option<PathBuf>,
    workspace: Option<PathBuf>,
}

#[derive(Debug, Serialize)]
struct Git {
    state: &'static str,
    branch: Option<String>,
    staged: Option<usize>,
    unstaged: Option<usize>,
    untracked: Option<usize>,
    conflicts: Option<usize>,
}

#[derive(Debug, Serialize)]
struct Overview {
    root: PathBuf,
    ecosystems: Vec<Ecosystem>,
    git: Git,
    bytes: u64,
    build_outputs: Vec<BuildOutput>,
    unreadable: u64,
}

#[derive(Debug, Serialize)]
struct BuildOutput {
    path: PathBuf,
    bytes: u64,
}

fn read(path: &Path) -> Option<String> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= LIMIT).then_some(text)
}

fn manifest(path: &Path) -> Option<Value> {
    let text = read(path)?;
    if path.extension().is_some_and(|s| s == "json") {
        serde_json::from_str(&text).ok()
    } else {
        serde_json::to_value(toml::from_str::<toml::Value>(&text).ok()?).ok()
    }
}

fn workspace(root: &Path, name: &str) -> Option<PathBuf> {
    lla_plugin_utils::project::candidates(root)
        .find(|dir| match name {
            "rust" => {
                manifest(&dir.join("Cargo.toml")).is_some_and(|v| v.get("workspace").is_some())
            }
            "node" => {
                dir.join("pnpm-workspace.yaml").is_file()
                    || manifest(&dir.join("package.json"))
                        .is_some_and(|v| v.get("workspaces").is_some())
            }
            "python" => manifest(&dir.join("pyproject.toml"))
                .is_some_and(|v| v.pointer("/tool/uv/workspace").is_some()),
            "go" => dir.join("go.work").is_file(),
            _ => false,
        })
        .map(Path::to_owned)
}

fn declarations(root: &Path, name: &str) -> (Option<usize>, Option<String>) {
    let count = |v: &Value, keys: &[&str]| {
        keys.iter()
            .map(|key| {
                v.pointer(key)
                    .and_then(Value::as_object)
                    .map_or(0, |m| m.len())
            })
            .sum::<usize>()
    };
    let version = |v: &Value, key: &str| v.pointer(key).and_then(Value::as_str).map(str::to_owned);
    let version_file = |name: &str| {
        read(&root.join(name))
            .and_then(|text| text.lines().next().map(|line| line.trim().to_owned()))
    };
    match name {
        "rust" => {
            let data = manifest(&root.join("Cargo.toml"));
            let dependencies = data.as_ref().map(|v| {
                count(
                    v,
                    &[
                        "/dependencies",
                        "/dev-dependencies",
                        "/build-dependencies",
                        "/workspace/dependencies",
                    ],
                )
            });
            let declared = manifest(&root.join("rust-toolchain.toml"))
                .and_then(|v| version(&v, "/toolchain/channel"))
                .or_else(|| version_file("rust-toolchain"))
                .or_else(|| version(data.as_ref()?, "/package/rust-version"))
                .or_else(|| version(data.as_ref()?, "/workspace/package/rust-version"));
            (dependencies, declared)
        }
        "node" => {
            let data = manifest(&root.join("package.json"));
            let dependencies = data.as_ref().map(|v| {
                count(
                    v,
                    &[
                        "/dependencies",
                        "/devDependencies",
                        "/peerDependencies",
                        "/optionalDependencies",
                    ],
                )
            });
            let declared = data
                .as_ref()
                .and_then(|v| version(v, "/engines/node"))
                .or_else(|| version_file(".nvmrc"))
                .or_else(|| version_file(".node-version"));
            (dependencies, declared)
        }
        "python" => {
            let data = manifest(&root.join("pyproject.toml"));
            let pip = manifest(&root.join("Pipfile"));
            let dependencies = data
                .as_ref()
                .and_then(|v| {
                    v.pointer("/project/dependencies")
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .or_else(|| {
                            v.pointer("/tool/poetry/dependencies")
                                .and_then(Value::as_object)
                                .map(|m| m.keys().filter(|k| k.as_str() != "python").count())
                        })
                })
                .or_else(|| {
                    pip.as_ref()
                        .map(|v| count(v, &["/packages", "/dev-packages"]))
                })
                .or_else(|| {
                    read(&root.join("requirements.txt")).map(|text| {
                        text.lines()
                            .map(str::trim)
                            .filter(|line| !line.is_empty() && !line.starts_with(['#', '-']))
                            .count()
                    })
                });
            let declared = data
                .as_ref()
                .and_then(|v| {
                    version(v, "/project/requires-python")
                        .or_else(|| version(v, "/tool/poetry/dependencies/python"))
                })
                .or_else(|| version(pip.as_ref()?, "/requires/python_version"))
                .or_else(|| version_file(".python-version"));
            (dependencies, declared)
        }
        "go" => {
            let Some(text) = read(&root.join("go.mod")) else {
                return (None, None);
            };
            let mut block = false;
            let mut total = 0;
            let mut version = None;
            for line in text.lines() {
                let mut words = line
                    .split("//")
                    .next()
                    .unwrap_or_default()
                    .split_whitespace();
                let Some(word) = words.next() else { continue };
                match word {
                    ")" => block = false,
                    "require" => match words.next() {
                        Some("(") => block = true,
                        Some(_) => total += 1,
                        None => {}
                    },
                    "go" | "toolchain" => version = words.next().map(str::to_string),
                    _ if block => total += 1,
                    _ => {}
                }
            }
            (Some(total), version)
        }
        _ => (None, None),
    }
}

fn ecosystem(root: &Path, name: &'static str) -> Ecosystem {
    let workspace = workspace(root, name);
    let (dependencies, mut declared) = declarations(root, name);
    let mut location = root;
    let mut locks = lockfiles(location, name);
    if let Some(parent) = workspace.as_deref().filter(|dir| *dir != root) {
        if locks.is_empty() && name != "go" {
            location = parent;
            locks = lockfiles(location, name)
        }
        if declared.is_none() {
            declared = declarations(parent, name).1
        }
    }
    let lock_state = match locks.as_slice() {
        [] => "missing",
        ["requirements.txt"] => "requirements only",
        [_] => "present",
        _ if name == "go" => "present",
        _ => "multiple",
    };
    let tool = match name {
        "rust" => "rustc",
        "node" => "node",
        "go" => "go",
        _ => "python3",
    };
    let available =
        available(tool).or_else(|| (name == "python").then(|| available("python")).flatten());
    Ecosystem {
        name,
        dependencies,
        declared,
        tool,
        available,
        lock_state,
        lockfiles: locks.into_iter().map(|file| location.join(file)).collect(),
        workspace,
    }
}

fn git(root: &Path) -> Git {
    if let Some(repo) = GitFormatter::repo_root(root) {
        if let Ok((branch, staged, unstaged, untracked, conflicts)) = GitFormatter::overview(&repo)
        {
            return Git {
                state: if staged + unstaged + untracked + conflicts == 0 {
                    "clean"
                } else {
                    "dirty"
                },
                branch: (!branch.is_empty()).then_some(branch),
                staged: Some(staged),
                unstaged: Some(unstaged),
                untracked: Some(untracked),
                conflicts: Some(conflicts),
            };
        }
    }
    let state = if available("git").is_none() {
        "Git unavailable"
    } else if root.ancestors().any(|p| p.join(".git").exists()) {
        "status unavailable"
    } else {
        "outside a repository"
    };
    Git {
        state,
        branch: None,
        staged: None,
        unstaged: None,
        untracked: None,
        conflicts: None,
    }
}

fn collect(path: &Path) -> Result<Overview> {
    let path = path.canonicalize()?;
    let root = nearest(&path).unwrap_or_else(|| {
        if path.is_dir() {
            path.clone()
        } else {
            path.parent().unwrap_or(&path).to_owned()
        }
    });
    let ecosystems = ecosystems(&root)
        .into_iter()
        .map(|name| ecosystem(&root, name))
        .collect();
    let git = git(&root);
    let (bytes, artifacts, unreadable) = scan::project_sizes(&root);
    let build_outputs = artifacts
        .into_iter()
        .map(|(path, bytes)| BuildOutput { path, bytes })
        .collect();
    Ok(Overview {
        root,
        ecosystems,
        git,
        bytes,
        build_outputs,
        unreadable,
    })
}

pub fn project(path: &str, json: bool) -> Result<()> {
    let info = collect(Path::new(path))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&info)?);
        return Ok(());
    }
    let mut lines = vec![format!(
        "{}  {}",
        info.root.display(),
        scan::format::size(info.bytes)
    )];
    if info.ecosystems.is_empty() {
        lines.push("No supported project manifest found".into())
    }
    for language in info.ecosystems {
        lines.push(format!(
            "{} · {} dependency declarations · lockfile {}",
            language.name,
            language
                .dependencies
                .map_or_else(|| "unknown".to_owned(), |n| n.to_string()),
            language.lock_state
        ));
        if let Some(dir) = language.workspace {
            lines.push(format!("  Workspace  {}", dir.display()))
        }
        for lock in language.lockfiles {
            lines.push(format!("  {}", lock.display()))
        }
        lines.push(format!(
            "  {} · declared {} · {}",
            language.tool,
            language.declared.as_deref().unwrap_or("unknown"),
            language.available.map_or_else(
                || "missing from PATH".to_owned(),
                |path| path.display().to_string()
            )
        ));
    }
    let git = info.git;
    lines.push(format!(
        "Git · {} · {}",
        git.branch.as_deref().unwrap_or("branch unknown"),
        git.state
    ));
    if let (Some(staged), Some(unstaged), Some(untracked), Some(conflicts)) =
        (git.staged, git.unstaged, git.untracked, git.conflicts)
    {
        lines.push(format!("  {staged} staged · {unstaged} unstaged · {untracked} untracked · {conflicts} conflicts"));
    }
    if !info.build_outputs.is_empty() {
        lines.push("Build and environment folders".into())
    }
    for folder in info.build_outputs {
        lines.push(format!(
            "  {:>9}  {}",
            scan::format::size(folder.bytes),
            folder.path.display()
        ))
    }
    if info.unreadable > 0 {
        lines.push(format!(
            "Partial measurement · {} unreadable folders",
            info.unreadable
        ))
    }
    for line in lines {
        println!("{}", display(&line))
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overview_mixed_workspace_reads_declarations_without_running_scripts() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let app = root.join("packages/app");
        fs::create_dir_all(app.join("target/debug")).unwrap();
        fs::write(
            root.join("package.json"),
            r#"{"workspaces":["packages/*"]}"#,
        )
        .unwrap();
        fs::write(root.join("yarn.lock"), "").unwrap();
        fs::write(app.join("package.json"),r#"{"scripts":{"install":"touch BAD"},"dependencies":{"a":"1","b":"1"},"engines":{"node":">=18"}}"#).unwrap();
        fs::write(app.join("Cargo.toml"), "[dependencies]\nx='1'").unwrap();
        fs::write(
            app.join("pyproject.toml"),
            "[project]\ndependencies=['one','two']",
        )
        .unwrap();
        fs::write(
            app.join("go.mod"),
            "module example.com/pkg\ngo 1.20\nrequire (\n x v1.0\n y v2.0\n)\n",
        )
        .unwrap();
        fs::write(app.join("target/debug/app"), vec![1; 2048]).unwrap();
        let data = collect(&app.join("target/debug")).unwrap();
        assert_eq!(data.root, app);
        assert_eq!(
            data.ecosystems
                .iter()
                .map(|e| e.dependencies)
                .collect::<Vec<_>>(),
            [Some(1), Some(2), Some(2), Some(2)]
        );
        let node = &data.ecosystems[1];
        assert_eq!(node.workspace.as_deref(), Some(root.as_path()));
        assert_eq!(node.lockfiles, [root.join("yarn.lock")]);
        assert_eq!(node.declared.as_deref(), Some(">=18"));
        assert_eq!(data.ecosystems[0].lock_state, "missing");
        assert_eq!(data.build_outputs.len(), 1);
        assert!(!app.join("BAD").exists());
        assert!(available("lla-no-such-toolchain-123456").is_none());
    }

    #[test]
    fn plain_directory_and_dirty_worktree() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        assert!(collect(&root).unwrap().ecosystems.is_empty());
        if available("git").is_none() {
            return;
        }
        let init = std::process::Command::new("git")
            .arg("init")
            .arg("--quiet")
            .current_dir(&root)
            .status()
            .unwrap();
        assert!(init.success());
        fs::write(root.join("go.mod"), "module example.com").unwrap();
        let data = collect(&root).unwrap();
        assert_eq!(data.git.state, "dirty");
        assert_eq!(data.git.untracked, Some(1));
        assert!(data.git.branch.is_some());
    }
}
