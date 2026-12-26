use super::render_entry_name;
use super::FileFormatter;
use crate::error::Result;
use crate::plugin::PluginManager;
use crate::theme::{self, ColorValue};
use crate::utils::color;
use crate::utils::dates::local_time;
use colored::*;
use jiff::{ToSpan, ZonedDateTime};
use lla_plugin_interface::proto::DecoratedEntry;
use std::collections::BTreeMap;

pub struct TimelineFormatter {
    pub show_icons: bool,
}

impl TimelineFormatter {
    pub fn new(show_icons: bool) -> Self {
        Self { show_icons }
    }

    fn format_relative_time(dt: ZonedDateTime) -> String {
        let now = ZonedDateTime::now();
        let seconds = now.duration_since(&dt).as_secs();

        if seconds < 60 {
            "just now".to_string()
        } else if seconds / 60 < 60 {
            format!("{} mins ago", seconds / 60)
        } else if seconds / 3600 < 24 {
            format!("{} hours ago", seconds / 3600)
        } else if seconds / 86400 < 7 {
            format!("{} days ago", seconds / 86400)
        } else if seconds / 86400 < 30 {
            format!("{} weeks ago", seconds / 604800)
        } else if seconds / 86400 < 365 {
            dt.strftime("%b %d").to_string()
        } else {
            dt.strftime("%b %d, %Y").to_string()
        }
    }

    fn get_header_color() -> Color {
        let theme = color::get_theme();
        theme::color_value_to_color(&theme.colors.directory)
    }

    fn get_separator_color() -> Color {
        theme::color_value_to_color(&ColorValue::Named("bright black".to_string()))
    }

    fn get_time_color() -> Color {
        let theme = color::get_theme();
        theme::color_value_to_color(&theme.colors.date)
    }

    fn get_commit_color() -> Color {
        let theme = color::get_theme();
        theme::color_value_to_color(&theme.colors.symlink)
    }
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
enum TimeGroup {
    Today,
    Yesterday,
    LastWeek,
    LastMonth,
    Older,
}

impl TimeGroup {
    fn from_datetime(dt: ZonedDateTime) -> Self {
        let now = ZonedDateTime::now();
        let today = now.date();
        let yesterday = today - 1.days();
        let last_week = today - 7.days();
        let last_month = today - 30.days();

        let file_date = dt.date();

        if file_date == today {
            TimeGroup::Today
        } else if file_date == yesterday {
            TimeGroup::Yesterday
        } else if file_date > last_week {
            TimeGroup::LastWeek
        } else if file_date > last_month {
            TimeGroup::LastMonth
        } else {
            TimeGroup::Older
        }
    }

    fn display_name(&self) -> &'static str {
        match self {
            TimeGroup::Today => "Today",
            TimeGroup::Yesterday => "Yesterday",
            TimeGroup::LastWeek => "Last Week",
            TimeGroup::LastMonth => "Last Month",
            TimeGroup::Older => "Older",
        }
    }
}

impl FileFormatter for TimelineFormatter {
    fn format_files(
        &self,
        files: &[DecoratedEntry],
        plugin_manager: &mut PluginManager,
        _depth: Option<usize>,
    ) -> Result<String> {
        if files.is_empty() {
            return Ok(String::new());
        }
        plugin_manager.prepare_format_fields(files, "timeline");

        let mut groups: BTreeMap<TimeGroup, Vec<&DecoratedEntry>> = BTreeMap::new();

        for file in files {
            let modified = file.metadata.as_ref().map_or(0, |m| m.modified);
            let group = local_time(modified)
                .map(TimeGroup::from_datetime)
                .unwrap_or(TimeGroup::Older);
            groups.entry(group).or_default().push(file);
        }

        let mut output = String::new();

        for (group, entries) in groups {
            output.push_str(&format!(
                "\n{}\n{}\n",
                group.display_name().color(Self::get_header_color()).bold(),
                "─".repeat(40).color(Self::get_separator_color())
            ));

            for entry in entries {
                let modified = entry.metadata.as_ref().map_or(0, |m| m.modified);
                let time_str = local_time(modified)
                    .map(Self::format_relative_time)
                    .unwrap_or_else(|| "-".into())
                    .color(Self::get_time_color());

                let name = render_entry_name(entry, self.show_icons);

                let plugin_fields = plugin_manager.format_fields(entry, "timeline").join(" ");
                let plugin_info = if plugin_fields.is_empty() {
                    String::new()
                } else {
                    format!(" {}", plugin_fields.color(Self::get_commit_color()))
                };

                output.push_str(&format!("{} • {}{}\n", name, time_str, plugin_info));
            }
            output.push('\n');
        }

        Ok(output)
    }
}
