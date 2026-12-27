//! Terminal presentation for structured action results. Machine encoders
//! keep the original column names, units, types and nested values.
use super::typed_value_plain;
use crate::scan::format::{size, width};
use crate::theme::report;
use colored::ColoredString;
use lla_plugin_interface::proto::{typed_value::Value, TableValue, TypedValue};

pub(super) fn warn(message: impl std::fmt::Display) {
    eprintln!(
        "{} {}",
        report::warning("Warning:"),
        report::plain(&message.to_string())
    );
}

pub(super) fn issue(mark: ColoredString, message: impl std::fmt::Display) {
    let indent = width(&mark) + 5;
    for (i, line) in report::wrap(
        &report::plain(&message.to_string()),
        report::width().saturating_sub(indent),
    )
    .iter()
    .enumerate()
    {
        if i == 0 {
            println!("    {mark} {}", report::text(line));
        } else {
            println!("{:indent$}{}", "", report::text(line));
        }
    }
}

// Text plugins own their layout. Keep their explicit colors if requested,
// theme plain content, and suppress plugin ANSI on an unstyled output stream.
pub(super) fn plugin_text(text: String, enabled: bool) -> String {
    if text.contains('\x1b') {
        if !enabled {
            return console::strip_ansi_codes(&text).into_owned();
        }
    } else if enabled && !text.is_empty() {
        return report::text(text).to_string();
    }
    text
}

fn label(key: &str) -> String {
    let mut title = report::plain(key).replace('_', " ");
    if let Some(first) = title.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    title
}

fn scalar(value: &TypedValue) -> String {
    match &value.value {
        None | Some(Value::NullValue(_)) => "—".to_owned(),
        Some(Value::BytesValue(n)) => size(*n),
        Some(Value::TimestampValue(secs)) => {
            report::timestamp(i64::try_from(*secs).unwrap_or(i64::MAX))
        }
        _ => report::plain(&typed_value_plain(value)),
    }
}

fn style(value: &TypedValue, text: &str) -> ColoredString {
    match &value.value {
        Some(Value::PathValue(_)) => report::path(text),
        None | Some(Value::NullValue(_)) => report::muted(text),
        Some(Value::StringValue(_)) => report::text(text),
        _ => report::highlight(text),
    }
}

fn field(key: &str, plain: &str, value: &TypedValue, available: usize) -> String {
    if matches!(&value.value, Some(Value::PathValue(_))) {
        report::path_at_width(key, plain, available)
    } else {
        report::field_at_width(key, plain, available, |s| style(value, s))
    }
}

fn value_lines(
    out: &mut Vec<String>,
    key: Option<&str>,
    value: &TypedValue,
    indent: usize,
    available: usize,
) {
    let prefix = " ".repeat(indent);
    match &value.value {
        Some(Value::ObjectValue(object)) if !object.fields.is_empty() => {
            if let Some(key) = key {
                out.push(format!("{prefix}  {}", report::label(key)));
            }
            let mut fields = object.fields.iter().collect::<Vec<_>>();
            fields.sort_by_key(|(name, _)| *name);
            let next = indent + if key.is_some() { 2 } else { 0 };
            for (name, child) in fields {
                value_lines(out, Some(&label(name)), child, next, available);
            }
        }
        Some(Value::ListValue(list)) if !list.values.is_empty() => {
            if let Some(key) = key {
                out.push(format!("{prefix}  {}", report::label(key)));
            }
            for child in &list.values {
                value_lines(out, Some("•"), child, indent + 2, available);
            }
        }
        _ => {
            let plain = match value.value {
                Some(Value::ObjectValue(_) | Value::ListValue(_)) => "None".to_owned(),
                _ => scalar(value),
            };
            if let Some(key) = key.filter(|k| *k != "•") {
                let field = field(key, &plain, value, available.saturating_sub(indent));
                out.extend(field.lines().map(|line| format!("{prefix}{line}")));
            } else {
                let indent = if key.is_some() { "  • " } else { "  " };
                let lines = if matches!(&value.value, Some(Value::PathValue(_))) {
                    vec![plain]
                } else {
                    report::wrap(
                        &plain,
                        available.saturating_sub(width(&prefix) + width(indent)),
                    )
                };
                for (i, line) in lines.iter().enumerate() {
                    let pad = if i == 0 {
                        indent.to_string()
                    } else {
                        " ".repeat(width(indent))
                    };
                    out.push(format!("{prefix}{pad}{}", style(value, line)));
                }
            }
        }
    }
}

pub(super) fn value(value: &TypedValue) -> String {
    let mut lines = Vec::new();
    value_lines(&mut lines, None, value, 0, report::width());
    lines.join("\n")
}

/// Table actions have a validated scalar schema. Stack cells by record when
/// full columns cannot fit. Do not cut off long paths or identifiers.
pub(super) fn table(table: &TableValue, available: usize) -> String {
    let columns = table
        .columns
        .iter()
        .map(|key| label(key))
        .collect::<Vec<_>>();
    let mut widths = columns.iter().map(|key| width(key)).collect::<Vec<_>>();
    for row in &table.rows {
        for (w, cell) in widths.iter_mut().zip(&row.cells) {
            *w = (*w).max(width(&scalar(cell)));
        }
    }
    let compact = widths.iter().sum::<usize>() + columns.len() * 2 <= available;
    let mut lines = Vec::new();
    if compact || table.rows.is_empty() {
        let header = columns.iter().map(report::label).collect::<Vec<_>>();
        lines.push(aligned(&header, &widths));
    }
    for (index, row) in table.rows.iter().enumerate() {
        if compact {
            let cells = row
                .cells
                .iter()
                .map(|cell| style(cell, &scalar(cell)))
                .collect::<Vec<_>>();
            lines.push(aligned(&cells, &widths));
        } else {
            if index > 0 {
                lines.push(String::new());
            }
            for (key, cell) in columns.iter().zip(&row.cells) {
                lines.push(field(key, &scalar(cell), cell, available));
            }
        }
    }
    if table.rows.is_empty() {
        lines.push(format!("  {}", report::muted("No rows.")));
    }
    lines.join("\n")
}

fn aligned(cells: &[ColoredString], widths: &[usize]) -> String {
    let mut line = String::new();
    for (i, (cell, &w)) in cells.iter().zip(widths).enumerate() {
        line.push_str("  ");
        line.push_str(&cell.to_string());
        if i + 1 < cells.len() {
            line.push_str(&" ".repeat(w.saturating_sub(width(cell))));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use lla_plugin_interface::proto::{ObjectValue, TableRow};

    fn typed(value: Value) -> TypedValue {
        TypedValue { value: Some(value) }
    }

    #[test]
    fn plugin_text_respects_color_controls_and_preserves_line_breaks() {
        let styled = "\x1b[31mone\x1b[0m\ntwo";
        assert_eq!(plugin_text(styled.to_owned(), false), "one\ntwo");
        assert_eq!(plugin_text(styled.to_owned(), true), styled);
        assert!(plugin_text(String::new(), true).is_empty());
    }

    #[test]
    fn objects_render_labels_and_sizes_without_changing_encoded_fields() {
        let input = typed(Value::ObjectValue(ObjectValue {
            fields: [
                ("file_size".into(), typed(Value::BytesValue(2000))),
                ("path".into(), typed(Value::PathValue("a\nb".into()))),
            ]
            .into(),
        }));
        let rendered = value(&input);
        let visible = console::strip_ansi_codes(&rendered);
        assert!(visible.contains("File size") && visible.contains("2.0 kB"));
        assert!(visible.contains("a�b"));
        assert_eq!(super::super::typed_value_json(&input)["file_size"], 2000);
    }

    #[test]
    fn table_aligns_wide_cells_and_stacks_instead_of_truncating() {
        let input = TableValue {
            columns: vec!["id".into(), "path".into()],
            rows: vec![TableRow {
                cells: vec![
                    typed(Value::StringValue("界".into())),
                    typed(Value::PathValue("some file".into())),
                ],
            }],
        };
        assert_eq!(
            console::strip_ansi_codes(&table(&input, 80)),
            "  Id  Path\n  界  some file"
        );
        let narrow = table(&input, 10);
        assert!(narrow.lines().count() >= 2 && narrow.contains("some file"));
    }
}
