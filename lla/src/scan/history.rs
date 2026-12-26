//! State is outside the working directory. Usage reports and cleanup records
//! live in separate stores so report retention cannot touch recovery payloads.
use super::{format::visible, now, options::Operation, simplify};
use crate::error::{LlaError, Result};
use lla_plugin_utils::trash::TrashStore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::fs;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

pub fn root() -> Result<PathBuf> {
    dirs::home_dir()
        .map(|home| home.join(".config/lla/scan"))
        .ok_or_else(|| LlaError::Other("No home directory for scan state".into()))
}

pub fn write(path: &Path, data: &impl Serialize, replace: bool) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut out = BufWriter::new(file.as_file_mut());
        serde_json::to_writer(&mut out, data)?;
        out.flush()?;
    }
    file.as_file().sync_all()?;
    if replace {
        file.persist(path)
    } else {
        file.persist_noclobber(path)
    }
    .map_err(|err| LlaError::Other(format!("Cannot save {}: {}", path.display(), err.error)))?;
    Ok(())
}

pub fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let file =
        fs::File::open(path).map_err(|e| LlaError::Other(format!("{}: {e}", path.display())))?;
    serde_json::from_reader(BufReader::new(file))
        .map_err(|e| LlaError::Other(format!("Invalid scan data in {}: {e}", path.display())))
}

pub fn id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nano = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{nano:020}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn pins() -> Result<Vec<PathBuf>> {
    let file = root()?.join("pins.json");
    if file.try_exists()? {
        read(&file)
    } else {
        Ok(Vec::new())
    }
}

pub fn absolute(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map(simplify)
        .map_err(|e| LlaError::Other(format!("Cannot locate {}: {e}", path.display())))
}

pub fn manage(op: &Operation, as_json: bool) -> Result<()> {
    match op {
        Operation::History => history(&root()?, &TrashStore::for_plugin_data(), as_json),
        Operation::Restore(id) => {
            let store = TrashStore::for_plugin_data();
            let mut record = Record::start(&root()?, Path::new(id), "restore", 0)?;
            let restored = store.restore(id);
            match &restored {
                Ok(path) => {
                    record.path = path.clone();
                    record.restore_id = Some(id.clone());
                    record.state = "restored".into();
                }
                Err(err) => {
                    record.state = "failed".into();
                    record.error = Some(err.clone());
                }
            }
            record.commit()?;
            let path = restored.map_err(LlaError::Other)?;
            if as_json {
                println!("{}", json!({"restored":path,"id":id}));
            } else {
                println!("Restored to {}", visible(&path));
            }
            Ok(())
        }
        Operation::Baselines | Operation::ClearBaselines => {
            super::baseline::manage(&root()?, matches!(op, Operation::ClearBaselines), as_json)
        }
        Operation::Pins | Operation::Protect(_) | Operation::Unprotect(_) => {
            let mut entries = pins()?;
            match op {
                Operation::Protect(path) => {
                    entries.push(absolute(path)?);
                    entries.sort();
                    entries.dedup();
                }
                Operation::Unprotect(path) => {
                    let path = absolute(path).or_else(|_| std::path::absolute(path))?;
                    let before = entries.len();
                    entries.retain(|item| item != &path);
                    if before == entries.len() {
                        return Err(LlaError::Other(format!("No pin for {}", path.display())));
                    }
                }
                _ => {}
            }
            if !matches!(op, Operation::Pins) {
                let dir = root()?;
                fs::create_dir_all(&dir)?;
                write(&dir.join("pins.json"), &entries, true)?;
            }
            if as_json {
                println!("{}", json!({"pins":entries}));
            } else if entries.is_empty() {
                println!("No persistent pins.");
            } else {
                for path in entries {
                    println!("Protected  {}", visible(&path));
                }
            }
            Ok(())
        }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Record {
    #[serde(skip)]
    file: PathBuf,
    pub path: PathBuf,
    at: i64,
    action: String,
    bytes: u64,
    pub state: String,
    pub restore_id: Option<String>,
    pub error: Option<String>,
}

impl Record {
    /// Persist intent first. A crash leaves the pending entry and the managed
    /// store still exposes its own IDs even if we never saved the final result.
    pub fn start(root: &Path, path: &Path, action: &str, bytes: u64) -> Result<Self> {
        let dir = root.join("actions");
        fs::create_dir_all(&dir)?;
        let record = Self {
            file: dir.join(format!("{}.json", id())),
            path: path.to_path_buf(),
            at: now(),
            action: action.into(),
            bytes,
            state: "pending".into(),
            restore_id: None,
            error: None,
        };
        write(&record.file, &record, false)?;
        Ok(record)
    }
    pub fn commit(&self) -> Result<()> {
        write(&self.file, self, true)
    }
}

fn records(root: &Path) -> Result<Vec<Record>> {
    let dir = root.join("actions");
    let mut entries = Vec::new();
    if dir.try_exists()? {
        for f in fs::read_dir(dir)? {
            let f = f?;
            if f.file_type()?.is_file() && f.path().extension().is_some_and(|ext| ext == "json") {
                entries.push(f.path());
            }
        }
    }
    entries.sort_unstable();
    entries.into_iter().rev().map(|p| read(&p)).collect()
}

fn history(root: &Path, store: &TrashStore, as_json: bool) -> Result<()> {
    let actions = records(root)?;
    let managed = store.list().map_err(LlaError::Other)?;
    let mut items = Vec::new();
    for item in managed {
        let available = fs::symlink_metadata(&item.stored_path).is_ok();
        if !as_json {
            let advice = if available {
                format!("lla scan --restore {}", item.id)
            } else {
                "missing payload".into()
            };
            println!(
                "{}  {}  {advice}",
                item.deleted_at,
                visible(&item.original_path)
            );
        }
        items.push(json!({"id":item.id,"path":item.original_path,"bytes":item.size,"deleted_at":item.deleted_at,"available":available}));
    }
    if as_json {
        println!("{}", json!({"actions":actions,"quarantine":items}));
    } else {
        if actions.is_empty() && items.is_empty() {
            println!("No cleanup history.");
        }
        for item in actions {
            let guidance = match (item.action.as_str(), item.state.as_str()) {
                (_, "pending") => "interrupted or in progress, check both locations",
                (_, "failed") => item.error.as_deref().unwrap_or("failed"),
                ("trash", _) => "restore from system Trash or Recycle Bin",
                ("delete", _) => "permanent, cannot be undone",
                _ => "",
            };
            println!(
                "{}  {}  {}  {}  {guidance}",
                item.at,
                item.action,
                item.state,
                visible(&item.path)
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intent_survives_interruption() {
        let temp = tempfile::tempdir().unwrap();
        let mut action = Record::start(temp.path(), Path::new("x"), "quarantine", 12).unwrap();
        assert_eq!(records(temp.path()).unwrap()[0].state, "pending");
        action.state = "done".into();
        action.commit().unwrap();
        let actions = records(temp.path()).unwrap();
        assert_eq!(actions.len(), 1);
        assert_eq!(actions[0].state, "done");
    }
}
