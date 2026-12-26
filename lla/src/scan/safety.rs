//! Re-check the real tree at execution time. UI labels and historical totals
//! are never authorizations to remove paths.
use super::{clean, history, rules::Rules, simplify, walk};
use lla_plugin_utils::trash::TrashStore;
use std::path::{Path, PathBuf};

pub(super) fn configure(rules: &mut Rules) -> crate::error::Result<()> {
    rules.pins.extend(history::pins()?);
    for path in [
        TrashStore::for_plugin_data().root().to_owned(),
        history::root()?,
    ] {
        rules
            .pins
            .push(path.canonicalize().map(simplify).unwrap_or(path));
    }
    Ok(())
}

pub(super) fn recheck(
    path: &Path,
    rules: &Rules,
    previous: Option<&walk::Node>,
) -> Result<walk::Node, String> {
    if rules.is_protected(path) {
        return Err("protected path or enclosing folder".into());
    }
    let actual = history::absolute(path).map_err(|e| e.to_string())?;
    if actual != simplify(path.to_owned()) || rules.is_protected(&actual) {
        return Err("the path changed or passes through a symlink".into());
    }
    let node = walk::scan(path, &walk::Progress::default());
    if node.unreadable > 0 {
        return Err("incomplete folder information, check permissions".into());
    }
    if node.contains_repository {
        return Err("contains a Git repository or worktree".into());
    }
    if previous.is_some_and(|old| {
        old.dir != node.dir
            || old.newest != node.newest
            || old.files != node.files
            || old.size != node.size
            || old.tag != node.tag
            || old.uncertain != node.uncertain
    }) {
        return Err("contents changed since the scan, rescan first".into());
    }
    Ok(node)
}

fn explorer_path(path: &Path) -> Result<PathBuf, String> {
    // Resolve the parent only. A link at the selected entry must not be followed.
    let name = path.file_name().ok_or("cannot remove a root")?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(history::absolute(parent)
        .map_err(|e| e.to_string())?
        .join(name))
}

pub(crate) fn protect_for_removal(path: &Path) -> Result<(), String> {
    let mut rules = Rules::detect();
    configure(&mut rules).map_err(|e| e.to_string())?;
    recheck(&explorer_path(path)?, &rules, None).map(|_| ())
}

pub(crate) fn remove_for_explorer(path: &Path, quarantine: bool) -> Result<String, String> {
    let path = explorer_path(path)?;
    let mut rules = Rules::detect();
    configure(&mut rules).map_err(|e| e.to_string())?;
    let node = recheck(&path, &rules, None)?;
    let target = clean::Target {
        path,
        size: node.size,
        permanent: false,
    };
    let method = if quarantine {
        clean::Method::Quarantine
    } else {
        clean::Method::Trash
    };
    let root = history::root().map_err(|e| e.to_string())?;
    let id = clean::execute(&target, method, &root, &TrashStore::for_plugin_data())?;
    Ok(match id {
        Some(id) => format!("Quarantined. Restore with lla scan --restore {id}"),
        None => "Moved to system Trash. Restore from Trash or Recycle Bin.".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::rules::{artifact_info, Safety};
    use std::fs;

    #[test]
    fn normal_swift_build_is_safe_pin_and_linked_worktree_are_protected() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let build = root.join(".build");
        fs::create_dir_all(build.join("debug")).unwrap();
        fs::write(root.join("Package.swift"), "// swift").unwrap();
        fs::write(build.join("debug/app"), "build output").unwrap();
        let mut rules = Rules::new(None, vec![]);
        let previous = recheck(&build, &rules, None).unwrap();
        assert_eq!(artifact_info(previous.tag).unwrap().safety, Safety::Safe);
        rules.pins.push(build.join("debug/app"));
        assert!(recheck(&build, &rules, None).is_err());
        rules.pins.clear();
        fs::create_dir(build.join("review")).unwrap();
        fs::write(build.join("review/draft"), "draft").unwrap();
        assert!(recheck(&build, &rules, Some(&previous)).is_err());
        let uncertain = recheck(&build, &rules, None).unwrap();
        assert_eq!(
            rules.classify(&build, &uncertain, Safety::Safe, "swift").0,
            Safety::Review
        );
        fs::write(
            build.join("review/.git"),
            "gitdir: ../other/.git/worktrees/review",
        )
        .unwrap();
        let node = walk::scan(&root, &walk::Progress::default());
        assert!(node.contains_repository);
        assert!(node.find(Path::new(".build/review")).unwrap().repository);
        assert!(
            rules
                .classify(
                    &build,
                    node.find(Path::new(".build")).unwrap(),
                    Safety::Safe,
                    "swift"
                )
                .2
        );
        assert!(recheck(&build, &rules, Some(&previous))
            .unwrap_err()
            .contains("worktree"));
        assert!(build.join("review/draft").exists());
    }
}
