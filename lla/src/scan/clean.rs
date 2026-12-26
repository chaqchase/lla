//! Moving things to the trash, deleting them, and showing them in the file manager.

use super::{dupes::Duplicates, history, model::Scan, rules::Rules, safety};
use lla_plugin_utils::trash::TrashStore;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Trash,
    Delete,
    Quarantine,
}

pub struct Target {
    pub path: PathBuf,
    pub size: u64,
    /// Already in a trash; moving it there again makes no sense.
    pub permanent: bool,
}

#[derive(Default)]
pub struct Outcome {
    pub trashed: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
    pub quarantined: Vec<(PathBuf, String)>,
    pub failed: Vec<(PathBuf, String)>,
    pub bytes: u64,
}

pub(super) fn clean_checked(
    targets: &[Target],
    method: Method,
    rules: &Rules,
    scan: &Scan,
    dupes: Option<&Duplicates>,
    state: &Path,
) -> Outcome {
    let mut outcome = Outcome::default();
    let store = TrashStore::for_plugin_data();
    for target in targets {
        let result = record_action(target, method, state, || {
            let path = &target.path;
            let old = scan.locate(path).ok_or("path is no longer in this scan")?;
            // Reload persisted pins as another process may have protected a path
            // after confirmation. Session-only pins on the original rules stay active.
            let mut current = rules.clone();
            safety::configure(&mut current).map_err(|e| e.to_string())?;
            safety::recheck(path, &current, Some(old))?;
            if let Some(dupes) = dupes {
                if dupes.incomplete {
                    return Err("duplicate verification incomplete, rescan first".into());
                }
                dupes.verify_survivors(path, targets)?;
            }
            perform(target, method, &store)
        });
        match result {
            Ok(id) => {
                outcome.bytes += target.size;
                if let Some(id) = id {
                    outcome.quarantined.push((target.path.clone(), id));
                } else if method == Method::Delete || target.permanent {
                    outcome.deleted.push(target.path.clone());
                } else {
                    outcome.trashed.push(target.path.clone());
                }
            }
            Err(err) => outcome.failed.push((target.path.clone(), err)),
        }
    }
    outcome
}

pub(super) fn execute(
    target: &Target,
    method: Method,
    state: &Path,
    store: &TrashStore,
) -> Result<Option<String>, String> {
    record_action(target, method, state, || perform(target, method, store))
}

fn record_action(
    target: &Target,
    method: Method,
    state: &Path,
    run: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    let action = match method {
        Method::Quarantine => "quarantine",
        Method::Trash if !target.permanent => "trash",
        _ => "delete",
    };
    let mut record = history::Record::start(state, &target.path, action, target.size)
        .map_err(|e| e.to_string())?;
    let result = run();
    match &result {
        Ok(id) => {
            record.state = "done".into();
            record.restore_id = id.clone();
        }
        Err(err) => {
            record.state = "failed".into();
            record.error = Some(err.clone());
        }
    }
    record.commit().map_err(|e| {
        format!(
            "check the source and history before retrying, could not finalize cleanup record: {e}"
        )
    })?;
    result
}

fn perform(target: &Target, method: Method, store: &TrashStore) -> Result<Option<String>, String> {
    match method {
        Method::Quarantine if target.permanent => {
            Err("choose an item outside system Trash to quarantine".into())
        }
        Method::Quarantine => store.put(&target.path).map(|entry| Some(entry.id)),
        Method::Trash if !target.permanent => trash(&target.path).map(|_| None),
        _ => remove(&target.path).map(|_| {
            forget_trash_info(&target.path);
            None
        }),
    }
}

fn trash(path: &Path) -> Result<(), String> {
    #[allow(unused_mut)]
    let mut context = trash::TrashContext::default();
    #[cfg(target_os = "macos")]
    {
        // The Finder method asks for Automation access and plays a sound per file.
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        context.set_delete_method(DeleteMethod::NsFileManager);
    }
    context.delete(path).map_err(|error| match error {
        trash::Error::CouldNotAccess { .. } => "could not access it".to_string(),
        trash::Error::TargetedRoot => "refusing to trash a root folder".to_string(),
        other => other.to_string(),
    })
}

fn remove(path: &Path) -> Result<(), String> {
    let run = || -> io::Result<()> {
        let meta = fs::symlink_metadata(path)?;
        if meta.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    };
    match run() {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            // Go's module cache and similar trees are read-only on purpose.
            make_writable(path);
            run().map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn make_writable(path: &Path) {
    for entry in walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .flatten()
    {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.is_dir() {
                let mode = meta.permissions().mode();
                if mode & 0o200 == 0 {
                    let _ =
                        fs::set_permissions(entry.path(), fs::Permissions::from_mode(mode | 0o700));
                }
            }
        }
        #[cfg(windows)]
        #[allow(clippy::permissions_set_readonly_false)]
        {
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                let _ = fs::set_permissions(entry.path(), permissions);
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = meta;
    }
}

/// Trashes keep a record of where each item came from: freedesktop trashes a
/// `.trashinfo` file, the Windows Recycle Bin a `$I…` file next to each `$R…`
/// entry. Without it the item shows up again as a broken entry.
fn forget_trash_info(path: &Path) {
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return;
    };
    let in_recycle_bin = parent
        .parent()
        .and_then(Path::file_name)
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("$Recycle.Bin"));
    if in_recycle_bin {
        if let Some(rest) = name.to_str().and_then(|name| name.strip_prefix("$R")) {
            let _ = fs::remove_file(parent.join(format!("$I{rest}")));
        }
        return;
    }
    if parent.file_name().and_then(|n| n.to_str()) != Some("files") {
        return;
    }
    let Some(trash_root) = parent.parent() else {
        return;
    };
    let mut info = name.to_os_string();
    info.push(".trashinfo");
    let _ = fs::remove_file(trash_root.join("info").join(info));
}

/// Shows `path` selected in Finder, Explorer or the default file manager.
pub fn reveal(path: &Path) -> io::Result<()> {
    let mut command = if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg("-R").arg(path);
        command
    } else if cfg!(windows) {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        let mut command = Command::new("explorer");
        command.arg(arg);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        });
        command
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

/// Where trashed items end up, so the tree can show them there without a rescan.
pub fn trash_folder(home: &Path) -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        Some(home.join(".Trash"))
    } else if cfg!(all(unix, not(target_os = "macos"))) {
        Some(home.join(".local/share/Trash/files"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarantine_and_restore_preserve_replacement_files() {
        let state = tempfile::tempdir().unwrap();
        let store = TrashStore::new(state.path().join("managed"));
        let path = state.path().join("notes.txt");
        fs::write(&path, "important").unwrap();
        let target = Target {
            path: path.clone(),
            size: 9,
            permanent: false,
        };
        let id = execute(&target, Method::Quarantine, state.path(), &store)
            .unwrap()
            .unwrap();
        assert!(!path.exists());
        fs::write(&path, "new").unwrap();
        let restored = store.restore(&id).unwrap();
        assert_ne!(path, restored);
        assert_eq!(fs::read_to_string(restored).unwrap(), "important");
        assert_eq!(fs::read_to_string(path).unwrap(), "new");
    }

    #[test]
    fn deletes_read_only_trees() {
        let root = tempfile::TempDir::new().unwrap();
        let dir = root.path().join("mod/cache");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("file"), "x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        }
        #[cfg(windows)]
        {
            let file = dir.join("file");
            let mut permissions = fs::metadata(&file).unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(&file, permissions).unwrap();
            assert!(fs::metadata(&file).unwrap().permissions().readonly());
        }
        execute(
            &Target {
                path: root.path().join("mod"),
                size: 1,
                permanent: false,
            },
            Method::Delete,
            root.path(),
            &TrashStore::new(root.path().join("managed")),
        )
        .unwrap();
        assert!(!root.path().join("mod").exists());
    }

    #[test]
    fn deleting_from_the_recycle_bin_drops_its_record() {
        let root = tempfile::TempDir::new().unwrap();
        let bin = root.path().join("$Recycle.Bin/S-1-5-21-1");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("$RAB12CD.mp4"), "data").unwrap();
        fs::write(bin.join("$IAB12CD.mp4"), "record").unwrap();
        fs::write(bin.join("$IOTHER.txt"), "record").unwrap();
        execute(
            &Target {
                path: bin.join("$RAB12CD.mp4"),
                size: 4,
                permanent: true,
            },
            Method::Trash,
            root.path(),
            &TrashStore::new(root.path().join("managed")),
        )
        .unwrap();
        assert!(!bin.join("$IAB12CD.mp4").exists());
        assert!(bin.join("$IOTHER.txt").exists());
    }
}
