//! Presentation for human-readable reports. Keep machine data and picker
//! results out of these helpers, even when color is forced on a pipe.
use super::{
    is_no_color,
    palette::{current, Tone},
};
use colored::{ColoredString, Colorize};
use lla_plugin_utils::ui::components::LlaDialoguerTheme;
use std::fmt::Display;
use std::io::IsTerminal;
use unicode_width::UnicodeWidthStr;

/// Resolve overrides once for all renderers. A command-line choice wins over
/// the configured theme, otherwise let colored handle the environment and TTY.
pub fn configure(choice: Option<bool>, theme: &str) {
    let explicit = choice.or_else(|| (theme == "none").then_some(false));
    if let Some(value) = explicit {
        colored::control::set_override(value);
    }
    super::set_no_color(explicit == Some(false));
}

/// A picker draws on the controlling terminal, even when its result is piped.
/// Restore stdout's automatic policy before rendering the selected paths.
#[must_use]
pub struct PickerColors(bool);

pub fn picker_colors() -> PickerColors {
    let enable = !enabled()
        && !is_no_color()
        && !std::io::stdout().is_terminal()
        && (std::io::stderr().is_terminal() || std::io::stdin().is_terminal())
        && std::env::var_os("NO_COLOR").is_none()
        && std::env::var("CLICOLOR").as_deref() != Ok("0");
    if enable {
        colored::control::set_override(true);
    }
    PickerColors(enable)
}

impl Drop for PickerColors {
    fn drop(&mut self) {
        if self.0 {
            colored::control::unset_override();
        }
    }
}

pub fn enabled() -> bool {
    !is_no_color() && colored::control::SHOULD_COLORIZE.should_colorize()
}

fn paint(value: impl Display, tone: Tone) -> ColoredString {
    value.to_string().color(tone.colored())
}

pub fn heading(s: impl Display) -> ColoredString {
    paint(s, current().accent).bold()
}
pub fn label(s: impl Display) -> ColoredString {
    paint(s, current().text).bold()
}
pub fn highlight(s: impl Display) -> ColoredString {
    paint(s, current().info)
}
pub fn muted(s: impl Display) -> ColoredString {
    paint(s, current().muted)
}
pub fn success(s: impl Display) -> ColoredString {
    paint(s, current().success)
}
pub fn warning(s: impl Display) -> ColoredString {
    paint(s, current().warning)
}
pub fn danger(s: impl Display) -> ColoredString {
    paint(s, current().danger)
}
pub fn path(s: impl Display) -> ColoredString {
    paint(s, current().accent)
}
pub fn text(s: impl Display) -> ColoredString {
    paint(s, current().text)
}

/// Keep untrusted metadata on a single line, before adding our own styles.
pub fn plain(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => '�',
            _ if c.is_control() => '�',
            _ => c,
        })
        .collect()
}

pub fn timestamp(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|ts| {
            ts.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown time".to_owned())
}

pub fn width() -> usize {
    terminal_size::terminal_size_of(std::io::stdout())
        .map(|(w, _)| usize::from(w.0))
        .or_else(|| std::env::var("COLUMNS").ok()?.parse().ok())
        .unwrap_or(100)
        .clamp(1, 500)
}

/// Wrap prose on word boundaries using terminal cells, keeping paths, IDs
/// and commands intact even when a single token exceeds the screen width.
pub fn wrap(input: &str, available: usize) -> Vec<String> {
    let mut result = Vec::new();
    for paragraph in input.split('\n') {
        let mut rest = paragraph;
        let mut used = 0;
        let mut end = 0;
        for word in paragraph.split_inclusive(' ') {
            let size = word.width();
            if used > 0 && used + word.trim_end().width() > available {
                result.push(rest[..end].trim_end().to_owned());
                rest = &rest[end..];
                end = 0;
                used = 0;
            }
            end += word.len();
            used += size;
        }
        result.push(rest.trim_end().to_owned());
    }
    result
}

/// Prefer wrapping between fields. Never elide paths or split a restore command.
pub fn row(indent: usize, cells: &[ColoredString]) -> String {
    row_at_width(indent, cells, width())
}

pub fn row_at_width(indent: usize, cells: &[ColoredString], available: usize) -> String {
    let mut line = " ".repeat(indent);
    let mut used = indent;
    for (index, cell) in cells.iter().enumerate() {
        let size = cell.width();
        if index > 0 {
            if used + 2 + size > available {
                line.push('\n');
                used = indent + 2;
                line.push_str(&" ".repeat(used));
            } else {
                line.push_str("  ");
                used += 2;
            }
        }
        line.push_str(&cell.to_string());
        used += size;
    }
    line
}

pub fn field(key: &str, value: impl Display) -> String {
    field_with(key, value, |s| text(s))
}

pub fn field_with(key: &str, value: impl Display, style: impl Fn(&str) -> ColoredString) -> String {
    field_at_width(key, &plain(&value.to_string()), width(), style)
}

pub fn field_at_width(
    key: &str,
    value: &str,
    width: usize,
    style: impl Fn(&str) -> ColoredString,
) -> String {
    let key = plain(key);
    let stacked = width < 44 || key.width() > 14;
    let start = if stacked { 4 } else { 18 };
    let padding = if stacked {
        "\n    ".to_owned()
    } else {
        " ".repeat(16 - key.width())
    };
    let lines = wrap(value, width.saturating_sub(start))
        .iter()
        .map(|line| style(line).to_string())
        .collect::<Vec<_>>();
    format!(
        "  {}{padding}{}",
        label(key),
        lines.join(&format!("\n{}", " ".repeat(start)))
    )
}

/// Keep paths and identifiers whole so they remain copyable on narrow terminals.
pub fn path_field(key: &str, value: impl Display) -> String {
    path_at_width(key, &plain(&value.to_string()), width())
}

pub fn path_at_width(key: &str, value: &str, available: usize) -> String {
    let key = plain(key);
    let pad = if key.width() <= 14 && 18 + value.width() <= available {
        " ".repeat(16 - key.width())
    } else {
        "\n    ".to_owned()
    };
    format!("  {}{pad}{}", label(key), path(value))
}

/// Aligned settings are also used by the setup wizard.
pub fn setting(key: &str, value: ColoredString) {
    let available = width();
    let name = if 22 + value.width() <= available {
        format!("{key:<18}")
    } else {
        key.to_owned()
    };
    println!("{}", row_at_width(2, &[label(name), value], available));
}

pub fn toggle(value: bool, on: &str, off: &str) -> ColoredString {
    if value {
        success(on)
    } else {
        muted(off)
    }
}

pub fn limit(value: Option<usize>, noun: &str) -> ColoredString {
    match value {
        Some(n) => highlight(format!("{n} {noun}")),
        None => muted("no limit"),
    }
}

pub fn dialog() -> LlaDialoguerTheme {
    let p = current();
    LlaDialoguerTheme::from_colors(
        [
            ("success", p.success),
            ("info", p.info),
            ("error", p.danger),
            ("path", p.accent),
            ("prompt", p.text),
            ("highlight", p.accent),
            ("inactive", p.muted),
            ("separator", p.faint),
            ("warning", p.warning),
            ("accent", p.accent),
            ("gradient1", p.accent),
            ("gradient2", p.info),
            ("gradient3", p.muted),
        ]
        .map(|(name, tone)| (name.to_owned(), tone.colored()))
        .into(),
    )
}

/// Help is generated by clap. Style only its display text, never the command
/// definition used to produce completions or reference documentation.
pub fn cli_exit(error: clap::Error, args: &[String], theme: &str) -> ! {
    use std::io::{self, Write};
    if error.kind() == clap::ErrorKind::DisplayVersion {
        error.exit();
    }
    let mut choice = None;
    let mut words = args.iter().skip(1).map(String::as_str);
    while let Some(word) = words.next() {
        let mode = match word {
            "--no-color" => "never",
            "--color" => words.next().unwrap_or(""),
            "--" => break,
            _ => match word.strip_prefix("--color=") {
                Some(value) => value,
                None => continue,
            },
        };
        choice = match mode {
            "always" => Some(true),
            "never" => Some(false),
            _ => None,
        };
    }
    configure(choice, theme);
    if !enabled() {
        error.exit();
    }
    let failure = error.use_stderr();
    let mut out = String::new();
    for (index, line) in error.to_string().split_inclusive('\n').enumerate() {
        let body = line.trim_end_matches('\n');
        // Clap indents some suggestions with a literal tab.
        let trimmed = body.trim_start_matches([' ', '\t']);
        out.push_str(&body[..body.len() - trimmed.len()]);
        let painted = if index == 0 && failure {
            danger(plain(trimmed)).bold()
        } else if index == 0 || (!body.starts_with(' ') && body.ends_with(':')) {
            heading(plain(trimmed))
        } else if trimmed.starts_with('-')
            || trimmed.starts_with('<')
            || body.starts_with("    lla ")
        {
            let (key, detail) = trimmed.split_at(trimmed.find("  ").unwrap_or(trimmed.len()));
            out.push_str(&highlight(plain(key)).to_string());
            text(plain(detail))
        } else {
            text(plain(trimmed))
        };
        if !painted.is_empty() {
            out.push_str(&painted.to_string());
        }
        if line.ends_with('\n') {
            out.push('\n');
        }
    }
    if failure {
        let _ = io::stderr().lock().write_all(out.as_bytes());
        std::process::exit(2)
    }
    let _ = io::stdout().lock().write_all(out.as_bytes());
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_wrap_at_display_width_and_preserve_paths() {
        let cells = ["界".normal(), "a  b".normal()];
        assert_eq!(row_at_width(2, &cells, 10), "  界  a  b");
        assert_eq!(row_at_width(2, &cells, 9), "  界\n    a  b");
    }

    #[test]
    fn wraps_prose_without_splitting_wide_characters_or_identifiers() {
        assert_eq!(
            wrap("Go 日本 docs\nID-123456", 7),
            ["Go 日本", "docs", "ID-123456"]
        );
        assert_eq!(plain("x\n\x1b[31m\u{202e}"), "x��[31m�");
        assert_eq!(timestamp(i64::MAX), "unknown time");
    }
}
