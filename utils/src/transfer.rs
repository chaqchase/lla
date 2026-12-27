//! Non-clobbering transfers shared by interactive file tools and managed trash.
use crate::trash::TrashStore;
use dialoguer::{Confirm, Select};
use std::{
    collections::HashSet,
    fs,
    io::{self, IsTerminal, Read, Write},
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Copy,
    Move,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    kind: fs::FileType,
    size: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    node: (u64, u64),
}

impl Identity {
    pub fn read(path: &Path) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        Ok(Self {
            kind: meta.file_type(),
            size: meta.len(),
            modified: meta.modified().ok(),
            #[cfg(unix)]
            node: {
                use std::os::unix::fs::MetadataExt;
                (meta.dev(), meta.ino())
            },
        })
    }

    pub fn validate(&self, path: &Path) -> io::Result<()> {
        if *self != Self::read(path)? {
            return Err(io::Error::other(format!(
                "{} changed after preview",
                path.display()
            )));
        }
        Ok(())
    }
}

fn existing(path: &Path) -> io::Result<Option<Identity>> {
    match Identity::read(path) {
        Ok(id) => Ok(Some(id)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Resolve parents, never the final entry (a symlink is moved as a link).
/// Missing parents are allowed for a planned destination.
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut parent = absolute
        .parent()
        .ok_or_else(|| io::Error::other("Cannot transfer a root"))?;
    let mut suffix = Vec::new();
    while existing(parent)?.is_none() {
        suffix.push(
            parent
                .file_name()
                .ok_or_else(|| io::Error::other("Invalid target parent"))?,
        );
        parent = parent
            .parent()
            .ok_or_else(|| io::Error::other("Missing parent"))?;
    }
    let mut result = parent.canonicalize()?;
    for name in suffix.into_iter().rev() {
        result.push(name);
    }
    result.push(
        absolute
            .file_name()
            .ok_or_else(|| io::Error::other("Invalid file name"))?,
    );
    Ok(result)
}

pub fn check_paths(source: &Path, target: &Path) -> io::Result<()> {
    let src = resolve(source)?;
    let dest = resolve(target)?;
    if dest.starts_with(&src) || src.starts_with(&dest) {
        return Err(io::Error::other("Source and destination must not overlap"));
    }
    if let Some(target_id) = existing(&dest)? {
        #[cfg(unix)]
        let same = target_id.node == Identity::read(&src)?.node;
        #[cfg(not(unix))]
        let same = !target_id.kind.is_symlink() && src.canonicalize()? == dest.canonicalize()?;
        if same {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "Same source and destination",
            ));
        }
    }
    Ok(())
}

pub fn unique_sources(paths: impl IntoIterator<Item = PathBuf>) -> io::Result<Vec<PathBuf>> {
    let mut entries = paths
        .into_iter()
        .map(|path| Ok((resolve(&path)?, path)))
        .collect::<io::Result<Vec<_>>>()?;
    entries.sort();
    let mut sources = Vec::new();
    let mut previous: Option<PathBuf> = None;
    for (key, path) in entries {
        if previous.as_ref().is_some_and(|p| key.starts_with(p)) {
            continue;
        }
        sources.push(path);
        previous = Some(key);
    }
    Ok(sources)
}

// Keep the final no-clobber check in the filesystem operation itself.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both strings are NUL-terminated and live for this call.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn rename_exclusive(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (from, to) = (wide(from), wide(to));
    if [&from, &to].iter().any(|s| s[..s.len() - 1].contains(&0)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // SAFETY: pointers reference live, NUL-terminated UTF-16 paths. No replacement flags.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn rename_exclusive(_from: &Path, _to: &Path) -> io::Result<()> {
    // Platforms without an exclusive rename use the verified copy path.
    Err(io::ErrorKind::Unsupported.into())
}

pub fn rename_entry(source: &Path, name: &str) -> io::Result<PathBuf> {
    if !matches!(Path::new(name).components().next(), Some(Component::Normal(n)) if n == name)
        || name.contains('/')
        || name.contains(std::path::MAIN_SEPARATOR)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Expected one file name",
        ));
    }
    let dest = source.with_file_name(name);
    if existing(&dest)?.is_some() {
        // On case-insensitive volumes a case-only change can name one directory
        // entry twice. Never infer that two distinct hard links are that entry.
        let parent = resolve(source)?.parent().unwrap().to_owned();
        let case_only = source.file_name().is_some_and(|old| {
            old != name && old.to_string_lossy().to_lowercase() == name.to_lowercase()
        });
        if !case_only || fs::read_dir(&parent)?.any(|e| e.map_or(true, |e| e.file_name() == name)) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let temp = parent.join(format!(
            ".lla-rename-{}-{}",
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        ));
        rename_exclusive(source, &temp)?;
        if let Err(error) = rename_exclusive(&temp, &dest) {
            rename_exclusive(&temp, source).map_err(|e| {
                io::Error::other(format!(
                    "Rename failed ({error}), recover from {} ({e})",
                    temp.display()
                ))
            })?;
            return Err(error);
        }
    } else {
        transfer(source, &dest, Mode::Move)?;
    }
    Ok(dest)
}

/// Copy without following links. Creation is exclusive, including every nested
/// entry. Failed copies never remove the user's source.
fn copy_new(source: &Path, dest: &Path) -> io::Result<()> {
    let meta = source.symlink_metadata()?;
    if meta.is_symlink() {
        let target = source.read_link()?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, dest)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::{symlink_dir, symlink_file, FileTypeExt};
            if meta.file_type().is_symlink_dir() {
                symlink_dir(target, dest)?;
            } else {
                symlink_file(target, dest)?;
            }
        }
    } else if meta.is_dir() {
        fs::create_dir(dest)?;
        for child in fs::read_dir(source)? {
            let child = child?;
            copy_new(&child.path(), &dest.join(child.file_name()))?;
        }
        fs::set_permissions(dest, meta.permissions())?;
    } else if meta.is_file() {
        let mut input = fs::File::open(source)?;
        let mut output = fs::File::create_new(dest)?;
        io::copy(&mut input, &mut output)?;
        output.set_permissions(meta.permissions())?;
        output.sync_all()?;
    } else {
        return Err(io::Error::other("Cannot copy special files"));
    }
    Ok(())
}

struct VerifiedEntry {
    source: PathBuf,
    destination: PathBuf,
    original: Identity,
    copy: Identity,
}

impl VerifiedEntry {
    fn remove_original(self) -> io::Result<()> {
        self.copy.validate(&self.destination)?;
        if self.original.kind.is_dir() {
            // Child removals changed the directory timestamps. Never recurse
            // here: any newly arrived child must prevent removal.
            let actual = Identity::read(&self.source)?;
            if !actual.kind.is_dir() {
                return Err(io::Error::other("Source directory changed"));
            }
            #[cfg(unix)]
            if actual.node != self.original.node {
                return Err(io::Error::other("Source directory changed"));
            }
            fs::remove_dir(&self.source)
        } else {
            self.original.validate(&self.source)?;
            fs::remove_file(&self.source)
        }
    }
}

fn verify_copy(
    source: &Path,
    dest: &Path,
    verified: &mut Option<Vec<VerifiedEntry>>,
) -> io::Result<()> {
    let original = Identity::read(source)?;
    let target = Identity::read(dest)?;
    let mismatch =
        || io::Error::other(format!("Copy verification failed for {}", source.display()));
    if original.kind != target.kind {
        return Err(mismatch());
    }
    if original.kind.is_symlink() {
        if source.read_link()? != dest.read_link()? {
            return Err(mismatch());
        }
    } else if original.kind.is_dir() {
        let mut children = fs::read_dir(dest)?
            .map(|e| e.map(|e| e.file_name()))
            .collect::<io::Result<HashSet<_>>>()?;
        for child in fs::read_dir(source)? {
            let child = child?;
            if !children.remove(&child.file_name()) {
                return Err(mismatch());
            }
            verify_copy(&child.path(), &dest.join(child.file_name()), verified)?;
        }
        if !children.is_empty() {
            return Err(mismatch());
        }
    } else if original.kind.is_file() {
        if original.size != target.size {
            return Err(mismatch());
        }
        let (mut left, mut right) = (fs::File::open(source)?, fs::File::open(dest)?);
        let mut a = vec![0; 64 * 1024];
        let mut b = vec![0; a.len()];
        loop {
            let n = left.read(&mut a)?;
            if n == 0 {
                break;
            }
            right.read_exact(&mut b[..n])?;
            if a[..n] != b[..n] {
                return Err(mismatch());
            }
        }
    } else {
        return Err(mismatch());
    }
    original.validate(source)?;
    target.validate(dest)?;
    if let Some(verified) = verified {
        verified.push(VerifiedEntry {
            source: source.to_owned(),
            destination: dest.to_owned(),
            original,
            copy: target,
        });
    }
    Ok(())
}

pub fn transfer(source: &Path, dest: &Path, mode: Mode) -> io::Result<()> {
    check_paths(source, dest)?;
    if existing(dest)?.is_some() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let src = Identity::read(source)?;
    if mode == Mode::Move {
        match rename_exclusive(source, dest) {
            Ok(()) => return Ok(()),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::CrossesDevices | io::ErrorKind::Unsupported
                ) => {}
            Err(err) => return Err(err),
        }
    }
    copy_new(source, dest)?;
    let mut verified = (mode == Mode::Move).then(Vec::new);
    verify_copy(source, dest, &mut verified)?;
    src.validate(source)?;
    for item in verified.into_iter().flatten() {
        item.remove_original().map_err(|e| {
            io::Error::other(format!(
                "Verified copy at {}. Original removal incomplete: {e}",
                dest.display()
            ))
        })?;
    }
    Ok(())
}

fn available_name(target: &Path, reserved: &HashSet<PathBuf>) -> io::Result<PathBuf> {
    let mut i = 1;
    loop {
        let mut name = target.file_stem().unwrap_or_default().to_os_string();
        name.push(format!(" ({i})"));
        if let Some(ext) = target.extension() {
            name.push(".");
            name.push(ext);
        }
        let candidate = target.with_file_name(name);
        if !reserved.contains(&candidate) && existing(&candidate)?.is_none() {
            return Ok(candidate);
        }
        i += 1;
    }
}

struct Plan {
    source: PathBuf,
    dest: PathBuf,
    original: Identity,
    previous: Option<Identity>,
}

impl Plan {
    fn apply(&self, mode: Mode) -> io::Result<()> {
        let (source, dest) = (&self.source, &self.dest);
        self.original.validate(source)?;
        if existing(dest)? != self.previous
            || resolve(dest)? != *dest
            || resolve(source)? != *source
        {
            return Err(io::Error::other("Path changed after preview"));
        }
        let parent = dest
            .parent()
            .ok_or_else(|| io::Error::other("No destination directory"))?;
        fs::create_dir_all(parent)?;
        check_paths(source, dest)?;
        let trash = TrashStore::for_plugin_data();
        let backup = if let Some(old) = &self.previous {
            old.validate(dest)?;
            Some(trash.put(dest).map_err(io::Error::other)?)
        } else {
            None
        };
        if let Err(e) = transfer(source, dest, mode) {
            if let Some(backup) = backup {
                let restored = trash.restore(&backup.id).map_err(|recovery| {
                    io::Error::other(format!(
                        "{e}. Recover {} via trash ID {}: {recovery}",
                        dest.display(),
                        backup.id
                    ))
                })?;
                return Err(io::Error::other(format!(
                    "{e}. Previous file restored to {}",
                    restored.display()
                )));
            }
            return Err(e);
        }
        if let Some(backup) = backup {
            eprintln!("Replaced file recoverable with trash ID {}", backup.id);
        }
        Ok(())
    }
}

fn prompt_plan(pairs: Vec<(PathBuf, PathBuf)>, mode: Mode) -> io::Result<Vec<Plan>> {
    let mut reserved = HashSet::new();
    let mut plans = Vec::new();
    let sources = pairs
        .iter()
        .map(|(src, _)| resolve(src))
        .collect::<io::Result<HashSet<_>>>()?;
    for (source, dest) in pairs {
        let source = resolve(&source)?;
        let mut dest = resolve(&dest)?;
        check_paths(&source, &dest)?;
        if sources
            .iter()
            .any(|s| dest.starts_with(s) || s.starts_with(&dest))
        {
            return Err(io::Error::other("A target overlaps another selected item"));
        }
        let original = Identity::read(&source)?;
        let mut previous = existing(&dest)?;
        if previous.is_some() || reserved.contains(&dest) {
            let mut choices = vec!["Skip", "Keep both"];
            if !reserved.contains(&dest)
                && previous.as_ref().is_some_and(|p| p.kind.is_file())
                && original.kind.is_file()
            {
                choices.push("Replace (previous file goes to managed trash)");
            }
            let choice = Select::new()
                .with_prompt(format!("{source:?} → {dest:?} exists"))
                .items(&choices)
                .default(0)
                .interact_opt()
                .map_err(io::Error::other)?;
            match choice {
                Some(2) => {}
                Some(1) => {
                    dest = available_name(&dest, &reserved)?;
                    previous = None;
                }
                Some(_) => continue,
                None => return Ok(Vec::new()),
            }
        }
        reserved.insert(dest.clone());
        plans.push(Plan {
            source,
            dest,
            original,
            previous,
        });
    }
    if plans.is_empty() {
        return Ok(plans);
    }
    for item in &plans {
        eprintln!(
            "{mode:?} {:?} → {:?}{}",
            item.source,
            item.dest,
            if item.previous.is_some() {
                " [replace]"
            } else {
                ""
            }
        );
    }
    if !Confirm::new()
        .with_prompt(format!("{mode:?} {} items?", plans.len()))
        .default(false)
        .interact()
        .map_err(io::Error::other)?
    {
        plans.clear();
    }
    Ok(plans)
}

/// Prompt once for the final plan and durably record each attempted operation.
/// On interruption the last pending line names both paths to inspect.
pub fn interactive(
    pairs: Vec<(PathBuf, PathBuf)>,
    mode: Mode,
    done: impl FnMut(&Path, &Path) -> Result<(), String>,
) -> Result<usize, String> {
    interactive_checked(pairs, mode, |_| Ok(()), done)
}

/// Run the caller's protection policy again after confirmation for every
/// path that would be removed, including explicit replacement destinations.
pub fn interactive_checked(
    pairs: Vec<(PathBuf, PathBuf)>,
    mode: Mode,
    protect: impl Fn(&Path) -> Result<(), String>,
    mut done: impl FnMut(&Path, &Path) -> Result<(), String>,
) -> Result<usize, String> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err("File operations require an interactive terminal".into());
    }
    let plans = prompt_plan(pairs, mode).map_err(|e| e.to_string())?;
    if plans.is_empty() {
        return Ok(0);
    }
    let mut journal = journal().map_err(|e| format!("Cannot write transfer history: {e}"))?;
    let mut count = 0;
    for item in plans {
        let source = &item.source;
        let dest = &item.dest;
        let record = |log: &mut fs::File, state: &str| -> Result<(), String> {
            writeln!(
                log,
                "{} {mode:?} {state} {source:?} → {dest:?}",
                jiff::Timestamp::now()
            )
            .and_then(|()| log.sync_data())
            .map_err(|e| format!("Cannot record {state} for {source:?}: {e}"))
        };
        if mode == Mode::Move {
            protect(source)?;
        }
        if item.previous.is_some() {
            protect(dest)?;
        }
        record(&mut journal, "pending")?;
        if let Err(e) = item.apply(mode) {
            record(&mut journal, "failed")?;
            return Err(format!(
                "Completed {count} items. Failed {source:?} → {dest:?}: {e}"
            ));
        }
        record(&mut journal, "done")?;
        done(source, dest)?;
        count += 1;
    }
    Ok(count)
}

/// Record each confirmed operation before it begins and after its outcome.
/// A trailing pending entry points to a path that needs inspection.
pub fn journaled<T>(
    action: &str,
    path: &Path,
    operation: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let mut log = journal().map_err(|e| format!("Cannot record {action}: {e}"))?;
    let mut write = |state: &str| {
        writeln!(log, "{} {action} {state} {path:?}", jiff::Timestamp::now())
            .and_then(|_| log.sync_data())
            .map_err(|e| format!("Cannot record {state} for {path:?}: {e}"))
    };
    write("pending")?;
    let result = operation();
    write(if result.is_ok() { "done" } else { "failed" })?;
    result
}

fn journal() -> io::Result<fs::File> {
    let dir = dirs::data_local_dir()
        .ok_or_else(|| io::Error::other("Missing local data directory"))?
        .join("lla");
    fs::create_dir_all(&dir)?;
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    options.open(dir.join("transfers.log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_never_overwrites_and_verifies_nested_files() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a).unwrap();
        fs::write(a.join("note"), "first").unwrap();
        transfer(&a, &b, Mode::Copy).unwrap();
        fs::write(b.join("note"), "other").unwrap();
        assert!(verify_copy(&a, &b, &mut None).is_err());
        assert!(transfer(&a, &b, Mode::Move).is_err());
        assert!(transfer(&a, &a.join("inside"), Mode::Copy).is_err());
        assert!(transfer(&a, &a, Mode::Copy).is_err());
        assert_eq!(fs::read(b.join("note")).unwrap(), b"other");
        assert_eq!(
            unique_sources([a.join("note"), a.clone(), a.clone()]).unwrap(),
            vec![a]
        );
    }

    #[test]
    fn replacement_after_preview_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::write(&a, "a").unwrap();
        let item = Plan {
            source: resolve(&a).unwrap(),
            dest: resolve(&b).unwrap(),
            original: Identity::read(&a).unwrap(),
            previous: None,
        };
        fs::write(&b, "other").unwrap();
        assert!(item.apply(Mode::Move).is_err());
        assert_eq!(fs::read(&b).unwrap(), b"other");
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(
            available_name(&b, &HashSet::new()).unwrap(),
            dir.path().join("b (1)")
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_parents_and_broken_targets() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("link");
        fs::create_dir(&a).unwrap();
        symlink(&a, &b).unwrap();
        assert!(check_paths(&a, &b.join("b")).is_err());
        let broken = a.join("broken");
        symlink("missing", &broken).unwrap();
        assert!(transfer(&b, &broken, Mode::Copy).is_err());
        transfer(&broken, &dir.path().join("copied"), Mode::Copy).unwrap();
        assert_eq!(
            dir.path().join("copied").read_link().unwrap(),
            Path::new("missing")
        );
    }

    #[test]
    fn verified_fallback_leaves_any_new_or_changed_files_alone() {
        let dir = tempfile::tempdir().unwrap();
        let from = dir.path().join("original");
        let to = dir.path().join("copy");
        fs::create_dir(&from).unwrap();
        fs::write(from.join("child"), "before").unwrap();
        copy_new(&from, &to).unwrap();
        let mut verified = Some(Vec::new());
        verify_copy(&from, &to, &mut verified).unwrap();
        fs::write(from.join("child"), "modified").unwrap();
        fs::write(from.join(".new"), "new").unwrap();
        for item in verified.unwrap() {
            assert!(item.remove_original().is_err());
        }
        assert_eq!(fs::read(from.join("child")).unwrap(), b"modified");
        assert_eq!(fs::read(from.join(".new")).unwrap(), b"new");
        assert_eq!(fs::read(to.join("child")).unwrap(), b"before");
    }

    #[test]
    fn case_only_rename_preserves_the_entry_and_rejects_traversal() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("report");
        fs::write(&source, "before").unwrap();
        assert!(rename_entry(&source, "../elsewhere").is_err());
        let new = rename_entry(&source, "Report").unwrap();
        assert_eq!(fs::read(new).unwrap(), b"before");
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["Report"]);
    }
}
