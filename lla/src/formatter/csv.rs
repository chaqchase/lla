use super::serializable::SerializableEntry;
use crate::error::Result;
pub fn header<W: std::io::Write>(wtr: &mut csv::Writer<W>) -> Result<()> {
    wtr.write_record([
        "path",
        "name",
        "extension",
        "file_type",
        "size_bytes",
        "modified",
        "created",
        "accessed",
        "mode_octal",
        "owner_user",
        "owner_group",
        "inode",
        "hard_links",
        "allocated_size_bytes",
        "xattrs",
        "has_acl",
        "security_context",
        "mount_point",
        "mount_source",
        "filesystem",
        "symlink_target",
        "is_hidden",
        "git_status",
    ])?;

    Ok(())
}
pub fn row<W: std::io::Write>(wtr: &mut csv::Writer<W>, serial: SerializableEntry) -> Result<()> {
    wtr.write_record(&[
        serial.path,
        serial.name,
        serial.extension.unwrap_or_default(),
        serial.file_type,
        serial.size_bytes.to_string(),
        serial.modified,
        serial.created.unwrap_or_default(),
        serial.accessed.unwrap_or_default(),
        serial.mode_octal,
        serial.owner_user.unwrap_or_default(),
        serial.owner_group.unwrap_or_default(),
        serial.inode.map(|v| v.to_string()).unwrap_or_default(),
        serial.hard_links.map(|v| v.to_string()).unwrap_or_default(),
        serial
            .allocated_size_bytes
            .map(|v| v.to_string())
            .unwrap_or_default(),
        serde_json::to_string(&serial.xattrs).unwrap_or_else(|_| "{}".to_string()),
        serial.has_acl.to_string(),
        serial.security_context.unwrap_or_default(),
        serial.mount_point.unwrap_or_default(),
        serial.mount_source.unwrap_or_default(),
        serial.filesystem.unwrap_or_default(),
        serial.symlink_target.unwrap_or_default(),
        serial.is_hidden.to_string(),
        serial.git_status.unwrap_or_default(),
    ])?;
    Ok(())
}
