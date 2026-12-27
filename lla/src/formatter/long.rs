use super::column_config::ColumnKey;
use super::render_entry_name;
use super::FileFormatter;
use crate::config::DEFAULT_LONG_DATE_FORMAT;
use crate::error::Result;
use crate::plugin::PluginManager;
use crate::utils::color::*;
use crate::utils::dates::{date_pattern, local_time};
use crate::utils::{fs_metadata, hyperlink};

use lla_plugin_interface::proto::{DecoratedEntry, EntryMetadata};
#[cfg(unix)]
use once_cell::sync::Lazy;
use unicode_width::UnicodeWidthStr;

#[cfg(unix)]
use std::collections::HashMap;
use std::path::Path;
#[cfg(unix)]
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
#[cfg(unix)]
use users::{get_group_by_gid, get_user_by_uid};

#[cfg(unix)]
static USER_CACHE: Lazy<Mutex<HashMap<u32, String>>> = Lazy::new(|| Mutex::new(HashMap::new()));
#[cfg(unix)]
static GROUP_CACHE: Lazy<Mutex<HashMap<u32, String>>> = Lazy::new(|| Mutex::new(HashMap::new()));

pub struct LongFormatter {
    pub show_icons: bool,
    pub permission_format: String,
    pub hide_group: bool,
    pub relative_dates: bool,
    date_format: String,
    columns: Vec<ColumnKey>,
    has_plugins_column: bool,
}

impl LongFormatter {
    pub fn new(
        show_icons: bool,
        permission_format: String,
        hide_group: bool,
        relative_dates: bool,
        date_format: String,
        columns: Vec<ColumnKey>,
    ) -> Self {
        let date_format =
            date_pattern(&date_format).unwrap_or_else(|| DEFAULT_LONG_DATE_FORMAT.into());
        let filtered_columns: Vec<ColumnKey> = columns
            .into_iter()
            .filter(|column| !(hide_group && column.is_group()))
            .collect();
        let final_columns = if filtered_columns.is_empty() {
            vec![ColumnKey::Name]
        } else {
            filtered_columns
        };

        let has_plugins_column = final_columns.iter().any(|c| c.is_plugins());

        Self {
            show_icons,
            permission_format,
            hide_group,
            relative_dates,
            date_format,
            columns: final_columns,
            has_plugins_column,
        }
    }
}

impl FileFormatter for LongFormatter {
    fn format_files(
        &self,
        files: &[DecoratedEntry],
        plugin_manager: &mut PluginManager,
        _depth: Option<usize>,
    ) -> Result<String> {
        if files.is_empty() {
            return Ok(String::new());
        }
        plugin_manager.prepare_format_fields(files, "long");

        let count = self.columns.len();
        let mut widths = vec![0usize; count];
        // Keep one copy of each run of identical cells, including its measured
        // width. Only reuse values within this listing and the same column.
        let mut cells = Vec::with_capacity(files.len());
        let mut rows = Vec::with_capacity(files.len() * count);
        let mut previous = None;
        let missing_metadata = EntryMetadata::default();

        for entry in files {
            let metadata = entry.metadata.as_ref().unwrap_or(&missing_metadata);
            let plugin_text = plugin_manager.format_fields(entry, "long").join(" ");
            for (idx, column) in self.columns.iter().enumerate() {
                if previous.is_some_and(|prev| self.same_value(column, prev, metadata)) {
                    rows.push(rows[rows.len() - count]);
                    continue;
                }
                let value = self.render_column(entry, metadata, column, &plugin_text);
                // A trailing left-aligned name or path never needs padding.
                let width = if idx + 1 == count && !column.align_right() {
                    0
                } else {
                    visible_width(&value)
                };
                widths[idx] = widths[idx].max(width);
                rows.push(cells.len());
                cells.push((value, width));
            }
            previous = Some(metadata);
        }

        let mut output = String::new();
        for row in rows.chunks_exact(count) {
            append_row(
                &mut output,
                &self.columns,
                &widths,
                row.iter().map(|&i| &cells[i]),
            );
        }
        output.pop(); // final newline
        Ok(output)
    }
}

impl LongFormatter {
    fn same_value(&self, column: &ColumnKey, a: &EntryMetadata, b: &EntryMetadata) -> bool {
        match column {
            ColumnKey::Permissions => a.permissions == b.permissions && a.has_acl == b.has_acl,
            ColumnKey::User => a.uid == b.uid,
            ColumnKey::Group => a.gid == b.gid,
            ColumnKey::Size => a.size == b.size,
            ColumnKey::Modified if !self.relative_dates => a.modified == b.modified,
            ColumnKey::Created if !self.relative_dates => a.created == b.created,
            ColumnKey::Accessed if !self.relative_dates => a.accessed == b.accessed,
            _ => false,
        }
    }

    fn render_column(
        &self,
        entry: &DecoratedEntry,
        metadata: &EntryMetadata,
        column: &ColumnKey,
        plugin_text: &str,
    ) -> String {
        match column {
            ColumnKey::Permissions => {
                let mut rendered =
                    colorize_permissions(metadata.permissions, Some(&self.permission_format));
                if metadata.has_acl {
                    rendered.push('+');
                }
                rendered
            }
            ColumnKey::Inode => fs_metadata::format_inode(metadata),
            ColumnKey::HardLinks => fs_metadata::format_hard_links(metadata),
            ColumnKey::Size => colorize_size(metadata.size).to_string(),
            ColumnKey::AllocatedSize => fs_metadata::allocated_size(metadata)
                .map(|size| colorize_size(size).to_string())
                .unwrap_or_else(|| "-".to_string()),
            ColumnKey::Modified => self.format_timestamp(metadata.modified),
            ColumnKey::Created => self.format_timestamp(metadata.created),
            ColumnKey::Accessed => self.format_timestamp(metadata.accessed),
            ColumnKey::User => colorize_user(&lookup_user(metadata.uid)).to_string(),
            ColumnKey::Group => {
                if self.hide_group {
                    String::new()
                } else {
                    colorize_group(&lookup_group(metadata.gid)).to_string()
                }
            }
            ColumnKey::Xattrs => fs_metadata::format_xattrs(metadata),
            ColumnKey::Context => fs_metadata::format_context(metadata),
            ColumnKey::Mount => fs_metadata::format_mount(metadata),
            ColumnKey::Name => self.render_name(entry, metadata, plugin_text),
            ColumnKey::Path => entry.path.clone(),
            ColumnKey::Plugins => plugin_text.to_string(),
            ColumnKey::CustomField(field) => entry
                .custom_fields
                .get(field)
                .cloned()
                .unwrap_or_else(|| "-".to_string()),
        }
    }

    fn render_name(
        &self,
        entry: &DecoratedEntry,
        metadata: &EntryMetadata,
        plugin_text: &str,
    ) -> String {
        let path = Path::new(&entry.path);
        let base_name = render_entry_name(entry, self.show_icons);

        let with_target =
            if metadata.is_symlink && !entry.custom_fields.contains_key("hide_symlink_target") {
                if let Some(target) = entry.custom_fields.get("symlink_target") {
                    if entry.custom_fields.contains_key("invalid_symlink") {
                        let broken_target = crate::theme::report::danger(target);
                        format!("{} -> {} (broken)", base_name, broken_target)
                    } else {
                        let target_path = Path::new(target);
                        let resolved_target = if target_path.is_absolute() {
                            target_path.to_path_buf()
                        } else {
                            path.parent()
                                .unwrap_or_else(|| Path::new("."))
                                .join(target_path)
                        };
                        let target_label = colorize_symlink_target(target_path).to_string();
                        let target_label = hyperlink::link_path(&resolved_target, target_label);
                        format!("{} -> {}", base_name, target_label)
                    }
                } else if entry.custom_fields.contains_key("invalid_symlink") {
                    let broken_indicator = crate::theme::report::danger("(broken link)");
                    format!("{} -> {}", base_name, broken_indicator)
                } else {
                    base_name
                }
            } else {
                base_name
            };

        if self.has_plugins_column || plugin_text.is_empty() {
            with_target
        } else {
            format!("{} {}", with_target, plugin_text)
        }
    }

    fn format_timestamp(&self, seconds: u64) -> String {
        if seconds == 0 {
            return "-".to_string();
        }
        if self.relative_dates {
            let Some(time) = SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
            else {
                return "-".into();
            };
            colorize_date_relative(&time).to_string()
        } else {
            let formatted = local_time(seconds)
                .and_then(|dt| jiff::fmt::strtime::format(&self.date_format, &dt).ok())
                .unwrap_or_else(|| "-".into());
            colorize_date_text(formatted).to_string()
        }
    }

    #[cfg(test)]
    fn set_date_format(&mut self, format: &str) {
        self.date_format = date_pattern(format).unwrap();
    }
}

impl Default for LongFormatter {
    fn default() -> Self {
        Self::new(
            false,
            "symbolic".to_string(),
            false,
            false,
            DEFAULT_LONG_DATE_FORMAT.to_string(),
            vec![ColumnKey::Name],
        )
    }
}

#[cfg(unix)]
fn lookup_user(uid: u32) -> String {
    let resolved = || {
        get_user_by_uid(uid)
            .map(|u| u.name().to_string_lossy().into_owned())
            .unwrap_or_else(|| uid.to_string())
    };

    let Ok(mut cache) = USER_CACHE.lock() else {
        return resolved();
    };
    if let Some(cached) = cache.get(&uid) {
        return cached.clone();
    }
    let resolved = resolved();
    cache.insert(uid, resolved.clone());
    resolved
}

#[cfg(windows)]
fn lookup_user(_uid: u32) -> String {
    "-".to_string()
}

#[cfg(unix)]
fn lookup_group(gid: u32) -> String {
    let resolved = || {
        get_group_by_gid(gid)
            .map(|g| g.name().to_string_lossy().into_owned())
            .unwrap_or_else(|| gid.to_string())
    };

    let Ok(mut cache) = GROUP_CACHE.lock() else {
        return resolved();
    };
    if let Some(cached) = cache.get(&gid) {
        return cached.clone();
    }
    let resolved = resolved();
    cache.insert(gid, resolved.clone());
    resolved
}

#[cfg(windows)]
fn lookup_group(_gid: u32) -> String {
    "-".to_string()
}

fn visible_width(value: &str) -> usize {
    if !value.chars().any(char::is_control) {
        return value.width();
    }
    let stripped = strip_ansi_escapes::strip(value).unwrap_or_default();
    String::from_utf8_lossy(&stripped).width()
}

// Write directly from the stored cells so alignment never strips ANSI or clones text.
fn append_row<'a>(
    output: &mut String,
    columns: &[ColumnKey],
    widths: &[usize],
    row: impl IntoIterator<Item = &'a (String, usize)>,
) {
    let start = output.len();
    for (idx, (value, width)) in row.into_iter().enumerate() {
        if idx != 0 {
            output.push(' ');
        }
        let padding = std::iter::repeat_n(' ', widths[idx] - width);
        if columns[idx].align_right() {
            output.extend(padding);
            output.push_str(value);
        } else {
            output.push_str(value);
            output.extend(padding);
        }
    }
    output.truncate(start + output[start..].trim_end().len());
    output.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(value: &str) -> String {
        let stripped = strip_ansi_escapes::strip(value).unwrap_or_default();
        String::from_utf8_lossy(&stripped).into_owned()
    }

    fn expected(seconds: u64, format: &str) -> String {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        jiff::ZonedDateTime::try_from(time)
            .unwrap()
            .strftime(format)
            .to_string()
    }

    #[test]
    fn alignment_preserves_colored_wide_text_and_empty_rows() {
        let name = "\x1b[31m界\x1b[0m";
        let number = "\x1b[32m1\x1b[0m";
        let mut output = String::new();
        let columns = [ColumnKey::Name, ColumnKey::Size, ColumnKey::Path];
        let widths = [4, 3, 4];
        let row = [
            (name.into(), visible_width(name)),
            (number.into(), visible_width(number)),
            ("a".into(), visible_width("a")),
        ];
        append_row(&mut output, &columns, &widths, &row);
        append_row(
            &mut output,
            &columns,
            &widths,
            &[("".into(), 0), ("".into(), 0), ("".into(), 0)],
        );
        assert_eq!(output, format!("{name}     {number} a\n\n"));
    }

    #[test]
    fn repeated_metadata_preserves_acl_names_custom_fields_and_numeric_alignment() {
        let formatter = LongFormatter {
            columns: vec![
                ColumnKey::Permissions,
                ColumnKey::Name,
                ColumnKey::CustomField("note".into()),
                ColumnKey::Size,
            ],
            ..Default::default()
        };
        let entry = |path: &str, note: &str, size, has_acl| DecoratedEntry {
            path: path.into(),
            metadata: Some(EntryMetadata {
                permissions: 0o100644,
                size,
                has_acl,
                ..Default::default()
            }),
            custom_fields: [("note".into(), note.into())].into(),
            ..Default::default()
        };
        let files = [
            entry("a", "x", 2, false),
            entry("界", "y", 2, false),
            entry("c", "z", 2, true),
            entry("d", "w", 123, false),
        ];
        let mut manager = PluginManager::new(crate::config::Config::default());
        let output = formatter.format_files(&files, &mut manager, None).unwrap();
        assert_eq!(
            plain(&output),
            "-rw-r--r--  a  x   2B\n-rw-r--r--  界 y   2B\n-rw-r--r--+ c  z   2B\n-rw-r--r--  d  w 123B"
        );
    }

    #[test]
    fn reuse_is_specific_to_the_column_and_absolute_dates() {
        let mut formatter = LongFormatter::default();
        let a = EntryMetadata::default();
        let b = EntryMetadata {
            modified: 10,
            uid: 42,
            ..Default::default()
        };
        assert!(formatter.same_value(&ColumnKey::Group, &a, &b));
        assert!(!formatter.same_value(&ColumnKey::User, &a, &b));
        assert!(!formatter.same_value(&ColumnKey::Modified, &a, &b));
        assert!(formatter.same_value(&ColumnKey::Modified, &b, &b));
        formatter.relative_dates = true;
        assert!(!formatter.same_value(&ColumnKey::Modified, &b, &b));
    }

    #[test]
    fn default_timestamp_format_is_unchanged() {
        let formatter = LongFormatter::default();
        let seconds = 1_700_000_000;

        assert_eq!(
            plain(&formatter.format_timestamp(seconds)),
            expected(seconds, DEFAULT_LONG_DATE_FORMAT)
        );
    }

    #[test]
    fn custom_timestamp_format_can_include_year() {
        let mut formatter = LongFormatter::default();
        formatter.set_date_format("%Y-%m-%d %H:%M");
        let seconds = 1_700_000_000;

        assert_eq!(
            plain(&formatter.format_timestamp(seconds)),
            expected(seconds, "%Y-%m-%d %H:%M")
        );
    }

    #[test]
    fn relative_dates_take_precedence_over_custom_format() {
        let mut formatter = LongFormatter {
            relative_dates: true,
            ..Default::default()
        };
        formatter.set_date_format("%Y-%m-%d %H:%M");
        let seconds = 1_700_000_000;

        let rendered = plain(&formatter.format_timestamp(seconds));

        assert_ne!(rendered, expected(seconds, "%Y-%m-%d %H:%M"));
        assert!(
            rendered.contains("ago") || rendered.contains("from now") || rendered == "now",
            "unexpected relative date output: {}",
            rendered
        );
    }

    #[test]
    fn zero_timestamp_renders_placeholder() {
        let mut formatter = LongFormatter::default();
        formatter.set_date_format("%Y-%m-%d %H:%M");

        assert_eq!(formatter.format_timestamp(0), "-");
    }
}
