use super::{
    args::{Args, OutputMode},
    changes::RepositoryCache,
    file_utils,
    selection::Selection,
};
use crate::theme::report;
use crate::{
    config::Config,
    error::{LlaError, Result},
    plugin::PluginManager,
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{atomic::AtomicBool, Arc},
};
use unicode_width::UnicodeWidthChar;

struct Search {
    csv: csv::Writer<io::Stdout>,
    matched: BTreeSet<PathBuf>,
    batch: Vec<PathBuf>,
    bytes: usize,
    ran: bool,
}

impl Search {
    fn event(&mut self, line: &str, a: &Args) -> Result<()> {
        if matches!(a.output_mode, OutputMode::Json { .. } | OutputMode::Ndjson) {
            writeln!(io::stdout().lock(), "{line}")?;
            return Ok(());
        }
        let event: Value = serde_json::from_str(line)?;
        let d = &event["data"];
        let kind = event["type"].as_str().unwrap_or("");
        if !matches!(kind, "match" | "context" | "begin") {
            return Ok(());
        }
        let Some(file) = d["path"]["text"].as_str() else {
            return Err(LlaError::Other(
                "Unrepresentable path. Use --ndjson to retain encoded paths".into(),
            ));
        };
        if kind == "begin" {
            if a.output_mode == OutputMode::Human {
                println!(
                    "\n{} {}",
                    report::heading("File:"),
                    report::path(report::plain(file))
                )
            }
            return Ok(());
        }
        let n = d["line_number"].as_u64().unwrap_or(1);
        let raw = d["lines"]["text"]
            .as_str()
            .unwrap_or("[non-UTF8 line]")
            .trim_end_matches(['\r', '\n']);
        if kind == "match" && !a.search_pipelines.is_empty() {
            self.matched.insert(file.into());
        }
        if a.output_mode == OutputMode::Csv {
            if kind == "match" {
                self.csv.serialize((
                    file,
                    n,
                    d["submatches"][0]["start"].as_u64().unwrap_or(0) + 1,
                    kind,
                    raw,
                ))?
            }
            return Ok(());
        }
        let text = report::plain(&expand_tabs(raw, 4));
        let number = format!("{n:4}");
        let gutter = report::muted("│");
        if kind == "match" {
            println!(
                "{} {gutter} {}",
                report::highlight(&number),
                crate::lister::search_line(Path::new(file), &text)
            );
        } else {
            println!(
                "{} {gutter} {}",
                report::muted(&number),
                report::muted(text)
            );
        }
        if let Some(matches) = d["submatches"].as_array().filter(|s| !s.is_empty()) {
            let mut marks = vec![' '; display_col_at(raw, raw.len(), 4) + 1];
            for m in matches {
                let col = |k: &str| display_col_at(raw, m[k].as_u64().unwrap_or(0) as usize, 4);
                let start = col("start");
                let end = col("end").max(start + 1);
                marks[start..end].fill('^');
            }
            println!(
                "{} {gutter} {}",
                " ".repeat(number.len()),
                report::warning(marks.into_iter().collect::<String>().trim_end())
            );
        }
        Ok(())
    }
    fn flush(&mut self, a: &Args) -> Result<()> {
        if self.batch.is_empty() && self.ran {
            return Ok(());
        }
        let mut cmd = Command::new("rg");
        cmd.args([
            "--threads",
            if matches!(a.sort_by.as_str(), "name" | "date" | "size") {
                "0"
            } else {
                "1"
            },
            "--no-config",
            "--json",
            "--color",
            "never",
            "--context",
        ])
        .arg(a.search_context.to_string());
        let pattern = a.search.as_deref().unwrap_or_default();
        if !a.case_sensitive {
            cmd.arg("-i");
        }
        if !pattern.starts_with("regex:") {
            cmd.arg("--fixed-strings");
        }
        cmd.arg("-e")
            .arg(pattern.strip_prefix("regex:").unwrap_or(pattern))
            .arg("--");
        // An empty stdin validates the regex and emits a zero-match summary without rescanning the root.
        if self.batch.is_empty() {
            cmd.arg("-");
        } else {
            cmd.args(&self.batch);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stderr(Stdio::inherit())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| {
                LlaError::Other(format!(
                    "Cannot start ripgrep (rg). Check PATH with lla doctor. {e}"
                ))
            })?;
        let result = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .try_for_each(|line| self.event(&line?, a));
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        result?;
        if !matches!(status.code(), Some(0 | 1)) {
            return Err(LlaError::Other(format!(
                "ripgrep failed ({status}). Search results may be incomplete."
            )));
        }
        self.ran = true;
        self.batch.clear();
        self.bytes = 0;
        Ok(())
    }
    fn add(&mut self, p: PathBuf, a: &Args) -> Result<()> {
        let size = p.as_os_str().as_encoded_bytes().len() + 3;
        // Leave room for the environment and pattern, and for quoting on Windows.
        let budget = if cfg!(windows) { 24_000 } else { 48_000 };
        if !self.batch.is_empty() && (self.batch.len() >= 1024 || self.bytes + size > budget) {
            self.flush(a)?
        }
        self.bytes += size;
        self.batch.push(p);
        Ok(())
    }
}
pub fn run_search(a: &mut Args, config: &Config, plugins: &mut PluginManager) -> Result<bool> {
    let mut search = Search {
        csv: csv::Writer::from_writer(io::stdout()),
        matched: Default::default(),
        batch: vec![],
        bytes: 0,
        ran: false,
    };
    if a.output_mode == OutputMode::Csv {
        search
            .csv
            .write_record(["file", "line", "column", "kind", "text"])?
    }
    let incomplete = AtomicBool::new(false);
    let by_field = !matches!(a.sort_by.as_str(), "name" | "date" | "size");
    let querying = by_field || !a.where_filters.is_empty();
    let mut pending = Vec::new();
    let mut repos = RepositoryCache::default();
    if querying {
        plugins.query(&mut pending, a)?;
    }
    for root in std::mem::take(&mut a.directories) {
        a.directory = root;
        if !Path::new(&a.directory).exists() {
            return Err(LlaError::Other(format!("Path not found: {}", a.directory)));
        }
        if a.output_mode == OutputMode::Human {
            super::jump::record_visit(&a.directory, config)
        }
        let select = Arc::new(Selection::new(a, config)?);
        let mut add = |p: PathBuf| -> Result<()> {
            if !select.named(&p) {
                return Ok(());
            }
            let link = match p.symlink_metadata() {
                Ok(m) => m,
                Err(e) if a.changed && e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => {
                    incomplete.store(true, std::sync::atomic::Ordering::Relaxed);
                    eprintln!(
                        "{} cannot inspect {}: {e}",
                        report::warning("Warning:"),
                        report::path(p.display())
                    );
                    return Ok(());
                }
            };
            if (!link.is_file() && !link.is_symlink())
                || (link.is_symlink()
                    && !a.show_symlinks
                    && !a.symlinks_only
                    && !a.dereference_symlinks)
                || (link.is_symlink() && !p.is_file())
                || !select.matches_metadata(&p, &link, false)
            {
                return Ok(());
            }
            if !querying {
                return search.add(p, a);
            }
            pending.push(file_utils::query_entry(&p)?);
            if !by_field && pending.len() >= 256 {
                plugins.query(&mut pending, a)?;
                for e in pending.drain(..) {
                    search.add(e.path.into(), a)?
                }
            }
            Ok(())
        };
        if a.changed {
            for path in repos
                .load(Path::new(&a.directory), a.since.as_deref())?
                .files
                .into_keys()
            {
                add(path)?
            }
        } else {
            file_utils::walk(a, config, &select, a.explicit_depth, &incomplete, &mut add)?
        }
    }
    if !pending.is_empty() {
        plugins.query(&mut pending, a)?;
        for e in pending {
            search.add(e.path.into(), a)?
        }
    }
    search.flush(a)?;
    search.csv.flush()?;
    if incomplete.into_inner() {
        return Ok(!a.strict && a.search_pipelines.is_empty());
    }
    if !search.matched.is_empty() {
        let files: BTreeSet<_> = search
            .matched
            .iter()
            .map(std::path::absolute)
            .collect::<io::Result<_>>()?;
        for pipeline in &a.search_pipelines {
            let mut vals = pipeline.args.clone();
            vals.extend(files.iter().map(|p| p.to_string_lossy().into_owned()));
            plugins.perform_plugin_action(&pipeline.plugin, &pipeline.action, &vals)?;
        }
    }
    Ok(true)
}
fn expand_tabs(s: &str, tabstop: usize) -> String {
    let mut out = String::with_capacity(s.len());
    let mut col = 0usize;
    for ch in s.chars() {
        if ch == '\t' {
            let spaces = tabstop - (col % tabstop);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(ch);
            col += UnicodeWidthChar::width(ch).unwrap_or(1);
        }
    }
    out
}

fn display_col_at(s: &str, byte_offset: usize, tabstop: usize) -> usize {
    let mut col = 0usize;
    for (i, ch) in s.char_indices() {
        if i >= byte_offset {
            break;
        }
        if ch == '\t' {
            let spaces = tabstop - (col % tabstop);
            col += spaces;
        } else {
            col += UnicodeWidthChar::width(ch).unwrap_or(1);
        }
    }
    col
}
