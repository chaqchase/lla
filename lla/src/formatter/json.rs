use super::serializable::{to_serializable, SerializableEntry};
use crate::{commands::changes::Change, error::Result};
use lla_plugin_interface::proto::DecoratedEntry;
use serde::Serialize;
use std::io::Write;

#[derive(Serialize)]
pub struct ChangeRecord<'a> {
    pub path: &'a str,
    pub previous_path: Option<&'a str>,
    pub index: char,
    pub worktree: char,
    pub comparison: Option<&'a str>,
    pub exists: bool,
    pub metadata: Option<SerializableEntry>,
}

pub fn change<'a>(entry: &'a DecoratedEntry, c: &'a Change) -> ChangeRecord<'a> {
    let mut code = c.xy.chars();
    ChangeRecord {
        path: &entry.path,
        previous_path: c.old.as_deref(),
        index: code.next().unwrap_or('.'),
        worktree: code.next().unwrap_or('.'),
        comparison: c.comparison.as_deref(),
        exists: entry.metadata.is_some(),
        metadata: entry
            .metadata
            .as_ref()
            .map(|_| to_serializable(entry, Some(c.xy.clone()))),
    }
}
pub fn write_row(w: &mut impl Write, value: &impl Serialize, pretty: bool) -> Result<()> {
    let row = if pretty {
        serde_json::to_vec_pretty(value)?
    } else {
        serde_json::to_vec(value)?
    };
    w.write_all(&row)?;
    Ok(())
}
