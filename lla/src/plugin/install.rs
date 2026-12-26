//! Transactional plugin replacement. The package directory can also hold user
//! configuration and per-plugin data. Only the manifest, binary and inventory
//! are owned by the installer. A journal covers the package and its two indexes.
use super::{is_regular_directory, is_regular_file, package, resolve_manifest_entrypoint};
use crate::error::{LlaError, Result};
use lla_plugin_interface::manifest::PluginManifest;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

const JOURNAL: &str = ".lla-transaction";
const STATE: &str = "pending.json";
const INDEXES: [&str; 2] = ["metadata.toml", "plugin-grants.toml"];

#[derive(Serialize, Deserialize)]
struct Journal {
    name: String,
    files: BTreeSet<String>,
}

fn invalid(message: impl Into<String>) -> LlaError {
    LlaError::Plugin(message.into())
}

fn valid_component(value: &str) -> bool {
    !value.is_empty()
        && !value.starts_with('.')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn binary_name(dir: &Path, manifest: &PluginManifest) -> Result<String> {
    let path = resolve_manifest_entrypoint(dir, &manifest.plugin.entrypoint)
        .ok_or_else(|| invalid(format!("Missing entrypoint in {}", dir.display())))?;
    let name = path.file_name().unwrap().to_string_lossy();
    if !valid_component(&name)
        || !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("so" | "dll" | "dylib" | "wasm")
        )
    {
        return Err(invalid(format!("Invalid package entrypoint '{name}'")));
    }
    if !package::verify_read_only(&path).map_err(invalid)? {
        return Err(invalid(format!(
            "Missing checksums.toml for {}",
            manifest.plugin.name
        )));
    }
    Ok(name.into_owned())
}

fn copy_atomic(src: &Path, dst: &Path) -> Result<()> {
    if !is_regular_file(src) {
        return Err(invalid(format!(
            "Missing or invalid package file {}",
            src.display()
        )));
    }
    let temp = tempfile::NamedTempFile::new_in(dst.parent().unwrap())?;
    fs::copy(src, temp.path())?;
    temp.as_file().sync_all()?;
    temp.persist(dst).map_err(|e| e.error)?;
    Ok(())
}

pub(super) struct UpdateLock(File);

impl Drop for UpdateLock {
    fn drop(&mut self) {
        // Explicitly release flock. A concurrently spawned process can hold a
        // duplicate descriptor briefly across fork, delaying close-based unlock.
        let _ = self.0.unlock();
    }
}

fn lock(root: &Path) -> Result<UpdateLock> {
    let path = root.join(".lla-install.lock");
    if fs::symlink_metadata(&path).is_ok() && !is_regular_file(&path) {
        return Err(invalid("Invalid plugin update lock file"));
    }
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    // A second installer may legitimately finish a short atomic switch here.
    // Only retry contention, never an I/O error or an unsupported filesystem.
    let start = std::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(UpdateLock(file)),
            Err(std::fs::TryLockError::WouldBlock)
                if start.elapsed() < std::time::Duration::from_secs(2) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(error) => {
                return Err(invalid(format!(
                    "Could not lock plugin directory for update: {error}"
                )))
            }
        }
    }
}

fn remove_file(path: &Path) -> Result<()> {
    if path.try_exists()? {
        fs::remove_file(path)?;
    }
    Ok(())
}

impl Journal {
    fn entries(&self, root: &Path) -> Result<Vec<PathBuf>> {
        if !valid_component(&self.name)
            || self.files.iter().any(|file| {
                !valid_component(file)
                    || (!matches!(file.as_str(), "checksums.toml" | "plugin.toml")
                        && !matches!(
                            Path::new(file).extension().and_then(|s| s.to_str()),
                            Some("so" | "dll" | "dylib" | "wasm")
                        ))
            })
            || !is_regular_directory(&root.join(&self.name))
        {
            return Err(invalid("Invalid plugin update journal"));
        }
        let mut files = INDEXES.map(|name| root.join(name)).to_vec();
        files.extend(
            self.files
                .iter()
                .map(|name| root.join(&self.name).join(name)),
        );
        for path in &files {
            if fs::symlink_metadata(path).is_ok() && !is_regular_file(path) {
                return Err(invalid(format!("Refusing to replace {}", path.display())));
            }
        }
        Ok(files)
    }

    fn save(&self, root: &Path) -> Result<()> {
        let dest = root.join(JOURNAL);
        if fs::symlink_metadata(&dest).is_ok() && !is_regular_directory(&dest) {
            return Err(invalid("Invalid transaction directory"));
        }
        fs::create_dir_all(&dest)?;
        for (i, path) in self.entries(root)?.iter().enumerate() {
            let backup = dest.join(i.to_string());
            if path.try_exists()? {
                copy_atomic(path, &backup)?;
            } else {
                remove_file(&backup)?;
            }
        }
        // No package changes before the journal is committed.
        let mut temp = tempfile::NamedTempFile::new_in(&dest)?;
        temp.write_all(&serde_json::to_vec(self)?)?;
        temp.as_file().sync_all()?;
        temp.persist(dest.join(STATE)).map_err(|e| e.error)?;
        Ok(())
    }

    fn finish(&self, root: &Path) -> Result<()> {
        let journal = root.join(JOURNAL);
        fs::remove_file(journal.join(STATE))?;
        for i in 0..(self.files.len() + INDEXES.len()) {
            let _ = fs::remove_file(journal.join(i.to_string()));
        }
        let _ = fs::remove_dir(journal);
        Ok(())
    }
}

fn rollback(root: &Path) -> Result<()> {
    let dir = root.join(JOURNAL);
    let record = dir.join(STATE);
    if !record.try_exists()? {
        return Ok(());
    }
    if !is_regular_directory(&dir) || !is_regular_file(&record) {
        return Err(invalid("Invalid plugin transaction path"));
    }
    let journal: Journal = serde_json::from_slice(&fs::read(&record)?)?;
    for (i, path) in journal.entries(root)?.iter().enumerate() {
        let backup = dir.join(i.to_string());
        if backup.try_exists()? {
            copy_atomic(&backup, path)?;
        } else {
            remove_file(path)?;
        }
    }
    journal.finish(root)
}

pub(crate) fn recover(root: &Path) -> Result<()> {
    if root.join(JOURNAL).join(STATE).try_exists()? {
        let _guard = lock(root)?;
        rollback(root)?;
        eprintln!(
            "{}",
            crate::theme::report::success("Recovered an interrupted plugin update.")
        );
    }
    Ok(())
}

pub(super) fn begin_update(root: &Path) -> Result<UpdateLock> {
    let guard = lock(root)?;
    rollback(root)?;
    Ok(guard)
}

pub(crate) fn switch(
    root: &Path,
    manifest: &PluginManifest,
    stage: Option<&Path>,
    update_indexes: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let name = &manifest.plugin.name;
    if !valid_component(name) {
        return Err(invalid(format!("Invalid plugin package name '{name}'")));
    }
    if !manifest.supports_host_api(lla_plugin_interface::PLUGIN_API_VERSION) {
        return Err(invalid(format!("Incompatible plugin API for {name}")));
    }
    let new = stage.map(|dir| binary_name(dir, manifest)).transpose()?;
    fs::create_dir_all(root)?;
    let _guard = begin_update(root)?;
    let dir = root.join(name);
    if fs::symlink_metadata(&dir).is_ok() && !is_regular_directory(&dir) {
        return Err(invalid(format!("Refusing to replace {}", dir.display())));
    }
    let file = dir.join("plugin.toml");
    let old = if file.try_exists()? {
        let installed = PluginManifest::from_path(&file).map_err(invalid)?;
        if installed.plugin.id != manifest.plugin.id
            || installed.plugin.name != *name
            || installed.plugin.runtime != manifest.plugin.runtime
        {
            return Err(invalid(format!(
                "Package identity mismatch in {}",
                dir.display()
            )));
        }
        Some(binary_name(&dir, &installed)?)
    } else if stage.is_none() || dir.join("checksums.toml").try_exists()? {
        return Err(invalid(format!("Missing installed manifest for '{name}'")));
    } else {
        None
    };
    if let Some(binary) = &new {
        if old != new && dir.join(binary).try_exists()? {
            return Err(invalid(format!(
                "Refusing to replace an unmanaged file '{binary}'"
            )));
        }
    }
    fs::create_dir_all(&dir)?;
    let mut journal = Journal {
        name: name.clone(),
        files: BTreeSet::from(["checksums.toml".into(), "plugin.toml".into()]),
    };
    journal.files.extend(new.iter().chain(&old).cloned());
    journal.save(root)?;
    let attempt = (|| {
        for name in &journal.files {
            let path = dir.join(name);
            if let Some(stage) = stage.filter(|_| {
                name == "plugin.toml" || name == "checksums.toml" || Some(name) == new.as_ref()
            }) {
                copy_atomic(&stage.join(name), &path)?;
            } else {
                remove_file(&path)?;
            }
        }
        if new.is_some() {
            binary_name(&dir, manifest)?;
        }
        update_indexes()?;
        journal.finish(root)
    })();
    if let Err(error) = attempt {
        rollback(root).map_err(|e| {
            invalid(format!(
                "Plugin update failed ({error}); rollback must be retried ({e})"
            ))
        })?;
        return Err(error);
    }
    let _ = fs::remove_file(dir.join(".lla-verified"));
    let _ = fs::remove_dir(&dir); // Only removes a completely empty package directory.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn fixture(dir: &Path, binary: &str) -> PluginManifest {
        let source = r#"schema_version = 3
[plugin]
id = "dev.example.demo"
name = "demo"
runtime = "native"
entrypoint = "demo.so"
version = "1"
api_min = 3
api_max = 3
"#;
        fs::write(dir.join("plugin.toml"), source).unwrap();
        fs::write(dir.join("demo.so"), binary).unwrap();
        fs::write(
            dir.join("checksums.toml"),
            format!(
                "[files]\n\"demo.so\" = \"{:x}\"\n\"plugin.toml\" = \"{:x}\"\n",
                Sha256::digest(binary),
                Sha256::digest(source)
            ),
        )
        .unwrap();
        PluginManifest::from_path(&dir.join("plugin.toml")).unwrap()
    }

    #[test]
    fn staged_update_failure_and_removal_preserve_user_data() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let stage = tempfile::tempdir().unwrap();
        let manifest = fixture(stage.path(), "old");
        switch(root, &manifest, Some(stage.path()), || Ok(())).unwrap();
        let target = root.join("demo");
        fs::write(target.join("config.toml"), "my settings").unwrap();
        fs::write(root.join("metadata.toml"), "original metadata").unwrap();
        fixture(stage.path(), "new");
        let failure = switch(root, &manifest, Some(stage.path()), || {
            fs::write(root.join("metadata.toml"), "changed metadata")?;
            Err(invalid("interrupted"))
        });
        assert!(failure.is_err());
        assert_eq!(fs::read_to_string(target.join("demo.so")).unwrap(), "old");
        assert_eq!(
            fs::read_to_string(root.join("metadata.toml")).unwrap(),
            "original metadata"
        );
        switch(root, &manifest, Some(stage.path()), || Ok(())).unwrap();
        assert_eq!(fs::read_to_string(target.join("demo.so")).unwrap(), "new");
        fs::write(stage.path().join("demo.so"), "invalid").unwrap();
        assert!(switch(root, &manifest, Some(stage.path()), || Ok(())).is_err());
        assert_eq!(fs::read_to_string(target.join("demo.so")).unwrap(), "new");
        assert_eq!(
            super::super::catalog::inspect(&[root.to_path_buf()], "demo").unwrap(),
            manifest
        );
        assert!(!target.join(".lla-verified").exists());
        switch(root, &manifest, None, || Ok(())).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("config.toml")).unwrap(),
            "my settings"
        );
        assert!(!target.join("demo.so").exists());
    }

    #[test]
    fn cleaning_after_removal_preserves_data_only_directories() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("demo");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("config.toml"), "saved=true").unwrap();
        let mut manager = super::super::PluginManager::new(crate::config::Config::default());
        manager.clean_plugins(root.path()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("config.toml")).unwrap(),
            "saved=true"
        );
    }

    #[test]
    fn transaction_unlocks_even_when_descriptor_is_duplicated() {
        let temp = tempfile::tempdir().unwrap();
        let guard = lock(temp.path()).unwrap();
        let duplicate = guard.0.try_clone().unwrap();
        drop(guard);
        let _next = lock(temp.path()).unwrap();
        drop(duplicate);
    }

    #[test]
    fn stale_journal_recovers_after_restart() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("demo")).unwrap();
        let file = root.join("demo/demo.so");
        fs::write(&file, "original").unwrap();
        let journal = Journal {
            name: "demo".into(),
            files: BTreeSet::from(["demo.so".into()]),
        };
        journal.save(root).unwrap();
        fs::write(&file, "bad replacement").unwrap();
        recover(root).unwrap();
        recover(root).unwrap();
        assert_eq!(fs::read_to_string(file).unwrap(), "original");
    }
}
