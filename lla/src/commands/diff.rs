use crate::commands::args::{DiffCommand, DiffTarget};
use crate::error::{LlaError, Result};
use crate::scan::format::size as human_size;
use crate::theme::report;
use colored::ColoredString;
use ignore::WalkBuilder;
use similar::TextDiff;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str;
use unicode_width::UnicodeWidthStr;

pub fn run(diff: DiffCommand) -> Result<()> {
    let DiffCommand {
        left,
        target,
        exact,
    } = diff;
    let left_entry = resolve_path(&left)?;

    match target {
        DiffTarget::Directory(right) => {
            let right_entry = resolve_path(&right)?;
            match (left_entry.kind, right_entry.kind) {
                (PathKind::Directory, PathKind::Directory) => {
                    diff_directories(&left_entry.path, &right_entry.path, exact)
                }
                (PathKind::File, PathKind::File) => diff_files(&left_entry.path, &right_entry.path),
                (PathKind::Directory, PathKind::File) => Err(LlaError::Other(format!(
                    "Cannot diff directory '{}' against file '{}'",
                    left_entry.path.display(),
                    right_entry.path.display()
                ))),
                (PathKind::File, PathKind::Directory) => Err(LlaError::Other(format!(
                    "Cannot diff file '{}' against directory '{}'",
                    left_entry.path.display(),
                    right_entry.path.display()
                ))),
            }
        }
        DiffTarget::Git { reference } => match left_entry.kind {
            PathKind::Directory => diff_directory_with_git(&left_entry.path, &reference),
            PathKind::File => diff_file_with_git(&left_entry.path, &reference),
        },
    }
}

struct ResolvedPath {
    path: PathBuf,
    kind: PathKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathKind {
    File,
    Directory,
}

fn resolve_path(path: &str) -> Result<ResolvedPath> {
    let pb = PathBuf::from(path);
    let canonical = pb.canonicalize().map_err(|_| {
        LlaError::Other(format!(
            "Path '{}' does not exist or is not accessible",
            path
        ))
    })?;
    let metadata = canonical.metadata().map_err(|e| {
        LlaError::Other(format!(
            "Failed to inspect '{}': {}",
            canonical.display(),
            e
        ))
    })?;

    let kind = if metadata.is_dir() {
        PathKind::Directory
    } else if metadata.is_file() {
        PathKind::File
    } else {
        return Err(LlaError::Other(format!(
            "Path '{}' is not a regular file or directory",
            path
        )));
    };

    Ok(ResolvedPath {
        path: canonical,
        kind,
    })
}

fn equal_files(a: &Path, b: &Path) -> Result<bool> {
    use std::io::Read;
    let ma = a.symlink_metadata()?;
    let mb = b.symlink_metadata()?;
    if ma.is_symlink() || mb.is_symlink() {
        return Ok(ma.is_symlink() && mb.is_symlink() && fs::read_link(a)? == fs::read_link(b)?);
    }
    if !ma.is_file() || !mb.is_file() {
        return Err(LlaError::Other(format!(
            "Cannot compare special file {}",
            a.display()
        )));
    }
    let (mut x, mut y) = (fs::File::open(a)?, fs::File::open(b)?);
    let (mut l, mut r) = ([0u8; 32768], [0u8; 32768]);
    loop {
        let n = x.read(&mut l)?;
        if n == 0 {
            return Ok(y.read(&mut r)? == 0);
        }
        y.read_exact(&mut r[..n])?;
        if l[..n] != r[..n] {
            return Ok(false);
        }
    }
}
fn diff_directories(left: &Path, right: &Path, exact: bool) -> Result<()> {
    let left_entries = collect_local_entries(left)?;
    let right_entries = collect_local_entries(right)?;

    let mut changed = BTreeSet::new();
    if exact {
        for (key, size) in &left_entries {
            if right_entries.get(key) == Some(size)
                && !equal_files(&left.join(key), &right.join(key))?
            {
                changed.insert(key.clone());
            }
        }
    }
    render_diff(
        &changed,
        &left.display().to_string(),
        &right.display().to_string(),
        left_entries,
        right_entries,
        if exact {
            "Paths and file contents"
        } else {
            "Paths and sizes only. Use --exact to compare contents."
        },
    )
}

fn diff_directory_with_git(left: &Path, reference: &str) -> Result<()> {
    let mut left_entries = collect_local_entries(left)?;
    let git_entries = collect_git_entries(left, reference)?;
    // A tracked file can be covered by an ignore rule added after the commit.
    for name in git_entries
        .keys()
        .filter(|name| !left_entries.contains_key(*name))
        .cloned()
        .collect::<Vec<_>>()
    {
        if Path::new(&name)
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Err(LlaError::Other("Invalid Git path".into()));
        }
        match left.join(&name).symlink_metadata() {
            Ok(meta) if !meta.is_dir() => {
                left_entries.insert(name, meta.len());
            }
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
            _ => {}
        }
    }

    // When comparing against git we treat the git reference as the "left"/baseline
    // side so that additions/removals are reported from the perspective of the
    // working tree (i.e. files that exist locally but not in git show up as added).
    let changed = super::changes::since_paths(left, reference)?;
    render_diff(
        &changed,
        &format!("git:{}", reference),
        &left.display().to_string(),
        git_entries,
        left_entries,
        "Git reference and working tree",
    )
}

fn diff_files(left: &Path, right: &Path) -> Result<()> {
    let left_bytes = read_file_bytes(left)?;
    let right_bytes = read_file_bytes(right)?;

    render_file_diff(
        &left.display().to_string(),
        &right.display().to_string(),
        &left_bytes,
        &right_bytes,
        None,
    )
}

fn diff_file_with_git(path: &Path, reference: &str) -> Result<()> {
    let repo_root = git_repo_root(path)?;
    let oid = super::changes::reference(&repo_root, reference)?;
    let relative = path.strip_prefix(&repo_root).map_err(|_| {
        LlaError::Other(format!(
            "File '{}' is outside the git repository",
            path.display()
        ))
    })?;
    let git_path = to_git_path(relative);
    let (baseline_bytes, missing_baseline) = match read_git_blob(&repo_root, &oid, &git_path)? {
        Some(bytes) => (bytes, false),
        None => (Vec::new(), true),
    };
    let working_bytes = read_file_bytes(path)?;
    let note = missing_baseline.then_some("File added since the selected Git reference.");

    render_file_diff(
        &format!("git:{}:{}", reference, git_path),
        &path.display().to_string(),
        &baseline_bytes,
        &working_bytes,
        note,
    )
}

fn read_file_bytes(path: &Path) -> Result<Vec<u8>> {
    fs::read(path)
        .map_err(|e| LlaError::Other(format!("Failed to read file '{}': {}", path.display(), e)))
}

fn read_git_blob(repo_root: &Path, reference: &str, git_path: &str) -> Result<Option<Vec<u8>>> {
    let spec = format!("{}:{}", reference, git_path);
    let ls_output = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("ls-tree")
        .arg(reference)
        .arg("--")
        .arg(git_path)
        .current_dir(repo_root)
        .output()?;
    if !ls_output.status.success() {
        return Err(LlaError::Other(format!(
            "git ls-tree failed: {}",
            String::from_utf8_lossy(&ls_output.stderr).trim()
        )));
    }
    if ls_output.stdout.is_empty() {
        return Ok(None);
    }

    let output = Command::new("git")
        .arg("show")
        .arg(&spec)
        .current_dir(repo_root)
        .output()?;
    if !output.status.success() {
        return Err(LlaError::Other(format!(
            "git show failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    Ok(Some(output.stdout))
}

fn render_file_diff(
    left_label: &str,
    right_label: &str,
    left_bytes: &[u8],
    right_bytes: &[u8],
    note: Option<&str>,
) -> Result<()> {
    print_comparison(left_label, right_label);
    if let Some(note) = note {
        println!(
            "{}",
            report::field_with("Status", note, |s| report::highlight(s))
        );
    }

    if left_bytes == right_bytes {
        println!("  {}", report::success("No differences found."));
        return Ok(());
    }

    let left_size = left_bytes.len() as u64;
    let right_size = right_bytes.len() as u64;
    let size_delta = right_size as i64 - left_size as i64;

    println!("\n{}", report::heading("Summary"));
    println!(
        "{}",
        report::row(
            2,
            &[
                report::label("Size   "),
                report::highlight(human_size(left_size)),
                report::muted("→"),
                report::highlight(human_size(right_size)),
                format_delta_with_percent(size_delta, Some(left_size), Some(right_size)),
            ]
        )
    );

    match (str::from_utf8(left_bytes), str::from_utf8(right_bytes)) {
        (Ok(left_text), Ok(right_text)) => {
            let left_lines = count_lines(left_text);
            let right_lines = count_lines(right_text);
            let line_delta = right_lines as i64 - left_lines as i64;
            println!(
                "{}",
                report::row(
                    2,
                    &[
                        report::label("Lines  "),
                        report::text(left_lines),
                        report::muted("→"),
                        report::text(right_lines),
                        format_line_delta(line_delta),
                    ]
                )
            );
            println!();
            write_text_diff(
                std::io::stdout().lock(),
                left_label,
                right_label,
                left_text,
                right_text,
            )?;
        }
        _ => {
            println!(
                "{}",
                report::row(
                    2,
                    &[
                        report::label("Content"),
                        report::warning("Binary files differ.")
                    ]
                )
            );
        }
    }

    Ok(())
}

fn count_lines(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

fn format_line_delta(delta: i64) -> ColoredString {
    match delta.cmp(&0) {
        std::cmp::Ordering::Equal => report::muted("0"),
        std::cmp::Ordering::Greater => report::success(format!("+{delta}")),
        std::cmp::Ordering::Less => report::danger(delta),
    }
}

/// Used by both file comparisons and the finder’s Git patch preview.
pub(crate) fn patch_line(line: &str) -> ColoredString {
    if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("diff --git ") {
        report::label(line)
    } else if line.starts_with('+') {
        report::success(line)
    } else if line.starts_with('-') {
        report::danger(line)
    } else if line.starts_with("@@") {
        report::highlight(line)
    } else if line.starts_with("index ") || line.starts_with("\\ No newline") {
        report::muted(line)
    } else {
        report::text(line)
    }
}

/// Escape untrusted file names before building patch headers. Within a hunk
/// tabs are indentation, but CR must remain visible for CRLF-only changes.
fn escape_patch_text(text: &str, keep_tabs: bool) -> std::borrow::Cow<'_, str> {
    let unsafe_char = |c: char| {
        (c.is_control() && !(keep_tabs && c == '\t'))
            || matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let Some(start) = text.find(unsafe_char) else {
        return text.into();
    };
    let mut out = text[..start].to_owned();
    for c in text[start..].chars() {
        if unsafe_char(c) {
            out.extend(c.escape_default());
        } else {
            out.push(c);
        }
    }
    out.into()
}

fn write_text_diff(
    mut out: impl std::io::Write,
    left_label: &str,
    right_label: &str,
    left_text: &str,
    right_text: &str,
) -> std::io::Result<()> {
    let diff = TextDiff::from_lines(left_text, right_text);
    let diff_text = diff
        .unified_diff()
        .context_radius(3)
        .header(
            &escape_patch_text(left_label, false),
            &escape_patch_text(right_label, false),
        )
        .to_string();

    for line in diff_text.split_terminator('\n') {
        writeln!(out, "{}", patch_line(&escape_patch_text(line, true)))?;
    }
    Ok(())
}

fn collect_local_entries(root: &Path) -> Result<BTreeMap<String, u64>> {
    let mut entries = BTreeMap::new();

    let mut builder = WalkBuilder::new(root);
    builder
        .follow_links(false)
        .hidden(false)
        .git_ignore(true)
        .git_exclude(true)
        .parents(true);

    for dent in builder.build() {
        let entry = dent.map_err(|e| {
            LlaError::Other(format!(
                "Failed to read directory '{}': {}",
                root.display(),
                e
            ))
        })?;

        let path = entry.path();
        if path == root {
            continue;
        }

        if entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false) {
            continue;
        }

        if is_git_internal(path, root) {
            continue;
        }

        let rel = path.strip_prefix(root).unwrap_or(path);
        if rel.as_os_str().is_empty() {
            continue;
        }

        let metadata = entry
            .metadata()
            .or_else(|_| path.symlink_metadata())
            .map_err(|e| {
                LlaError::Other(format!(
                    "Failed to read metadata for '{}': {}",
                    path.display(),
                    e
                ))
            })?;

        let path_string = rel
            .to_str()
            .ok_or_else(|| LlaError::Other("Cannot compare a non-UTF-8 path".into()))?;
        let path_string = if cfg!(windows) {
            path_string.replace('\\', "/")
        } else {
            path_string.to_owned()
        };
        entries.insert(path_string, metadata.len());
    }

    Ok(entries)
}

fn is_git_internal(path: &Path, root: &Path) -> bool {
    match path.strip_prefix(root) {
        Ok(relative) => relative
            .components()
            .any(|component| component.as_os_str() == ".git"),
        Err(_) => false,
    }
}

fn collect_git_entries(root: &Path, reference: &str) -> Result<BTreeMap<String, u64>> {
    let repo_root = git_repo_root(root)?;
    let relative = root
        .strip_prefix(&repo_root)
        .map_err(|_| {
            LlaError::Other(format!(
                "Directory '{}' is outside the git repository",
                root.display()
            ))
        })?
        .to_path_buf();

    let relative_git_path = to_git_path(&relative);
    let filter_arg = if relative_git_path.is_empty() {
        ".".to_string()
    } else {
        relative_git_path.clone()
    };

    let oid = super::changes::reference(&repo_root, reference)?;
    let output = Command::new("git")
        .arg("--literal-pathspecs")
        .arg("ls-tree")
        .arg("-r")
        .arg("--long")
        .arg("-z")
        .arg(oid)
        .arg("--")
        .arg(&filter_arg)
        .current_dir(&repo_root)
        .output()?;

    if !output.status.success() {
        return Err(LlaError::Other(format!(
            "git ls-tree failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let mut entries = BTreeMap::new();
    for line in String::from_utf8_lossy(&output.stdout).split('\0') {
        if line.trim().is_empty() {
            continue;
        }
        let Some(tab_index) = line.find('\t') else {
            continue;
        };
        let meta = &line[..tab_index];
        let path_part = &line[tab_index + 1..];
        let mut meta_parts = meta.split_whitespace();
        let _mode = meta_parts.next();
        let kind = meta_parts.next().unwrap_or("");
        let _object = meta_parts.next();
        let size_str = meta_parts.next().unwrap_or("0");

        if kind != "blob" {
            continue;
        }

        let size = size_str.parse::<u64>().unwrap_or(0);
        if let Some(rel_path) = relativize_git_path(path_part, &relative_git_path) {
            if rel_path.is_empty() {
                continue;
            }
            entries.insert(rel_path, size);
        }
    }

    Ok(entries)
}

fn git_repo_root(path: &Path) -> Result<PathBuf> {
    let cd_target = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or_else(|| Path::new("/"))
    };

    // Match resolve_path's canonical form, including verbatim Windows paths.
    crate::formatter::git::GitFormatter::repo_root(cd_target).ok_or_else(|| {
        LlaError::Other(format!(
            "'{}' is not inside a git repository",
            path.display()
        ))
    })
}

fn to_git_path(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn relativize_git_path(path: &str, prefix: &str) -> Option<String> {
    if prefix.is_empty() || prefix == "." {
        return Some(path.trim_start_matches("./").to_string());
    }

    if path == prefix {
        return None;
    }

    let normalized_prefix = prefix.trim_end_matches('/');
    let prefix_with_sep = format!("{}/", normalized_prefix);
    path.strip_prefix(&prefix_with_sep)
        .map(|stripped| stripped.to_string())
}

pub(super) fn print_comparison(left: &str, right: &str) {
    println!("{}", report::heading("Comparing"));
    println!("{}", report::path_field("Before", left));
    println!("{}", report::path_field("After", right));
}

fn render_diff(
    changed: &BTreeSet<String>,
    left_label: &str,
    right_label: &str,
    left: BTreeMap<String, u64>,
    right: BTreeMap<String, u64>,
    scope: &str,
) -> Result<()> {
    print_comparison(left_label, right_label);
    println!("{}", report::field("Checks", scope));

    let rows = build_rows_with_changes(left, right, changed);
    if rows.is_empty() {
        println!("  {}", report::success("No differences found."));
        return Ok(());
    }

    let stats = calculate_stats(&rows);
    print_summary(&stats);
    print_table(&rows);
    Ok(())
}

fn build_rows_with_changes(
    left: BTreeMap<String, u64>,
    right: BTreeMap<String, u64>,
    changed: &BTreeSet<String>,
) -> Vec<DiffRow> {
    let mut rows = Vec::new();
    let mut keys = BTreeSet::new();
    keys.extend(left.keys().cloned());
    keys.extend(right.keys().cloned());

    for key in keys {
        match (left.get(&key), right.get(&key)) {
            (Some(l_size), Some(r_size)) => {
                if l_size != r_size || changed.contains(&key) {
                    rows.push(DiffRow {
                        status: DiffStatus::Modified,
                        path: key,
                        left_size: Some(*l_size),
                        right_size: Some(*r_size),
                    });
                }
            }
            (Some(l_size), None) => rows.push(DiffRow {
                status: DiffStatus::Removed,
                path: key,
                left_size: Some(*l_size),
                right_size: None,
            }),
            (None, Some(r_size)) => rows.push(DiffRow {
                status: DiffStatus::Added,
                path: key,
                left_size: None,
                right_size: Some(*r_size),
            }),
            (None, None) => {}
        }
    }

    rows.sort_by(|a, b| {
        a.status
            .sort_key()
            .cmp(&b.status.sort_key())
            .then_with(|| a.path.cmp(&b.path))
    });
    rows
}

fn print_table(rows: &[DiffRow]) {
    let headers = ["Status", "Path", "Before", "After", "Change"];
    let mut widths = headers.map(str::len);
    let mut rendered = Vec::with_capacity(rows.len());
    for row in rows {
        let cells = [
            row.status.label(),
            report::path(report::plain(&row.path)),
            row.left_size
                .map(|n| report::highlight(human_size(n)))
                .unwrap_or_else(|| report::muted("–")),
            row.right_size
                .map(|n| report::highlight(human_size(n)))
                .unwrap_or_else(|| report::muted("–")),
            format_delta_with_percent(row.delta(), row.left_size, row.right_size),
        ];
        for (width, cell) in widths.iter_mut().zip(&cells) {
            *width = (*width).max(cell.width());
        }
        rendered.push(cells);
    }

    // A wide path or small terminal should never push the size columns off
    // screen. Keep the full name and put its sizes on a continuation line.
    if 2 + 2 * (widths.len() - 1) + widths.iter().sum::<usize>() > report::width() {
        for [status, path, left, right, delta] in rendered {
            println!("{}", report::row(2, &[status, path]));
            println!(
                "{}",
                report::row(4, &[left, report::muted("→"), right, delta])
            );
        }
        return;
    }

    let print_row = |cells: [ColoredString; 5]| {
        let mut line = String::new();
        for (i, cell) in cells.iter().enumerate() {
            let padding = " ".repeat(widths[i].saturating_sub(cell.width()));
            line.push_str("  ");
            if i > 1 {
                line.push_str(&padding);
            }
            line.push_str(&cell.to_string());
            if i <= 1 {
                line.push_str(&padding);
            }
        }
        println!("{line}");
    };
    print_row(headers.map(report::label));
    print_row(widths.map(|width| report::muted("─".repeat(width))));
    for cells in rendered {
        print_row(cells);
    }
}

fn format_delta_with_percent(
    delta: i64,
    left_size: Option<u64>,
    right_size: Option<u64>,
) -> ColoredString {
    if delta == 0 {
        return report::muted("0 B");
    }
    let magnitude = human_size(delta.unsigned_abs());
    let percent = match (left_size, right_size) {
        (Some(left), Some(right)) if left > 0 => {
            let pct = ((right as f64 - left as f64) / left as f64) * 100.0;
            Some(pct)
        }
        _ => None,
    };
    let percent_str = percent
        .map(|pct| format!(" ({:+.1}%)", pct))
        .unwrap_or_default();

    let text = if delta > 0 {
        format!("+{}{}", magnitude, percent_str)
    } else {
        format!("-{}{}", magnitude, percent_str)
    };

    if delta > 0 {
        report::success(text)
    } else {
        report::danger(text)
    }
}

fn format_delta(delta: i64) -> ColoredString {
    format_delta_with_percent(delta, None, None)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DiffStatus {
    Added,
    Removed,
    Modified,
}

impl DiffStatus {
    fn label(&self) -> ColoredString {
        match self {
            DiffStatus::Added => report::success("Added"),
            DiffStatus::Removed => report::danger("Removed"),
            DiffStatus::Modified => report::warning("Modified"),
        }
    }

    fn sort_key(&self) -> u8 {
        match self {
            DiffStatus::Added => 0,
            DiffStatus::Removed => 1,
            DiffStatus::Modified => 2,
        }
    }
}

struct DiffRow {
    status: DiffStatus,
    path: String,
    left_size: Option<u64>,
    right_size: Option<u64>,
}

impl DiffRow {
    fn delta(&self) -> i64 {
        let left = self.left_size.unwrap_or(0) as i64;
        let right = self.right_size.unwrap_or(0) as i64;
        right - left
    }
}

struct DiffStats {
    added_files: usize,
    removed_files: usize,
    modified_files: usize,
    added_bytes: u64,
    removed_bytes: u64,
    net_bytes: i64,
    largest_growth: Option<(String, i64)>,
    largest_shrink: Option<(String, i64)>,
}

fn calculate_stats(rows: &[DiffRow]) -> DiffStats {
    let mut stats = DiffStats {
        added_files: 0,
        removed_files: 0,
        modified_files: 0,
        added_bytes: 0,
        removed_bytes: 0,
        net_bytes: 0,
        largest_growth: None,
        largest_shrink: None,
    };

    for row in rows {
        let delta = row.delta();
        stats.net_bytes += delta;

        match row.status {
            DiffStatus::Added => {
                stats.added_files += 1;
                stats.added_bytes += row.right_size.unwrap_or(0);
                if stats
                    .largest_growth
                    .as_ref()
                    .is_none_or(|(_, d)| delta > *d)
                {
                    stats.largest_growth = Some((row.path.clone(), delta));
                }
            }
            DiffStatus::Removed => {
                stats.removed_files += 1;
                stats.removed_bytes += row.left_size.unwrap_or(0);
                if stats
                    .largest_shrink
                    .as_ref()
                    .is_none_or(|(_, d)| delta < *d)
                {
                    stats.largest_shrink = Some((row.path.clone(), delta));
                }
            }
            DiffStatus::Modified => {
                stats.modified_files += 1;
                if delta > 0
                    && stats
                        .largest_growth
                        .as_ref()
                        .is_none_or(|(_, d)| delta > *d)
                {
                    stats.largest_growth = Some((row.path.clone(), delta));
                }
                if delta < 0
                    && stats
                        .largest_shrink
                        .as_ref()
                        .is_none_or(|(_, d)| delta < *d)
                {
                    stats.largest_shrink = Some((row.path.clone(), delta));
                }
            }
        }
    }

    stats
}

fn print_summary(stats: &DiffStats) {
    println!("\n{}", report::heading("Summary"));
    println!(
        "{}",
        report::row(
            2,
            &[
                report::label("Files         "),
                report::success(format!("{} added", stats.added_files)),
                report::danger(format!("{} removed", stats.removed_files)),
                report::warning(format!("{} changed", stats.modified_files)),
            ]
        )
    );
    println!(
        "{}",
        report::row(
            2,
            &[
                report::label("Sizes         "),
                report::success(format!("{} added", human_size(stats.added_bytes))),
                report::danger(format!("{} removed", human_size(stats.removed_bytes))),
            ]
        )
    );
    println!(
        "{}",
        report::row(
            2,
            &[
                report::label("Net           "),
                format_delta(stats.net_bytes)
            ]
        )
    );

    for (label, item) in [
        ("Largest growth", &stats.largest_growth),
        ("Largest drop  ", &stats.largest_shrink),
    ] {
        if let Some((path, delta)) = item {
            println!(
                "{}",
                report::row(
                    2,
                    &[
                        report::label(label),
                        format_delta(*delta),
                        report::path(report::plain(path)),
                    ]
                )
            );
        }
    }
    println!("\n{}", report::heading("File changes"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_escapes_headers_and_distinguishes_crlf_without_losing_tabs() {
        let mut out = Vec::new();
        write_text_diff(
            &mut out,
            "before\n+forged",
            "after\tfile",
            "\tdata\r\n",
            "\tdata\n",
        )
        .unwrap();
        let output = String::from_utf8(out).unwrap();
        let plain = console::strip_ansi_codes(&output);
        assert_eq!(
            plain.lines().collect::<Vec<_>>(),
            [
                r"--- before\n+forged",
                r"+++ after\tfile",
                "@@ -1 +1 @@",
                "-\tdata\\r",
                "+\tdata",
            ]
        );
    }

    #[test]
    fn diff_exposes_embedded_escapes_and_bidi_controls() {
        assert_eq!(
            escape_patch_text("\tx\x1b[32m\t\u{202e}y\u{2069}", true),
            "\tx\\u{1b}[32m\t\\u{202e}y\\u{2069}"
        );
    }
}
