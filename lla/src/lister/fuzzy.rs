#![cfg_attr(test, allow(dead_code))]

use super::graphics::{self, Protocol};
use super::grep;
use super::index_cache;
use super::preview;
use super::FileLister;
use crate::error::Result;
use crate::theme::palette::{self, Tone};
use crate::utils::color::*;
use crate::utils::fs_metadata;
use crate::utils::icons::format_with_icon_as;
use colored::*;
use crossbeam_channel::{bounded, never, select, unbounded, Receiver, Sender, TryRecvError};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    execute, queue,
    style::Print,
    terminal::{self, ClearType},
};
use ignore::{ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState};
use nucleo_matcher::{Config as MatchConfig, Matcher, Utf32Str};
use rayon::prelude::*;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering as AtomicOrdering},
    Arc,
};
use std::thread;
use std::time::{Duration, Instant};

#[path = "explorer.rs"]
mod explorer;

pub(super) type Selection = Arc<dyn Fn(&Path, bool) -> bool + Send + Sync>;
type Navigation = Arc<dyn Fn(&Path) -> bool + Send + Sync>;
pub(super) type Patch = Arc<dyn Fn(&Path) -> (String, Option<u32>) + Send + Sync>;

const CHUNK_SIZE: usize = 512;
const SEARCH_CHUNK: usize = 8192;
/// Rank a small page while a walk or a long query is still running.
const LIVE_RESULTS: usize = 128;
const MAX_RESULTS: usize = 2000;
/// How many greedy matches per result get rescored with the optimal matcher.
const RESCORE_FACTOR: usize = 4;
/// Files searched between checks for a newer query in text mode.
const TEXT_CHUNK: usize = 256;
/// How often text search shows what it has found so far.
const TEXT_PARTIAL_MS: u64 = 32;
const TEXT_MIN_CHARS: usize = 2;
const POLL_INTERVAL_MS: u64 = 16;
const BATCH_CHECK_MS: u64 = 16;
const SPINNER_INTERVAL_MS: u64 = 80;
const STATUS_MESSAGE_TIMEOUT_MS: u64 = 2000;
const PREVIEW_MIN_WIDTH: usize = 120;
const SPINNER_FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

// Per-character weights for the non-fuzzy term kinds, roughly on the same scale
// as the skim matcher so mixed queries rank sensibly.
const EXACT_CHAR_SCORE: i64 = 16;
const ANCHOR_CHAR_SCORE: i64 = 24;
const NAME_CHAR_BONUS: i64 = 16;

fn copy_to_clipboard(text: &str) -> std::io::Result<()> {
    // Best-effort cross-platform clipboard support
    // macOS: pbcopy, Linux (common): xclip or xsel, Windows: clip
    #[cfg(target_os = "macos")]
    {
        let mut child = ProcessCommand::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(text.as_bytes())?;
        }
        let _ = child.wait();
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        // Try xclip
        if let Ok(mut child) = ProcessCommand::new("xclip")
            .args(["-selection", "clipboard"])
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return Ok(());
        }
        // Try xsel
        if let Ok(mut child) = ProcessCommand::new("xsel")
            .args(["--clipboard", "--input"])
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(stdin) = child.stdin.as_mut() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return Ok(());
        }
        return Ok(());
    }

    #[cfg(target_os = "windows")]
    {
        let mut child = ProcessCommand::new("cmd")
            .args(["/C", "clip"])
            .stdin(std::process::Stdio::piped())
            .spawn()?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin.write_all(text.as_bytes())?;
        }
        let _ = child.wait();
        return Ok(());
    }

    #[allow(unreachable_code)]
    {
        let _ = text;
        Ok(())
    }
}

fn open_path(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = ProcessCommand::new("open").arg(path).spawn()?.wait();
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    {
        let _ = ProcessCommand::new("xdg-open").arg(path).spawn()?.wait();
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        let _ = ProcessCommand::new("cmd")
            .args(["/C", "start", path.to_string_lossy().as_ref()])
            .spawn()?
            .wait();
        return Ok(());
    }
    #[allow(unreachable_code)]
    {
        let _ = path;
        Ok(())
    }
}

fn open_in_editor(
    paths: &[PathBuf],
    line: Option<u32>,
    config_editor: Option<&str>,
) -> std::io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }

    // Priority: config editor > $EDITOR > $VISUAL > fallback
    // Treat empty string as None to allow fallback chain
    let editor = config_editor
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .or_else(|| std::env::var("EDITOR").ok())
        .or_else(|| std::env::var("VISUAL").ok())
        .unwrap_or_else(|| {
            // Try to find a common editor
            #[cfg(target_os = "macos")]
            {
                "nano".to_string()
            }
            #[cfg(target_os = "linux")]
            {
                "nano".to_string()
            }
            #[cfg(target_os = "windows")]
            {
                "notepad".to_string()
            }
            #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
            {
                "vi".to_string()
            }
        });

    let editor = editor.trim();
    if editor.is_empty() {
        return Ok(());
    }

    // Support simple "editor + args" strings like `code --wait`
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or(editor);
    let mut cmd = ProcessCommand::new(program);
    cmd.args(parts);
    match (line, paths) {
        (Some(line), [path]) => {
            cmd.args(editor_line_args(program, path, line));
        }
        _ => {
            cmd.args(paths);
        }
    }
    // When lla's stdout is captured (e.g. `vim $(lla -F)`), give the editor the
    // terminal instead of the pipe.
    #[cfg(unix)]
    if !std::io::IsTerminal::is_terminal(&io::stdout()) {
        if let Ok(tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
            cmd.stdout(tty);
        }
    }
    let _ = cmd.spawn()?.wait();
    Ok(())
}

/// Arguments that open `path` at `line`, in the form the editor understands.
fn editor_line_args(program: &str, path: &Path, line: u32) -> Vec<std::ffi::OsString> {
    let name = Path::new(program)
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let with_line = || {
        let mut arg = path.as_os_str().to_os_string();
        arg.push(format!(":{line}"));
        arg
    };
    match name.as_str() {
        "vi" | "vim" | "nvim" | "gvim" | "mvim" | "nano" | "pico" | "emacs" | "emacsclient"
        | "micro" | "kak" | "joe" | "ne" | "mg" => {
            vec![format!("+{line}").into(), path.as_os_str().to_os_string()]
        }
        "code" | "code-insiders" | "codium" | "cursor" | "windsurf" => {
            vec!["-g".into(), with_line()]
        }
        "hx" | "helix" | "zed" | "subl" | "sublime_text" | "mate" => vec![with_line()],
        _ => vec![path.as_os_str().to_os_string()],
    }
}

fn rename_file(old_path: &Path, new_name: &str) -> std::io::Result<PathBuf> {
    lla_plugin_utils::transfer::rename_entry(old_path, new_name)
}

/// Where the interactive UI is drawn. Using the controlling terminal rather
/// than stdout keeps `$(lla -F)` and `lla -F | xargs ...` working.
fn tty_writer() -> Box<dyn Write> {
    #[cfg(unix)]
    {
        if let Ok(tty) = std::fs::OpenOptions::new().write(true).open("/dev/tty") {
            return Box::new(tty);
        }
    }
    Box::new(io::stderr())
}

/// Patterns from `listers.fuzzy.ignore_patterns`, compiled once. Patterns are
/// matched against the path relative to the search root. A plain pattern
/// without a separator names a whole path component, so `.git` does not hide
/// `.github` and `target` does not hide `targets.rs`.
enum IgnoreRule {
    Component(String),
    Substring(String),
    Glob(glob::Pattern),
    Regex(regex::Regex),
}

struct IgnoreRules(Vec<IgnoreRule>, Option<Selection>);

impl IgnoreRules {
    fn new(patterns: &[String]) -> Self {
        let rules = patterns
            .iter()
            .filter_map(|pattern| {
                if let Some(pattern) = pattern.strip_prefix("regex:") {
                    regex::Regex::new(pattern).ok().map(IgnoreRule::Regex)
                } else if let Some(pattern) = pattern.strip_prefix("glob:") {
                    glob::Pattern::new(pattern).ok().map(IgnoreRule::Glob)
                } else if pattern.is_empty() {
                    None
                } else if !pattern.contains('/') && !pattern.contains(std::path::MAIN_SEPARATOR) {
                    Some(IgnoreRule::Component(pattern.clone()))
                } else {
                    Some(IgnoreRule::Substring(pattern.clone()))
                }
            })
            .collect();
        Self(rules, None)
    }

    fn matches(&self, rel: &str) -> bool {
        self.0.iter().any(|rule| match rule {
            IgnoreRule::Component(name) => has_component(rel, name),
            IgnoreRule::Substring(pattern) => rel.contains(pattern.as_str()),
            IgnoreRule::Glob(glob) => glob.matches(rel),
            IgnoreRule::Regex(re) => re.is_match(rel),
        })
    }

    /// Whether a whole directory can be skipped. Only component and substring
    /// rules are safe here: every path below a matching directory matches too.
    fn prunes_dir(&self, rel: &str) -> bool {
        self.0.iter().any(|rule| match rule {
            IgnoreRule::Component(name) => has_component(rel, name),
            IgnoreRule::Substring(pattern) => rel.contains(pattern.as_str()),
            _ => false,
        })
    }
}

fn has_component(rel: &str, name: &str) -> bool {
    rel.split(['/', std::path::MAIN_SEPARATOR])
        .any(|component| component == name)
}

#[derive(Clone, Debug)]
struct FileEntry {
    path: PathBuf,
    /// Path relative to the search root; this is what queries match against.
    rel: String,
    rel_lower: String,
    name_lower: String,
    /// Byte and char offsets of the file name within `rel`.
    name_byte: usize,
    name_char: usize,
    depth: u16,
    folder: bool,
}

fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !text.chars().any(char::is_control) {
        return text.into_owned();
    }
    let mut escaped = String::new();
    for c in text.chars() {
        if c.is_control() {
            escaped.extend(c.escape_default());
        } else {
            escaped.push(c);
        }
    }
    escaped
}

impl FileEntry {
    fn folder(path: PathBuf, root: &Path) -> Self {
        Self {
            folder: true,
            ..Self::new(path, root)
        }
    }

    fn new(path: PathBuf, root: &Path) -> Self {
        let rel_path = path.strip_prefix(root).unwrap_or(&path);
        let rel = display_path(rel_path);
        let name_len = rel_path
            .file_name()
            .map(|name| display_path(Path::new(name)).len())
            .unwrap_or(rel.len())
            .min(rel.len());
        let mut name_byte = rel.len() - name_len;
        if !rel.is_char_boundary(name_byte) {
            name_byte = 0;
        }
        let name_char = rel[..name_byte].chars().count();
        let depth = rel_path.components().count().min(u16::MAX as usize) as u16;

        Self {
            rel_lower: rel.to_lowercase(),
            name_lower: rel[name_byte..].to_lowercase(),
            rel,
            name_byte,
            name_char,
            depth,
            path,
            folder: false,
        }
    }

    fn name(&self) -> &str {
        &self.rel[self.name_byte..]
    }

    /// The parent part of `rel` without the trailing separator.
    fn dir(&self) -> &str {
        let dir = &self.rel[..self.name_byte];
        dir.strip_suffix(['/', std::path::MAIN_SEPARATOR])
            .unwrap_or(dir)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TermKind {
    /// `foo`: skim-style fuzzy match.
    Fuzzy,
    /// `'foo`: substring match.
    Exact,
    /// `^foo`: path or file name starts with.
    Prefix,
    /// `foo$`: path ends with.
    Suffix,
    /// `^foo$`: path or file name is exactly.
    Equal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Term {
    text: String,
    kind: TermKind,
    negate: bool,
    /// Smart case: a term is case-sensitive only when it contains uppercase.
    case_sensitive: bool,
    /// `text` as the matcher wants it: lowercased unless case-sensitive.
    needle: String,
    needle_chars: Vec<char>,
}

impl Term {
    fn parse(word: &str) -> Option<Self> {
        let mut text = word;
        let mut negate = false;
        let mut kind = TermKind::Fuzzy;

        // Like fzf, `!term` is an inverse *exact* match.
        if let Some(rest) = text.strip_prefix('!') {
            negate = true;
            kind = TermKind::Exact;
            text = rest;
        }
        if let Some(rest) = text.strip_prefix('\'') {
            kind = TermKind::Exact;
            text = rest;
        } else if let Some(rest) = text.strip_prefix('^') {
            kind = TermKind::Prefix;
            text = rest;
        }
        if let Some(rest) = text.strip_suffix('$') {
            kind = if kind == TermKind::Prefix {
                TermKind::Equal
            } else {
                TermKind::Suffix
            };
            text = rest;
        }

        if text.is_empty() {
            return None;
        }

        let case_sensitive = text.chars().any(char::is_uppercase);
        let needle = if case_sensitive {
            text.to_string()
        } else {
            text.to_lowercase()
        };
        Some(Self {
            case_sensitive,
            text: text.to_string(),
            kind,
            negate,
            needle_chars: needle.chars().collect(),
            needle,
        })
    }

    /// nucleo treats a Unicode needle as non-ASCII, so ASCII must stay ASCII.
    fn needle(&self) -> Utf32Str<'_> {
        if self.needle.is_ascii() {
            Utf32Str::Ascii(self.needle.as_bytes())
        } else {
            Utf32Str::Unicode(&self.needle_chars)
        }
    }

    fn haystacks<'a>(&self, entry: &'a FileEntry) -> (&'a str, &'a str) {
        if self.case_sensitive {
            (&entry.rel, entry.name())
        } else {
            (&entry.rel_lower, &entry.name_lower)
        }
    }

    /// `precise` picks the optimal alignment. The greedy one matches exactly
    /// the same entries several times faster, so it is used to filter.
    fn score(
        &self,
        entry: &FileEntry,
        matcher: &mut Matcher,
        buf: &mut Vec<char>,
        precise: bool,
    ) -> Option<i64> {
        let len = self.text.chars().count() as i64;
        let (path, name) = self.haystacks(entry);
        match self.kind {
            TermKind::Fuzzy => {
                matcher.config.ignore_case = !self.case_sensitive;
                let mut fuzzy = |haystack: &str, buf: &mut Vec<char>| {
                    let haystack = Utf32Str::new(haystack, buf);
                    if precise {
                        matcher.fuzzy_match(haystack, self.needle())
                    } else {
                        matcher.fuzzy_match_greedy(haystack, self.needle())
                    }
                };
                let score = fuzzy(&entry.rel, buf)?;
                // Matches inside the file name count twice.
                let in_name = fuzzy(entry.name(), buf).unwrap_or(0);
                Some(i64::from(score) + i64::from(in_name))
            }
            TermKind::Exact => {
                if !path.contains(self.text.as_str()) {
                    return None;
                }
                let mut score = EXACT_CHAR_SCORE * len;
                if name.starts_with(self.text.as_str()) {
                    score += NAME_CHAR_BONUS * len * 3 / 2;
                } else if name.contains(self.text.as_str()) {
                    score += NAME_CHAR_BONUS * len;
                }
                Some(score)
            }
            TermKind::Prefix => {
                if name.starts_with(self.text.as_str()) {
                    Some((ANCHOR_CHAR_SCORE + NAME_CHAR_BONUS) * len)
                } else if path.starts_with(self.text.as_str()) {
                    Some(ANCHOR_CHAR_SCORE * len)
                } else {
                    None
                }
            }
            TermKind::Suffix => path
                .ends_with(self.text.as_str())
                .then_some(ANCHOR_CHAR_SCORE * len),
            TermKind::Equal => (name == self.text || path == self.text)
                .then_some((ANCHOR_CHAR_SCORE + NAME_CHAR_BONUS) * len * 2),
        }
    }

    /// Char positions in `entry.rel` to highlight for this term.
    fn positions(&self, entry: &FileEntry, matcher: &mut Matcher, out: &mut Vec<usize>) {
        if self.negate {
            return;
        }
        let len = self.text.chars().count();
        let (path, name) = self.haystacks(entry);
        let start = match self.kind {
            TermKind::Fuzzy => {
                // Prefer highlighting inside the file name, matching how the
                // name bonus is scored.
                matcher.config.ignore_case = !self.case_sensitive;
                let mut buf = Vec::new();
                let mut indices = Vec::new();
                if matcher
                    .fuzzy_indices(
                        Utf32Str::new(entry.name(), &mut buf),
                        self.needle(),
                        &mut indices,
                    )
                    .is_some()
                {
                    out.extend(indices.iter().map(|&i| i as usize + entry.name_char));
                } else if matcher
                    .fuzzy_indices(
                        Utf32Str::new(&entry.rel, &mut buf),
                        self.needle(),
                        &mut indices,
                    )
                    .is_some()
                {
                    out.extend(indices.iter().map(|&i| i as usize));
                }
                return;
            }
            TermKind::Exact => {
                if let Some(pos) = name.find(self.text.as_str()) {
                    entry.name_char + name[..pos].chars().count()
                } else if let Some(pos) = path.find(self.text.as_str()) {
                    path[..pos].chars().count()
                } else {
                    return;
                }
            }
            TermKind::Prefix | TermKind::Equal => {
                if name.starts_with(self.text.as_str()) {
                    entry.name_char
                } else {
                    0
                }
            }
            TermKind::Suffix => path.chars().count().saturating_sub(len),
        };
        out.extend(start..start + len);
    }
}

/// A parsed search query: whitespace-separated terms that must all match.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Query {
    terms: Vec<Term>,
}

impl Query {
    fn parse(input: &str) -> Self {
        Self {
            terms: input.split_whitespace().filter_map(Term::parse).collect(),
        }
    }

    fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    fn score(
        &self,
        entry: &FileEntry,
        matcher: &mut Matcher,
        buf: &mut Vec<char>,
        precise: bool,
    ) -> Option<i64> {
        let mut total = 0;
        for term in &self.terms {
            match (term.score(entry, matcher, buf, precise), term.negate) {
                (Some(score), false) => total += score,
                (None, true) => {}
                _ => return None,
            }
        }
        Some(total)
    }

    fn positions(&self, entry: &FileEntry, matcher: &mut Matcher) -> Vec<usize> {
        let mut positions = Vec::new();
        for term in &self.terms {
            term.positions(entry, matcher, &mut positions);
        }
        positions.sort_unstable();
        positions.dedup();
        positions
    }
}

/// Whether every match of `next` is guaranteed to be a match of `previous`, so
/// the previous match set can be searched instead of the whole index. Appending
/// to a query only narrows it unless a negation or `$` anchor is involved.
fn can_narrow(previous: &str, next: &str) -> bool {
    previous == next
        || (!previous.trim().is_empty()
            && next.starts_with(previous)
            && !next.contains('!')
            && !next.contains('$'))
}

struct MatchCache {
    query: String,
    folders: bool,
    /// Number of index entries the cached matches were computed over.
    scanned: usize,
    /// All matching IDs for narrowing, including those below the display cap.
    matches: Vec<u32>,
    matched: usize,
    /// Best greedy scores (or shallowest paths for an empty query).
    best: Vec<(u32, i64)>,
    browsing: bool,
}

#[derive(Debug, Default)]
struct SearchResults {
    /// Best matches first, as indices into the index.
    items: Vec<u32>,
    /// Total number of matches (may exceed `items.len()`).
    matched: usize,
}

struct SearchIndex {
    entries: Vec<FileEntry>,
    cache: Option<MatchCache>,
}

fn match_config() -> MatchConfig {
    MatchConfig::DEFAULT.match_paths()
}

impl SearchIndex {
    fn new() -> Self {
        Self {
            entries: Vec::with_capacity(10_000),
            cache: None,
        }
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    fn entry(&self, idx: u32) -> &FileEntry {
        &self.entries[idx as usize]
    }

    fn extend(&mut self, batch: Vec<FileEntry>) {
        self.entries.extend(batch);
    }

    fn replace_path(&mut self, old_path: &Path, new_path: &Path, root: &Path) {
        for entry in &mut self.entries {
            if let Ok(rest) = entry.path.strip_prefix(old_path) {
                let path = if rest.as_os_str().is_empty() {
                    new_path.to_owned()
                } else {
                    new_path.join(rest)
                };
                *entry = if entry.folder {
                    FileEntry::folder(path, root)
                } else {
                    FileEntry::new(path, root)
                };
            }
        }
        self.cache = None;
    }

    #[cfg(test)]
    fn search(&mut self, raw: &str, query: &Query, limit: usize, folders: bool) -> SearchResults {
        self.search_progressive(raw, query, limit, folders, || false, |_, _| true)
            .unwrap()
    }

    /// Score only the new suffix on append. A narrower query revisits every
    /// previous match, even ones that didn't make the visible shortlist.
    fn search_progressive(
        &mut self,
        raw: &str,
        query: &Query,
        limit: usize,
        folders: bool,
        cancelled: impl Fn() -> bool,
        mut publish: impl FnMut(&[FileEntry], SearchResults) -> bool,
    ) -> Option<SearchResults> {
        let entries = &self.entries;
        let mut previous = self.cache.take().filter(|c| c.folders == folders);
        let mut cache = if previous.as_ref().is_some_and(|c| c.query == raw) {
            previous.take().unwrap()
        } else {
            MatchCache {
                query: raw.to_owned(),
                folders,
                scanned: 0,
                matches: Vec::new(),
                matched: 0,
                best: Vec::new(),
                browsing: query.is_empty(),
            }
        };
        let mut prior_ids = Vec::new();
        let mut start = cache.scanned;
        if let Some(old) = previous {
            if !old.browsing && can_narrow(&old.query, raw) {
                prior_ids = old.matches;
                start = old.scanned;
            }
        }
        let count = prior_ids.len() + (entries.len() - start);
        let id_at = |i: usize| {
            if i < prior_ids.len() {
                prior_ids[i]
            } else {
                (start + (i - prior_ids.len())) as u32
            }
        };
        let init = || (Matcher::new(match_config()), Vec::new());
        let score = |(matcher, buf): &mut (Matcher, Vec<char>), i| {
            let id = id_at(i);
            let entry = &entries[id as usize];
            if entry.folder != folders {
                return None;
            }
            query
                .score(entry, matcher, buf, false)
                .map(|s| (id, rank_key(s, entry)))
        };
        let mut last_sent = None::<Instant>;
        for offset in (0..count).step_by(SEARCH_CHUNK) {
            if cancelled() {
                return None;
            }
            let end = (offset + SEARCH_CHUNK).min(count);
            let before = cache.best.len();
            if cache.browsing {
                cache.best.extend(
                    (offset..end)
                        .map(id_at)
                        .filter(|&id| entries[id as usize].folder == folders)
                        .map(|id| (id, 0)),
                );
            } else {
                if end - offset < 1024 {
                    let mut state = init();
                    cache
                        .best
                        .extend((offset..end).filter_map(|i| score(&mut state, i)));
                } else {
                    cache.best.par_extend(
                        (offset..end)
                            .into_par_iter()
                            .with_min_len(512)
                            .map_init(init, score)
                            .flatten(),
                    );
                }
                cache
                    .matches
                    .extend(cache.best[before..].iter().map(|item| item.0));
            }
            cache.matched += cache.best.len() - before;
            // Retain a full shortlist even when publishing only one screen.
            let keep = if cache.browsing {
                MAX_RESULTS
            } else {
                MAX_RESULTS * RESCORE_FACTOR
            };
            if cache.best.len() > keep {
                cache
                    .best
                    .select_nth_unstable_by(keep, rank_order(entries, cache.browsing));
                cache.best.truncate(keep);
            }
            if end < count
                && cache.matched > 0
                && last_sent
                    .is_none_or(|sent| sent.elapsed() >= Duration::from_millis(BATCH_CHECK_MS))
            {
                if cancelled() || !publish(entries, cache.page(entries, query, LIVE_RESULTS)) {
                    return None;
                }
                last_sent = Some(Instant::now());
            }
        }
        cache.scanned = entries.len();
        self.cache = Some(cache);
        if cancelled() {
            return None;
        }
        Some(self.cache.as_ref().unwrap().page(entries, query, limit))
    }
}

fn rank_order(
    entries: &[FileEntry],
    browsing: bool,
) -> impl Fn(&(u32, i64), &(u32, i64)) -> Ordering + '_ {
    move |a, b| {
        let (left, right) = (&entries[a.0 as usize], &entries[b.0 as usize]);
        if browsing {
            left.depth
                .cmp(&right.depth)
                .then_with(|| left.rel_lower.cmp(&right.rel_lower))
                .then_with(|| left.rel.cmp(&right.rel))
        } else {
            b.1.cmp(&a.1).then_with(|| compare_paths(left, right))
        }
    }
}

impl MatchCache {
    fn page(&self, entries: &[FileEntry], query: &Query, limit: usize) -> SearchResults {
        let mut ranked = self.best.clone();
        let order = rank_order(entries, self.browsing);
        if !self.browsing && !ranked.is_empty() {
            let shortlist = limit * RESCORE_FACTOR;
            if ranked.len() > shortlist {
                ranked.select_nth_unstable_by(shortlist, &order);
                ranked.truncate(shortlist);
            }
            ranked.par_iter_mut().with_min_len(256).for_each_init(
                || (Matcher::new(match_config()), Vec::new()),
                |(matcher, buf), item| {
                    let entry = &entries[item.0 as usize];
                    if let Some(score) = query.score(entry, matcher, buf, true) {
                        item.1 = rank_key(score, entry);
                    }
                },
            );
        }
        if ranked.len() > limit {
            ranked.select_nth_unstable_by(limit, &order);
            ranked.truncate(limit);
        }
        ranked.sort_unstable_by(order);
        SearchResults {
            items: ranked.into_iter().map(|(id, _)| id).collect(),
            matched: self.matched,
        }
    }
}

/// Packs a match score and the path length into one sortable number: higher
/// scores first, and shorter paths first among equal scores.
fn rank_key(score: i64, entry: &FileEntry) -> i64 {
    let len = entry.rel.len().min(0xFFFF) as i64;
    (score << 16) | (0xFFFF - len)
}

/// Shorter paths win ties, then plain alphabetical order.
fn compare_paths(a: &FileEntry, b: &FileEntry) -> Ordering {
    a.rel
        .len()
        .cmp(&b.rel.len())
        .then_with(|| a.rel.cmp(&b.rel))
}

/// What the finder lists: file names, folder names, or lines inside files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchMode {
    #[default]
    Files,
    Folders,
    Text,
}

impl SearchMode {
    fn next(self) -> Self {
        match self {
            Self::Files => Self::Folders,
            Self::Folders => Self::Text,
            Self::Text => Self::Files,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Files => "files",
            Self::Folders => "folders",
            Self::Text => "text",
        }
    }
}

enum SearchRequest {
    Query {
        text: String,
        mode: SearchMode,
    },
    Rename {
        old: PathBuf,
        new: PathBuf,
        selection: Option<Selection>,
    },
    Expand,
}

/// One result: a file or folder, and in text mode the matching line.
#[derive(Clone, Debug)]
struct Row {
    entry: FileEntry,
    hit: Option<grep::Hit>,
}

impl Row {
    fn same(&self, other: &Row) -> bool {
        self.entry.path == other.entry.path
            && self.hit.as_ref().map(|hit| hit.line) == other.hit.as_ref().map(|hit| hit.line)
    }
}

/// What the search thread sends back. The rows are copied out so the UI never
/// has to touch the index.
struct SearchUpdate {
    generation: u64,
    query: String,
    mode: SearchMode,
    rows: Vec<Row>,
    matched: usize,
    total: usize,
    /// The query changed, so the selection goes back to the top.
    reset: bool,
    indexing_done: bool,
    /// A search is still running; more rows will follow.
    busy: bool,
    text_stats: TextStats,
}

#[derive(Clone, Copy, Default)]
struct TextStats {
    skipped: usize,
    capped: usize,
    per_file: usize,
    limit: usize,
    full: bool,
}

/// Text search results kept so newly indexed files can be searched without
/// starting over.
struct TextCache {
    query: String,
    scanned: usize,
    rows: Vec<Row>,
    stats: TextStats,
}

struct Searcher {
    root: PathBuf,
    index: SearchIndex,
    /// The fresh walk, built up while a remembered index answers searches.
    pending: Option<SearchIndex>,
    started: Instant,
    /// Where to remember the index once the walk is done.
    save_to: Option<PathBuf>,
    query: String,
    mode: SearchMode,
    /// The query and mode of the last update sent.
    shown: Option<(String, SearchMode)>,
    /// Files arrived since the last update.
    grown: bool,
    /// Something other than new files changed the results.
    stale: bool,
    indexing_done: bool,
    text: Option<TextCache>,
    expansion: usize,
    /// Bumped by the UI for every query, so a text search can tell that it
    /// has been overtaken.
    generation: Arc<AtomicU64>,
    /// Generation of the last request consumed.
    seen: u64,
}

impl Searcher {
    fn new(root: PathBuf, generation: Arc<AtomicU64>) -> Self {
        Self {
            root,
            index: SearchIndex::new(),
            pending: None,
            started: Instant::now(),
            save_to: None,
            query: String::new(),
            mode: SearchMode::Files,
            shown: None,
            grown: false,
            stale: true,
            indexing_done: false,
            text: None,
            expansion: 1,
            generation,
            seen: 0,
        }
    }

    fn apply(&mut self, request: SearchRequest) {
        match request {
            SearchRequest::Query { text, mode } => {
                if self.query != text || self.mode != mode {
                    self.expansion = 1;
                }
                self.query = text;
                self.mode = mode;
                self.stale = true;
            }
            SearchRequest::Expand => {
                self.expansion = (self.expansion * 2).min(16);
                self.text = None;
                self.stale = true;
            }
            SearchRequest::Rename {
                old,
                new,
                selection,
            } => {
                self.index.replace_path(&old, &new, &self.root);
                if let Some(accept) = selection {
                    self.index.entries.retain(|entry| {
                        !entry.path.starts_with(&new) || accept(&entry.path, entry.folder)
                    });
                }
                if let Some(pending) = &mut self.pending {
                    pending.replace_path(&old, &new, &self.root);
                }
                self.text = None;
                self.stale = true;
            }
        }
    }

    /// Files from the walk.
    fn add(&mut self, batch: Vec<FileEntry>) {
        match &mut self.pending {
            Some(pending) => pending.extend(batch),
            None => {
                self.index.extend(batch);
                self.grown = true;
            }
        }
    }

    /// Files from the remembered index.
    fn add_remembered(&mut self, batch: Vec<FileEntry>) {
        if self.pending.is_some() {
            self.index.extend(batch);
            self.grown = true;
        }
    }

    /// The remembered index has been read. If it turned out empty or
    /// unreadable, the walk so far takes over.
    fn remembered_done(&mut self) {
        if self.index.len() == 0 {
            if let Some(pending) = self.pending.take() {
                self.index = pending;
                self.grown = true;
            }
        }
    }

    /// The walk is complete: it replaces the remembered index, and is
    /// remembered itself when it took a while.
    fn finish(&mut self) {
        if let Some(fresh) = self.pending.take() {
            self.index = fresh;
            self.text = None;
        }
        self.indexing_done = true;
        self.stale = true;

        let Some(save_to) = self.save_to.take() else {
            return;
        };
        if self.started.elapsed() < index_cache::MIN_WALK && !save_to.exists() {
            return;
        }
        let entries: Vec<(String, bool)> = self
            .index
            .entries
            .iter()
            // A path that is not valid Unicode can't be rebuilt from `rel`.
            .filter_map(|entry| {
                Some((
                    entry
                        .path
                        .strip_prefix(&self.root)
                        .ok()?
                        .to_str()?
                        .to_owned(),
                    entry.folder,
                ))
            })
            .collect();
        thread::spawn(move || {
            let _ = index_cache::save(&save_to, entries);
        });
    }

    fn current(&self) -> (String, SearchMode) {
        (self.query.clone(), self.mode)
    }

    /// `None` when a search is due now, otherwise how long to wait for more
    /// input. New files are shown at most every `interval`.
    fn wait(&self, last: Option<Instant>, interval: Duration) -> Option<Duration> {
        if self.stale || self.shown.as_ref() != Some(&self.current()) {
            return None;
        }
        if !self.grown {
            return Some(Duration::from_secs(3600));
        }
        let since = last.map_or(interval, |at| at.elapsed());
        interval.checked_sub(since).filter(|left| !left.is_zero())
    }

    fn update_with(&self, rows: Vec<Row>, matched: usize, reset: bool, busy: bool) -> SearchUpdate {
        SearchUpdate {
            generation: self.seen,
            query: self.query.clone(),
            mode: self.mode,
            rows,
            matched,
            total: self.index.len(),
            reset,
            indexing_done: self.indexing_done,
            busy,
            text_stats: TextStats::default(),
        }
    }

    /// Runs the current search and sends the results. Returns false once the
    /// finder has closed.
    fn update(&mut self, updates: &Sender<SearchUpdate>) -> bool {
        let reset = self.shown.as_ref() != Some(&self.current());
        self.shown = Some(self.current());
        self.grown = false;
        self.stale = false;
        if self.mode == SearchMode::Text {
            return self.search_text(reset, updates);
        }
        self.text = None;
        let parsed = Query::parse(&self.query);
        let folders = self.mode == SearchMode::Folders;
        let limit = if self.indexing_done {
            MAX_RESULTS
        } else {
            LIVE_RESULTS
        };
        let cancelled = || self.generation.load(AtomicOrdering::SeqCst) != self.seen;
        let mut frame = self.update_with(Vec::new(), 0, reset, true);
        let rows = |entries: &[FileEntry], results: &SearchResults| {
            results
                .items
                .iter()
                .map(|&id| Row {
                    entry: entries[id as usize].clone(),
                    hit: None,
                })
                .collect()
        };
        let results = self.index.search_progressive(
            &self.query,
            &parsed,
            limit,
            folders,
            cancelled,
            |entries, page| {
                let partial = SearchUpdate {
                    query: frame.query.clone(),
                    rows: rows(entries, &page),
                    matched: page.matched,
                    ..frame
                };
                frame.reset = false;
                updates.send(partial).is_ok()
            },
        );
        let Some(results) = results else {
            return cancelled();
        };
        if cancelled() {
            return true;
        }
        frame.busy = false;
        frame.matched = results.matched;
        frame.rows = rows(&self.index.entries, &results);
        updates.send(frame).is_ok()
    }

    fn search_text(&mut self, reset: bool, updates: &Sender<SearchUpdate>) -> bool {
        let pattern = (self.query.trim().chars().count() >= TEXT_MIN_CHARS)
            .then(|| grep::pattern(&self.query))
            .flatten();
        let Some(pattern) = pattern else {
            self.text = None;
            return updates
                .send(self.update_with(Vec::new(), 0, reset, false))
                .is_ok();
        };

        // Carry on over newly indexed files when the text is unchanged.
        let mut cache = match self.text.take() {
            Some(cache) if cache.query == self.query => cache,
            _ => TextCache {
                query: self.query.clone(),
                scanned: 0,
                rows: Vec::new(),
                stats: TextStats {
                    per_file: grep::MAX_HITS_PER_FILE * self.expansion,
                    limit: MAX_RESULTS * self.expansion,
                    ..Default::default()
                },
            },
        };
        let mut reset = reset;
        let mut last_sent = Instant::now();
        let total = self.index.len();
        while !cache.stats.full && cache.scanned < total {
            if self.generation.load(AtomicOrdering::SeqCst) != self.seen {
                // A newer query is waiting; drop this one.
                return true;
            }
            let end = (cache.scanned + TEXT_CHUNK).min(total);
            let limit = cache.stats.per_file;
            let found: Vec<_> = self.index.entries[cache.scanned..end]
                .par_iter()
                .filter(|e| !e.folder)
                .map(|e| (e, grep::search_file(&e.path, &pattern, limit + 1)))
                .collect();
            for (entry, hits) in found {
                let Some(hits) = hits else {
                    cache.stats.skipped += 1;
                    continue;
                };
                if hits.len() > limit {
                    cache.stats.capped += 1;
                }
                let room = cache.stats.limit - cache.rows.len();
                cache
                    .rows
                    .extend(hits.into_iter().take(limit.min(room)).map(|hit| Row {
                        entry: entry.clone(),
                        hit: Some(hit),
                    }));
                if cache.rows.len() >= cache.stats.limit {
                    cache.stats.full = true;
                    break;
                }
            }
            cache.scanned = end;
            let more = !cache.stats.full && cache.scanned < total;
            if more && last_sent.elapsed() >= Duration::from_millis(TEXT_PARTIAL_MS) {
                let mut update =
                    self.update_with(cache.rows.clone(), cache.rows.len(), reset, true);
                update.text_stats = cache.stats;
                if updates.send(update).is_err() {
                    return false;
                }
                reset = false;
                last_sent = Instant::now();
            }
        }
        let mut update = self.update_with(cache.rows.clone(), cache.rows.len(), reset, false);
        update.text_stats = cache.stats;
        self.text = Some(cache);
        updates.send(update).is_ok()
    }
}

/// Where the search thread gets its files from.
struct Sources {
    /// The walk of the folder.
    walk: Receiver<Vec<FileEntry>>,
    /// The index remembered from an earlier run, if any.
    remembered: Option<Receiver<Vec<FileEntry>>>,
    /// Where to remember this run's index.
    save_to: Option<PathBuf>,
}

/// Runs searches away from the UI thread, so typing never waits for one.
/// Queries and files that arrive during a search are folded into the next.
fn spawn_searcher(
    root: PathBuf,
    sources: Sources,
    requests: Receiver<(u64, SearchRequest)>,
    updates: Sender<SearchUpdate>,
    generation: Arc<AtomicU64>,
) {
    thread::spawn(move || {
        let mut searcher = Searcher::new(root, generation);
        searcher.save_to = sources.save_to;
        let mut remembered = sources.remembered;
        if remembered.is_some() {
            searcher.pending = Some(SearchIndex::new());
        }
        let mut batches = Some(sources.walk);
        let interval = Duration::from_millis(BATCH_CHECK_MS);
        let mut last_search: Option<Instant> = None;
        loop {
            while let Ok((generation, request)) = requests.try_recv() {
                searcher.seen = generation;
                searcher.apply(request);
            }
            if let Some(receiver) = &remembered {
                if drain(receiver, |batch| searcher.add_remembered(batch)) {
                    searcher.remembered_done();
                    remembered = None;
                }
            }
            if let Some(receiver) = &batches {
                if drain(receiver, |batch| searcher.add(batch)) {
                    searcher.finish();
                    batches = None;
                    // The fresh walk replaced it; stop reading it.
                    remembered = None;
                }
            }

            let Some(timeout) = searcher.wait(last_search, interval) else {
                if !searcher.update(&updates) {
                    return;
                }
                // An initial empty frame must not delay the first real paths.
                let waiting_for_first = searcher.index.len() < LIVE_RESULTS
                    && searcher.index.cache.as_ref().is_none_or(|c| c.matched == 0);
                last_search = (!waiting_for_first).then(Instant::now);
                continue;
            };
            let walk = batches.clone().unwrap_or_else(never);
            let old = remembered.clone().unwrap_or_else(never);
            select! {
                recv(requests) -> request => match request {
                    Ok((generation, request)) => {
                        searcher.seen = generation;
                        searcher.apply(request);
                    },
                    // The finder has closed.
                    Err(_) => return,
                },
                recv(walk) -> batch => match batch {
                    Ok(batch) => searcher.add(batch),
                    Err(_) => {
                        searcher.finish();
                        batches = None;
                        remembered = None;
                    }
                },
                recv(old) -> batch => match batch {
                    Ok(batch) => searcher.add_remembered(batch),
                    Err(_) => {
                        searcher.remembered_done();
                        remembered = None;
                    }
                },
                default(timeout) => {}
            }
        }
    });
}

/// Leave time for input even when the walker keeps the queue full.
fn drain(receiver: &Receiver<Vec<FileEntry>>, mut take: impl FnMut(Vec<FileEntry>)) -> bool {
    for _ in 0..4 {
        match receiver.try_recv() {
            Ok(batch) => take(batch),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => return true,
        }
    }
    false
}

/// Reads the remembered index for `root` on its own thread.
fn spawn_remembered(
    root: PathBuf,
    path: PathBuf,
    accept: Option<Selection>,
) -> Receiver<Vec<FileEntry>> {
    let (sender, receiver) = bounded(16);
    thread::spawn(move || {
        let _ = index_cache::load(&path, |batch| {
            let entries = batch
                .into_par_iter()
                .with_min_len(256)
                .filter(|(rel, folder)| {
                    !rel.is_empty()
                        && Path::new(rel)
                            .components()
                            .all(|c| matches!(c, std::path::Component::Normal(_)))
                        && accept
                            .as_ref()
                            .is_none_or(|accept| accept(&root.join(rel), *folder))
                })
                .map(|(rel, folder)| {
                    let path = root.join(rel);
                    if folder {
                        FileEntry::folder(path, &root)
                    } else {
                        FileEntry::new(path, &root)
                    }
                })
                .collect();
            sender.send(entries).is_ok()
        });
    });
    receiver
}

fn spawn_indexer(
    root: PathBuf,
    respect_gitignore: bool,
    rules: Arc<IgnoreRules>,
    sender: Sender<Vec<FileEntry>>,
    indexed: Arc<AtomicUsize>,
    done: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let mut builder = WalkBuilder::new(&root);
        builder
            .hidden(false)
            .follow_links(false)
            .same_file_system(false)
            .git_ignore(respect_gitignore)
            .git_global(respect_gitignore)
            .git_exclude(respect_gitignore)
            .parents(respect_gitignore)
            .ignore(respect_gitignore)
            .require_git(false)
            .threads(num_cpus::get());

        // Skip ignored directories instead of walking them and dropping their
        // files afterwards (node_modules, target, ...).
        let filter_root = root.clone();
        let filter_rules = Arc::clone(&rules);
        builder.filter_entry(move |entry| {
            if entry.depth() == 0 || !entry.file_type().is_some_and(|ft| ft.is_dir()) {
                return true;
            }
            if respect_gitignore && entry.file_name() == ".git" {
                return false;
            }
            let rel = entry
                .path()
                .strip_prefix(&filter_root)
                .unwrap_or(entry.path())
                .to_string_lossy();
            !filter_rules.prunes_dir(&rel)
        });

        let mut visitors = IndexVisitorBuilder {
            root: &root,
            rules: &rules,
            sender: &sender,
            indexed: &indexed,
        };
        builder.build_parallel().visit(&mut visitors);
        done.store(true, AtomicOrdering::SeqCst);
    });
}

struct IndexVisitorBuilder<'a> {
    root: &'a Path,
    rules: &'a IgnoreRules,
    sender: &'a Sender<Vec<FileEntry>>,
    indexed: &'a AtomicUsize,
}

impl<'s> ParallelVisitorBuilder<'s> for IndexVisitorBuilder<'s> {
    fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
        Box::new(IndexVisitor {
            root: self.root,
            rules: self.rules,
            sender: self.sender,
            indexed: self.indexed,
            batch: Vec::new(),
            seen_file: false,
            seen_folder: false,
            last_flush: Instant::now(),
        })
    }
}

/// One per walker thread; batches entries locally and flushes on drop.
struct IndexVisitor<'a> {
    root: &'a Path,
    rules: &'a IgnoreRules,
    sender: &'a Sender<Vec<FileEntry>>,
    indexed: &'a AtomicUsize,
    batch: Vec<FileEntry>,
    seen_file: bool,
    seen_folder: bool,
    last_flush: Instant,
}

impl IndexVisitor<'_> {
    /// Returns false once the UI has gone away.
    fn flush(&mut self) -> bool {
        if self.batch.is_empty() {
            return true;
        }
        let count = self.batch.len();
        let capacity = if count < 32 { 32 } else { CHUNK_SIZE };
        let batch = std::mem::replace(&mut self.batch, Vec::with_capacity(capacity));
        self.last_flush = Instant::now();
        let sent = self.sender.send(batch).is_ok();
        if sent {
            self.indexed.fetch_add(count, AtomicOrdering::SeqCst);
        }
        sent
    }
}

impl ParallelVisitor for IndexVisitor<'_> {
    fn visit(&mut self, entry: std::result::Result<ignore::DirEntry, ignore::Error>) -> WalkState {
        let Ok(entry) = entry else {
            return WalkState::Continue;
        };
        let Some(kind) = entry.file_type() else {
            return WalkState::Continue;
        };
        if entry.depth() == 0 || !(kind.is_file() || kind.is_dir()) {
            return WalkState::Continue;
        }
        let file = if kind.is_dir() {
            FileEntry::folder(entry.into_path(), self.root)
        } else {
            FileEntry::new(entry.into_path(), self.root)
        };
        if self.rules.matches(
            &file
                .path
                .strip_prefix(self.root)
                .unwrap_or(&file.path)
                .to_string_lossy(),
        ) || self
            .rules
            .1
            .as_ref()
            .is_some_and(|accept| !accept(&file.path, file.folder))
        {
            return WalkState::Continue;
        }
        // A sparse directory can take much longer than a frame to fill a batch.
        let seen = if file.folder {
            &mut self.seen_folder
        } else {
            &mut self.seen_file
        };
        let first = !std::mem::replace(seen, true);
        self.batch.push(file);
        if (first
            || self.batch.len() >= CHUNK_SIZE
            || (self.batch.len() >= 32
                && self.indexed.load(AtomicOrdering::Relaxed) < LIVE_RESULTS)
            || self.last_flush.elapsed() >= Duration::from_millis(8))
            && !self.flush()
        {
            return WalkState::Quit;
        }
        WalkState::Continue
    }
}

impl Drop for IndexVisitor<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}

/// A single-line text input whose cursor is a char index, so editing is safe
/// for non-ASCII input.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct LineEditor {
    text: String,
    cursor: usize,
}

impl LineEditor {
    fn with_text(text: String) -> Self {
        let cursor = text.chars().count();
        Self { text, cursor }
    }

    fn byte_index(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.text.len())
    }

    fn char_len(&self) -> usize {
        self.text.chars().count()
    }

    fn before_cursor(&self) -> &str {
        &self.text[..self.byte_index(self.cursor)]
    }

    fn insert(&mut self, c: char) {
        let idx = self.byte_index(self.cursor);
        self.text.insert(idx, c);
        self.cursor += 1;
    }

    fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        let idx = self.byte_index(self.cursor);
        self.text.remove(idx);
        true
    }

    fn delete(&mut self) -> bool {
        if self.cursor >= self.char_len() {
            return false;
        }
        let idx = self.byte_index(self.cursor);
        self.text.remove(idx);
        true
    }

    fn delete_word(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let chars: Vec<char> = self.text.chars().collect();
        let mut start = self.cursor;
        while start > 0 && chars[start - 1].is_whitespace() {
            start -= 1;
        }
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let (from, to) = (self.byte_index(start), self.byte_index(self.cursor));
        self.text.drain(from..to);
        self.cursor = start;
        true
    }

    /// Applies an editing key. `None` if the key is not an editing key,
    /// `Some(true)` if the text changed, `Some(false)` if only the cursor moved.
    fn handle_key(&mut self, key: &KeyEvent) -> Option<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('h') if ctrl => Some(self.backspace()),
            KeyCode::Char('w') if ctrl => Some(self.delete_word()),
            KeyCode::Backspace if alt => Some(self.delete_word()),
            KeyCode::Char('a') if ctrl => {
                self.cursor = 0;
                Some(false)
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert(c);
                Some(true)
            }
            KeyCode::Backspace => Some(self.backspace()),
            KeyCode::Delete => Some(self.delete()),
            KeyCode::Left => {
                self.cursor = self.cursor.saturating_sub(1);
                Some(false)
            }
            KeyCode::Right => {
                self.cursor = (self.cursor + 1).min(self.char_len());
                Some(false)
            }
            KeyCode::Home => {
                self.cursor = 0;
                Some(false)
            }
            KeyCode::End => {
                self.cursor = self.char_len();
                Some(false)
            }
            _ => None,
        }
    }
}

#[derive(Default)]
struct ResultList {
    items: Vec<Row>,
    matched: usize,
    selected: usize,
    offset: usize,
    height: usize,
    marked: HashSet<PathBuf>,
}

impl ResultList {
    fn selected_row(&self) -> Option<&Row> {
        self.items.get(self.selected)
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        self.selected_row().map(|row| &row.entry)
    }

    /// Replaces the results. Unless `reset`, keeps the same row selected when
    /// it is still present (new files arriving while indexing).
    fn set(&mut self, items: Vec<Row>, matched: usize, reset: bool) {
        let previous = if reset {
            None
        } else {
            self.selected_row().cloned()
        };
        self.items = items;
        self.matched = matched;
        self.selected = previous
            .and_then(|previous| self.items.iter().position(|item| item.same(&previous)))
            .unwrap_or(if reset { 0 } else { self.selected });
        if reset {
            self.offset = 0;
        }
        self.clamp();
    }

    fn set_height(&mut self, height: usize) {
        self.height = height.max(1);
        self.clamp();
    }

    fn clamp(&mut self) {
        self.selected = self.selected.min(self.items.len().saturating_sub(1));
        if self.selected < self.offset {
            self.offset = self.selected;
        } else if self.height > 0 && self.selected >= self.offset + self.height {
            self.offset = self.selected + 1 - self.height;
        }
        let max_offset = self.items.len().saturating_sub(self.height.max(1));
        self.offset = self.offset.min(max_offset);
    }

    fn move_by(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.clamp();
    }

    fn page(&mut self, direction: isize) {
        let half = (self.height / 2).max(1) as isize;
        self.move_by(direction * half);
    }

    fn first(&mut self) {
        self.selected = 0;
        self.clamp();
    }

    fn last(&mut self) {
        self.selected = self.items.len().saturating_sub(1);
        self.clamp();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum InputMode {
    Normal,
    Rename(LineEditor),
}

enum Action {
    None,
    Redraw,
    Search,
    Accept,
    Cancel,
    /// Paths, and the line to open at when there is a single one.
    Edit(Vec<PathBuf>, Option<u32>),
}

fn remap(path: &Path, old: &Path, new: &Path) -> PathBuf {
    match path.strip_prefix(old) {
        Ok(suffix) if suffix.as_os_str().is_empty() => new.to_owned(),
        Ok(suffix) => new.join(suffix),
        Err(_) => path.to_owned(),
    }
}

struct App {
    text_stats: TextStats,
    selection: Option<Selection>,
    patch: Option<Patch>,
    explorer: Option<String>,
    help: bool,
    rename_identity: Option<(PathBuf, lla_plugin_utils::transfer::Identity)>,
    searches: Sender<(u64, SearchRequest)>,
    generation: Arc<AtomicU64>,
    mode_kind: SearchMode,
    /// The mode of the rows on screen, which lags behind `mode_kind` until
    /// the search answers.
    shown_mode: SearchMode,
    busy: bool,
    /// For highlighting the visible rows.
    matcher: RefCell<Matcher>,
    total: usize,
    query: LineEditor,
    parsed: Query,
    results: ResultList,
    selection_moved: bool,
    mode: InputMode,
    status: Option<(String, Instant)>,
    show_icons: bool,
    preview_enabled: bool,
    previews: Sender<preview::Request>,
    preview: Option<preview::Preview>,
    preview_pending: Option<preview::Request>,
    /// The Kitty image on screen: file, column, row, width and height.
    placed: Option<(PathBuf, u16, u16, u16, u16)>,
    indexed: usize,
    indexing_done: bool,
    started: Instant,
}

impl App {
    fn new(
        show_icons: bool,
        mode: SearchMode,
        searches: Sender<(u64, SearchRequest)>,
        generation: Arc<AtomicU64>,
        previews: Sender<preview::Request>,
    ) -> Self {
        Self {
            text_stats: TextStats::default(),
            selection: None,
            patch: None,
            explorer: None,
            help: false,
            rename_identity: None,
            searches,
            generation,
            mode_kind: mode,
            shown_mode: mode,
            busy: false,
            matcher: RefCell::new(Matcher::new(match_config())),
            total: 0,
            query: LineEditor::default(),
            parsed: Query::default(),
            results: ResultList::default(),
            selection_moved: false,
            mode: InputMode::Normal,
            status: None,
            show_icons,
            preview_enabled: true,
            previews,
            preview: None,
            preview_pending: None,
            placed: None,
            indexed: 0,
            indexing_done: false,
            started: Instant::now(),
        }
    }

    fn request(&self, request: SearchRequest) {
        let generation = self.generation.fetch_add(1, AtomicOrdering::SeqCst) + 1;
        let _ = self.searches.send((generation, request));
    }

    fn search(&self) {
        self.request(SearchRequest::Query {
            text: self.query.text.clone(),
            mode: self.mode_kind,
        });
    }

    fn apply(&mut self, update: SearchUpdate, reset: bool) {
        // Highlights follow the query the results are for, which can lag
        // behind what has been typed.
        self.parsed = Query::parse(&update.query);
        self.shown_mode = update.mode;
        if reset {
            self.selection_moved = false;
        }
        self.results
            .set(update.rows, update.matched, !self.selection_moved);
        self.total = update.total;
        self.indexing_done = update.indexing_done;
        self.busy = update.busy;
        self.text_stats = update.text_stats;
    }

    fn show_preview(&mut self, preview: preview::Preview) {
        if self.preview_pending.as_ref() == Some(&preview.request) {
            self.preview_pending = None;
            self.preview = Some(preview);
        }
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.status = Some((message.into(), Instant::now()));
    }

    /// Clears an expired status message; returns true if a redraw is needed.
    fn expire_status(&mut self) -> bool {
        let expired = self.status.as_ref().is_some_and(|(_, at)| {
            at.elapsed() >= Duration::from_millis(STATUS_MESSAGE_TIMEOUT_MS)
        });
        if expired {
            self.status = None;
        }
        expired
    }

    fn selected_entry(&self) -> Option<&FileEntry> {
        self.results.selected_entry()
    }

    /// The marked paths, or the selected one when nothing is marked.
    fn actionable(&self, path: &Path) -> bool {
        path.symlink_metadata().is_ok_and(|m| {
            self.selection
                .as_ref()
                .is_none_or(|accept| accept(path, m.is_dir()))
        })
    }

    fn target_paths(&self) -> Vec<PathBuf> {
        let mut paths: Vec<_> = if self.results.marked.is_empty() {
            self.selected_entry()
                .map(|e| e.path.clone())
                .into_iter()
                .collect()
        } else {
            self.results.marked.iter().cloned().collect()
        };
        paths.retain(|p| self.actionable(p));
        paths.sort();
        paths
    }

    fn toggle_mark(&mut self) {
        if let Some(path) = self.selected_entry().map(|entry| entry.path.clone()) {
            if !self.actionable(&path) {
                self.set_status("Unavailable or navigation only");
                return;
            }
            if !self.results.marked.remove(&path) {
                self.results.marked.insert(path);
            }
        }
    }

    fn handle_key(&mut self, key: KeyEvent) -> Action {
        if let InputMode::Rename(_) = self.mode {
            return self.handle_rename_key(key);
        }

        if self.help {
            self.help = false;
            return Action::Redraw;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::F(1) => {
                self.help = true;
                Action::Redraw
            }
            KeyCode::F(3) if self.mode_kind == SearchMode::Text => {
                if self.text_stats.limit >= MAX_RESULTS * 16 {
                    self.set_status("Limit reached. Refine your text query.");
                } else {
                    self.request(SearchRequest::Expand);
                    self.busy = true;
                }
                Action::Redraw
            }
            KeyCode::Esc => Action::Cancel,
            KeyCode::Char('c') if ctrl => Action::Cancel,
            KeyCode::Enter if self.selected_entry().is_some() && self.target_paths().is_empty() => {
                self.set_status("This entry is missing or filtered out");
                Action::Redraw
            }
            KeyCode::Enter => Action::Accept,
            KeyCode::Up => self.navigate(|list| list.move_by(-1)),
            KeyCode::Down => self.navigate(|list| list.move_by(1)),
            KeyCode::Char('k' | 'p') if ctrl => self.navigate(|list| list.move_by(-1)),
            KeyCode::Char('j' | 'n') if ctrl => self.navigate(|list| list.move_by(1)),
            KeyCode::PageUp => self.navigate(|list| list.page(-1)),
            KeyCode::PageDown => self.navigate(|list| list.page(1)),
            KeyCode::Char('u') if ctrl => self.navigate(|list| list.page(-1)),
            KeyCode::Char('d') if ctrl => self.navigate(|list| list.page(1)),
            KeyCode::Home if ctrl => self.navigate(ResultList::first),
            KeyCode::End if ctrl => self.navigate(ResultList::last),
            // Vim-like: ^G goes to the top, ^⇧G (or Alt-G, for terminals that
            // can't tell ^G and ^⇧G apart) to the bottom.
            KeyCode::Char('g' | 'G') if ctrl && shift => self.navigate(ResultList::last),
            KeyCode::Char('G') if ctrl => self.navigate(ResultList::last),
            KeyCode::Char('g') if ctrl => self.navigate(ResultList::first),
            KeyCode::Char('g' | 'G') if alt => self.navigate(ResultList::last),
            KeyCode::Tab => {
                self.toggle_mark();
                self.navigate(|list| list.move_by(1))
            }
            KeyCode::BackTab => {
                self.toggle_mark();
                self.navigate(|list| list.move_by(-1))
            }
            KeyCode::Char('t') if ctrl => {
                self.preview_enabled = !self.preview_enabled;
                Action::Redraw
            }
            KeyCode::Char(c) if ctrl && c.eq_ignore_ascii_case(&'y') => {
                let paths = self.target_paths();
                if paths.is_empty() {
                    self.set_status("Copy path unavailable for missing or filtered entries");
                } else {
                    let content = paths
                        .iter()
                        .map(|path| path.to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("\n");
                    match copy_to_clipboard(&content) {
                        Ok(()) => self.set_status(format!("Copied {} path(s)", paths.len())),
                        Err(e) => self.set_status(format!("Copy failed: {}", e)),
                    }
                }
                Action::Redraw
            }
            KeyCode::Char(c) if ctrl && c.eq_ignore_ascii_case(&'o') => {
                let paths = self.target_paths();
                if paths.is_empty() {
                    self.set_status("Open unavailable for missing or filtered entries");
                }
                for path in paths {
                    if let Err(e) = open_path(&path) {
                        self.set_status(format!("Open failed: {}", e));
                    }
                }
                Action::Redraw
            }
            KeyCode::Char('e') if ctrl => {
                let paths = self.target_paths();
                if paths.is_empty() {
                    self.set_status("Edit unavailable for missing or filtered entries");
                    Action::Redraw
                } else {
                    let line = if self.results.marked.is_empty() {
                        self.results
                            .selected_row()
                            .and_then(|row| row.hit.as_ref())
                            .map(|hit| hit.line)
                            .or_else(|| self.patch.as_ref().and_then(|get| get(&paths[0]).1))
                    } else {
                        None
                    };
                    Action::Edit(paths, line)
                }
            }
            KeyCode::Char('f') if ctrl => {
                self.mode_kind = self.mode_kind.next();
                self.status = None;
                Action::Search
            }
            KeyCode::F(2) => {
                if !self.indexing_done || self.busy || self.patch.is_some() {
                    self.set_status("Rename is unavailable during indexing or Git review");
                } else if let Some(entry) = self.selected_entry() {
                    let path = entry.path.clone();
                    if path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_none_or(|n| n.chars().any(char::is_control))
                    {
                        self.set_status("Rename unavailable for non-UTF-8 or control characters");
                        return Action::Redraw;
                    }
                    if !self.actionable(&path) {
                        self.set_status("Navigation only");
                        return Action::Redraw;
                    }
                    if let Err(reason) = crate::scan::protect_for_removal(&path) {
                        self.set_status(reason);
                        return Action::Redraw;
                    }
                    if let Ok(id) = lla_plugin_utils::transfer::Identity::read(&path) {
                        self.mode =
                            InputMode::Rename(LineEditor::with_text(entry.name().to_string()));
                        self.rename_identity = Some((path, id));
                    }
                }
                Action::Redraw
            }
            _ => match self.query.handle_key(&key) {
                Some(true) => {
                    self.status = None;
                    Action::Search
                }
                Some(false) => Action::Redraw,
                None => Action::None,
            },
        }
    }

    fn navigate(&mut self, f: impl FnOnce(&mut ResultList)) -> Action {
        f(&mut self.results);
        self.selection_moved = self.selected_entry().is_some();
        Action::Redraw
    }

    fn handle_rename_key(&mut self, key: KeyEvent) -> Action {
        let InputMode::Rename(editor) = &mut self.mode else {
            return Action::None;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                self.mode = InputMode::Normal;
                self.set_status("Rename cancelled");
            }
            KeyCode::Char('c') if ctrl => {
                self.mode = InputMode::Normal;
                self.set_status("Rename cancelled");
            }
            KeyCode::Char('e') if ctrl => editor.cursor = editor.char_len(),
            KeyCode::Enter => {
                let new_name = editor.text.trim().to_string();
                self.mode = InputMode::Normal;
                self.rename_selected(&new_name);
            }
            _ => {
                editor.handle_key(&key);
            }
        }
        Action::Redraw
    }

    fn rename_selected(&mut self, new_name: &str) {
        let Some(old_path) = self.selected_entry().map(|entry| entry.path.clone()) else {
            return;
        };
        let unchanged = old_path
            .file_name()
            .is_some_and(|name| name.to_string_lossy() == new_name);
        if new_name.is_empty() || unchanged {
            return;
        }
        if !self
            .rename_identity
            .take()
            .is_some_and(|(path, id)| path == old_path && id.validate(&path).is_ok())
            || !self.actionable(&old_path)
            || crate::scan::protect_for_removal(&old_path).is_err()
        {
            self.set_status("Selection changed or protected. Refresh and retry.");
            return;
        }
        match rename_file(&old_path, new_name) {
            Ok(new_path) => {
                let marks = std::mem::take(&mut self.results.marked);
                self.results.marked = marks
                    .into_iter()
                    .map(|p| remap(&p, &old_path, &new_path))
                    .filter(|p| self.actionable(p))
                    .collect();
                self.preview = None;
                self.preview_pending = None;
                self.request(SearchRequest::Rename {
                    old: old_path.clone(),
                    new: new_path.clone(),
                    selection: self.selection.clone(),
                });
                self.set_status(format!("Renamed to {}", new_path.display()));
            }
            Err(e) => self.set_status(format!("Rename failed: {}", e)),
        }
    }

    fn accept(&self) -> Vec<PathBuf> {
        self.target_paths()
    }

    fn draw(&mut self, out: &mut impl Write) -> io::Result<()> {
        let (width, height) = terminal::size()?;
        let (width, height) = (width as usize, height as usize);
        if width < 10 || height < 4 {
            return Ok(());
        }
        if self.help {
            if self.placed.take().is_some() {
                clear_images(out);
            }
            return explorer::help(out, self.explorer.is_some(), width, height);
        }
        let list_height = height - 3;
        self.results.set_height(list_height);

        let preview_width = if self.preview_enabled && width >= PREVIEW_MIN_WIDTH {
            width * 45 / 100
        } else {
            0
        };
        let list_width = if preview_width > 0 {
            width - preview_width - 2
        } else {
            width
        };

        queue!(out, cursor::Hide)?;
        let prompt = self.render_prompt(width);
        queue!(out, cursor::MoveTo(0, 0), Print(fit(&prompt, width)))?;
        queue!(
            out,
            cursor::MoveTo(0, 1),
            Print(if let Some(location) = &self.explorer {
                tint(fit(location, width), palette::current().accent)
            } else {
                tint("─".repeat(width), palette::current().faint)
            })
        )?;

        let rows = self.render_rows(list_width);
        let preview = if preview_width > 0 {
            self.preview_lines(list_height, preview_width)
        } else {
            Vec::new()
        };
        // Where the preview image belongs, if there is one.
        let preview_x = (list_width + 2) as u16;
        let wanted = self
            .preview
            .as_ref()
            .filter(|shown| {
                !preview.is_empty()
                    && self
                        .selected_entry()
                        .is_some_and(|entry| entry.path == shown.request.path)
                    && graphics::protocol() == Protocol::Kitty
            })
            .and_then(|shown| {
                let (graphic, top) = shown.graphic.as_ref()?;
                Some((
                    shown.request.path.clone(),
                    preview_x,
                    (top + 2) as u16,
                    graphic.cols,
                    graphic.rows,
                ))
            });
        // Rows under an image that is already up are left alone, so it is
        // not painted over.
        let keep = |row: usize| {
            let row = (row + 2) as u16;
            matches!((&wanted, &self.placed), (Some(a), Some(b)) if a == b && row >= a.2 && row < a.2 + a.4)
        };
        for row in 0..list_height {
            queue!(out, cursor::MoveTo(0, (row + 2) as u16))?;
            let line = rows.get(row).map(String::as_str).unwrap_or("");
            queue!(out, Print(fit(line, list_width)))?;
            if preview_width > 0 {
                queue!(out, Print(tint(" │", palette::current().faint)))?;
                if !keep(row) {
                    let text = preview.get(row).map(String::as_str).unwrap_or("");
                    queue!(out, Print(fit(text, preview_width)))?;
                }
            }
        }
        if wanted != self.placed {
            if self.placed.is_some() {
                queue!(out, Print(graphics::kitty_delete()))?;
            }
            if let (Some(place), Some((graphic, _))) = (
                &wanted,
                self.preview
                    .as_ref()
                    .and_then(|shown| shown.graphic.as_ref()),
            ) {
                queue!(
                    out,
                    cursor::MoveTo(place.1, place.2),
                    Print(graphics::kitty_place(graphic))
                )?;
            }
            self.placed = wanted;
        }

        let (status, status_cursor) = self.render_status(width);
        queue!(
            out,
            cursor::MoveTo(0, (height - 1) as u16),
            Print(fit(&status, width - 1)),
            terminal::Clear(ClearType::UntilNewLine)
        )?;

        let (col, row) = match status_cursor {
            Some(col) => (col, height - 1),
            None => (
                console::measure_text_width(&self.prompt_prefix())
                    + console::measure_text_width(self.query.before_cursor()),
                0,
            ),
        };
        queue!(
            out,
            cursor::MoveTo(col.min(width - 1) as u16, row as u16),
            cursor::Show
        )?;
        out.flush()
    }

    /// The mode name and the prompt arrow.
    fn prompt_prefix(&self) -> String {
        let ui = palette::current();
        format!(
            " {}{}",
            tint(
                if self.explorer.is_some() {
                    "explore"
                } else if self.patch.is_some() && self.mode_kind == SearchMode::Files {
                    "changes"
                } else {
                    self.mode_kind.label()
                },
                ui.muted
            ),
            PROMPT.color(ui.accent.colored()).bold()
        )
    }

    fn render_prompt(&self, width: usize) -> String {
        let ui = palette::current();
        let accent = ui.accent.colored();
        let input = if self.query.text.is_empty() {
            let placeholder = match self.mode_kind {
                SearchMode::Files => "Type to search  ('exact ^prefix suffix$ !exclude)",
                SearchMode::Folders => "Type to search folders",
                SearchMode::Text => "Type to search inside files",
            };
            tint(placeholder, ui.muted)
        } else {
            self.query.text.color(ui.text.colored()).bold().to_string()
        };

        let spinner = if self.indexing_done && !self.busy {
            String::new()
        } else {
            let frame = (self.started.elapsed().as_millis() / SPINNER_INTERVAL_MS as u128) as usize
                % SPINNER_FRAMES.len();
            format!("{} ", SPINNER_FRAMES[frame].color(accent))
        };
        let count = if self.shown_mode == SearchMode::Text {
            let more = if self.text_stats.full || self.text_stats.capped > 0 {
                "+"
            } else {
                ""
            };
            format!("{}{} lines", self.results.matched, more)
        } else {
            format!("{}/{}", self.results.matched, self.total)
        };
        let counter = format!("{}{} ", spinner, tint(count, ui.muted));

        let left = format!("{}{}", self.prompt_prefix(), input);
        let room = width.saturating_sub(console::measure_text_width(&counter));
        format!("{}{}", fit(&left, room), counter)
    }

    fn render_rows(&self, width: usize) -> Vec<String> {
        if self.results.items.is_empty() {
            let short = self.query.text.trim().chars().count() < TEXT_MIN_CHARS;
            let message = if !self.indexing_done && self.total == 0 {
                format!("Indexing files... {} found", self.indexed)
            } else if self.total == 0 {
                "No files found".to_string()
            } else if self.mode_kind == SearchMode::Text && short {
                format!("Type at least {TEXT_MIN_CHARS} characters to search inside files")
            } else if self.busy || !self.indexing_done || self.shown_mode != self.mode_kind {
                "Searching...".to_string()
            } else {
                format!("No matches ({} files indexed)", self.total)
            };
            return vec![format!("  {}", tint(message, palette::current().muted))];
        }

        // Consecutive text hits share a path. Reuse its kind only for this frame.
        let mut last_hit: Option<(&Path, FileKind)> = None;
        let window = self
            .results
            .items
            .iter()
            .enumerate()
            .skip(self.results.offset)
            .take(self.results.height);

        window
            .map(|(idx, row)| {
                let entry = &row.entry;
                let selected = idx == self.results.selected;
                let marked = self.results.marked.contains(&entry.path);
                if let Some(hit) = &row.hit {
                    let kind = match last_hit {
                        Some((path, kind)) if path == entry.path.as_path() => kind,
                        _ => FileKind::of_path(&entry.path),
                    };
                    last_hit = Some((&entry.path, kind));
                    return render_hit_row(
                        entry,
                        hit,
                        kind,
                        selected,
                        marked,
                        self.show_icons,
                        width,
                    );
                }
                let positions = self.parsed.positions(entry, &mut self.matcher.borrow_mut());
                render_row(entry, &positions, selected, marked, self.show_icons, width)
            })
            .collect()
    }

    /// The status line, plus the cursor column when the cursor belongs there.
    fn render_status(&self, width: usize) -> (String, Option<usize>) {
        let ui = palette::current();
        let hint = |s: &str| tint(s, ui.muted);
        match &self.mode {
            InputMode::Rename(editor) => {
                let label = " RENAME ".color(ui.warning.colored()).bold().to_string();
                let line = format!(
                    "{} {}  {}",
                    label,
                    editor.text.bold(),
                    hint("enter confirm · esc cancel")
                );
                let col = console::measure_text_width(&label)
                    + 1
                    + console::measure_text_width(editor.before_cursor());
                (line, Some(col))
            }
            InputMode::Normal => {
                let marked = if self.results.marked.is_empty() {
                    String::new()
                } else {
                    format!(
                        "{} ",
                        format!(" {} marked ", self.results.marked.len())
                            .color(ui.warning.colored())
                            .bold()
                    )
                };
                let body = match &self.status {
                    Some((message, _)) => tint(preview::sanitize(message), ui.success),
                    None if self.explorer.is_some()=>hint(" F1 help · F3 actions · F4 sort · Tab mark · ← parent · ↵ enter · Esc quit"),
                    None if self.mode_kind==SearchMode::Text=>{
                        let stats=self.text_stats;
                        let mut notes=Vec::new();
                        if stats.full || stats.capped>0 {notes.push(format!("F3 expand · {} per file / {} total",stats.per_file,stats.limit));}
                        if stats.skipped>0 {notes.push(format!("{} skipped (binary, >8 MiB or unreadable)",stats.skipped));}
                        notes.push("F1 help · ^e edit".into());
                        hint(&notes.join(" · "))
                    },
                    None => {
                        let preview_hint = if width >= PREVIEW_MIN_WIDTH {
                            " ^t preview ·"
                        } else {
                            ""
                        };
                        hint(&format!(
                            " F1 help · ↵ select · tab mark ·{} ^e edit · F2 rename · ^y copy · ^o open · ^g/M-g top/end · esc quit",
                            preview_hint
                        ))
                    }
                };
                (format!("{}{}", marked, body), None)
            }
        }
    }

    /// Only show a completed preview matching this selection.
    fn preview_lines(&mut self, height: usize, width: usize) -> Vec<String> {
        let Some(row) = self.results.selected_row() else {
            return Vec::new();
        };
        let review_deleted = self.patch.is_some()
            && row
                .entry
                .path
                .symlink_metadata()
                .is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
        if !(review_deleted || self.actionable(&row.entry.path)) {
            return Vec::new();
        }
        let request = preview::Request {
            path: row.entry.path.clone(),
            height,
            width,
            line: row.hit.as_ref().map(|hit| hit.line),
        };
        let ready = self
            .preview
            .as_ref()
            .is_some_and(|shown| shown.request == request);
        if !ready && self.preview_pending.as_ref() != Some(&request) {
            let _ = self.previews.send(request.clone());
            self.preview_pending = Some(request.clone());
        }
        self.preview
            .as_ref()
            .filter(|shown| shown.request == request)
            .map(|shown| shown.lines.clone())
            .unwrap_or_default()
    }
}

const PROMPT: &str = " ❯ ";

fn tint(text: impl AsRef<str>, tone: Tone) -> String {
    text.as_ref().color(tone.colored()).to_string()
}

/// Truncates (ANSI-aware) and pads `text` to exactly `width` columns, so rows
/// overwrite the previous frame without clearing the screen.
fn fit(text: &str, width: usize) -> String {
    let measured = console::measure_text_width(text);
    if measured > width {
        // `truncate_str` also cuts text that fits exactly, so only call it
        // when the text is really too wide.
        return console::truncate_str(text, width, "…").into_owned();
    }
    format!("{}{}", text, " ".repeat(width - measured))
}

/// Splits `text` into runs of highlighted / plain chars and styles each run.
/// `positions` are sorted char indices relative to `offset`.
fn highlight_runs(
    text: &str,
    offset: usize,
    positions: &[usize],
    plain: impl Fn(&str) -> String,
    highlighted: impl Fn(&str) -> String,
) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let mut run_highlighted = false;
    for (idx, c) in text.chars().enumerate() {
        let is_highlighted = positions.binary_search(&(idx + offset)).is_ok();
        if is_highlighted != run_highlighted && !run.is_empty() {
            out.push_str(&if run_highlighted {
                highlighted(&run)
            } else {
                plain(&run)
            });
            run.clear();
        }
        run_highlighted = is_highlighted;
        run.push(c);
    }
    if !run.is_empty() {
        out.push_str(&if run_highlighted {
            highlighted(&run)
        } else {
            plain(&run)
        });
    }
    out
}

/// A text-mode row: `path:line  matching text`.
fn render_hit_row(
    entry: &FileEntry,
    hit: &grep::Hit,
    kind: FileKind,
    selected: bool,
    marked: bool,
    show_icons: bool,
    width: usize,
) -> String {
    let ui = palette::current();
    let pointer = if selected {
        "▌".color(ui.accent.colored()).bold().to_string()
    } else {
        " ".to_string()
    };
    let mark = if marked {
        "●".color(ui.warning.colored()).bold().to_string()
    } else {
        " ".to_string()
    };
    let base = colorize_file_name_as(&entry.path, kind).fgcolor();
    let name = match base {
        Some(color) => entry.name().color(color),
        None => entry.name().normal(),
    };
    let name = if selected { name.bold() } else { name };
    let dir = if entry.dir().is_empty() {
        String::new()
    } else {
        tint(
            format!("{}{}", entry.dir(), std::path::MAIN_SEPARATOR),
            ui.muted,
        )
    };
    let location = format_with_icon_as(
        &entry.path,
        kind,
        format!("{dir}{name}{}", tint(format!(":{}", hit.line), ui.faint)),
        show_icons,
    );

    // Keep the path to at most 45% of the row so the line stays readable.
    let location = fit_trimmed(&location, width * 45 / 100);
    let text = highlight_ranges(
        &hit.text,
        &hit.ranges,
        |s| tint(s, ui.text),
        |s| s.color(ui.warning.colored()).bold().to_string(),
    );
    format!(" {pointer}{mark} {location}  {text}")
}

/// Like `fit` but without padding.
fn fit_trimmed(text: &str, width: usize) -> String {
    if console::measure_text_width(text) > width {
        console::truncate_str(text, width, "…").into_owned()
    } else {
        text.to_string()
    }
}

/// Styles the char `ranges` of `text` with `highlighted`, the rest with `plain`.
fn highlight_ranges(
    text: &str,
    ranges: &[(usize, usize)],
    plain: impl Fn(&str) -> String,
    highlighted: impl Fn(&str) -> String,
) -> String {
    let positions: Vec<usize> = ranges.iter().flat_map(|&(from, to)| from..to).collect();
    highlight_runs(text, 0, &positions, plain, highlighted)
}

fn entry_meta(path: &Path, width: usize) -> (FileKind, String) {
    if width < 70 {
        return (FileKind::of_path(path), String::new());
    }
    let Ok(mut metadata) = path.symlink_metadata() else {
        return (FileKind::File, String::new());
    };
    let kind = FileKind::of_entry(path, Some(&fs_metadata::from_metadata(&metadata)));
    // Style the link itself, but keep displaying its target's size, date and permissions.
    if metadata.is_symlink() {
        let Ok(target) = path.metadata() else {
            return (kind, String::new());
        };
        metadata = target;
    }
    let modified = metadata
        .modified()
        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
    let size = if metadata.is_dir() {
        format!("      {}", tint("-", palette::current().faint))
    } else {
        format!("{:>7}", colorize_size(metadata.len()))
    };
    let date = colorize_date(&modified);
    let details = if width >= 100 {
        let perms = colorize_permissions(fs_metadata::permission_mode(&metadata), Some("symbolic"));
        format!("{}  {}  {}", perms, size, date)
    } else {
        format!("{}  {}", size, date)
    };
    (kind, details)
}

fn render_row(
    entry: &FileEntry,
    positions: &[usize],
    selected: bool,
    marked: bool,
    show_icons: bool,
    width: usize,
) -> String {
    let ui = palette::current();
    let (kind, meta) = entry_meta(&entry.path, width);
    let base = colorize_file_name_as(&entry.path, kind).fgcolor();

    let pointer = if selected {
        "▌".color(ui.accent.colored()).bold().to_string()
    } else {
        " ".to_string()
    };
    let mark = if marked {
        "●".color(ui.warning.colored()).bold().to_string()
    } else {
        " ".to_string()
    };

    let hl = |s: &str| s.color(ui.warning.colored()).bold().underline().to_string();
    let name = highlight_runs(
        entry.name(),
        entry.name_char,
        positions,
        |s| {
            let styled = match base {
                Some(color) => s.color(color),
                None => s.normal(),
            };
            if selected {
                styled.bold().to_string()
            } else {
                styled.to_string()
            }
        },
        hl,
    );
    let name = if entry.folder {
        format!("{name}{}", tint(std::path::MAIN_SEPARATOR_STR, ui.muted))
    } else {
        name
    };
    let name = format_with_icon_as(&entry.path, kind, name, show_icons);
    let dir = highlight_runs(
        entry.dir(),
        0,
        positions,
        |s| {
            if selected {
                tint(s, ui.accent)
            } else {
                tint(s, ui.muted)
            }
        },
        hl,
    );

    let left = if dir.is_empty() {
        format!(" {}{} {}", pointer, mark, name)
    } else {
        format!(" {}{} {}  {}", pointer, mark, name, dir)
    };
    if meta.is_empty() {
        return left;
    }
    let meta_width = console::measure_text_width(&meta);
    let room = width.saturating_sub(meta_width + 2);
    format!("{}  {}", fit(&left, room), meta)
}

/// Owns the terminal while the finder is open and restores it on drop, even
/// when an error unwinds out of the event loop.
struct TerminalSession {
    out: BufWriter<Box<dyn Write>>,
}

impl TerminalSession {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        let mut session = Self {
            out: BufWriter::with_capacity(64 * 1024, tty_writer()),
        };
        execute!(
            session.out,
            terminal::EnterAlternateScreen,
            terminal::Clear(ClearType::All)
        )?;
        Ok(session)
    }

    fn suspend(&mut self) -> io::Result<()> {
        clear_images(&mut self.out);
        execute!(self.out, terminal::LeaveAlternateScreen, cursor::Show)?;
        terminal::disable_raw_mode()
    }

    fn resume(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        execute!(
            self.out,
            terminal::EnterAlternateScreen,
            terminal::Clear(ClearType::All)
        )
    }
}

fn clear_images(out: &mut impl Write) {
    if graphics::protocol() == Protocol::Kitty {
        let _ = execute!(out, Print(graphics::kitty_delete()));
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        clear_images(&mut self.out);
        let _ = execute!(self.out, terminal::LeaveAlternateScreen, cursor::Show);
        let _ = terminal::disable_raw_mode();
    }
}

#[derive(Clone)]
pub struct FuzzyLister {
    selection: Option<Selection>,
    navigation: Option<Navigation>,
    explore: bool,
    changes: Option<(Vec<PathBuf>, Patch)>,
    config: crate::config::Config,
    respect_gitignore: bool,
    show_icons: bool,
    mode: SearchMode,
}

impl FuzzyLister {
    pub fn new(
        config: crate::config::Config,
        respect_gitignore: bool,
        show_icons: bool,
        mode: SearchMode,
    ) -> Self {
        Self {
            selection: None,
            navigation: None,
            explore: false,
            changes: None,
            show_icons,
            config,
            respect_gitignore,
            mode,
        }
    }

    pub fn with_selection(mut self, accept: Selection) -> Self {
        self.selection = Some(accept);
        self
    }

    pub fn with_navigation(mut self, allowed: Navigation) -> Self {
        self.navigation = Some(allowed);
        self
    }

    pub fn explore(mut self) -> Self {
        self.explore = true;
        self
    }

    pub fn with_changes(mut self, paths: Vec<PathBuf>, preview: Patch) -> Self {
        self.changes = Some((paths, preview));
        self
    }

    fn run_interactive(&self, directory: &str) -> Result<Vec<PathBuf>> {
        let _colors = crate::theme::report::picker_colors();
        let root = PathBuf::from(directory);
        if self.explore {
            return explorer::run(self, root);
        }
        let mut rules = IgnoreRules::new(&self.config.listers.fuzzy.ignore_patterns);
        rules.1 = self.selection.clone();
        let rules = Arc::new(rules);
        let selection = if self.changes.is_some() {
            self.selection.clone()
        } else {
            let scope = root.clone();
            let rules = rules.clone();
            let check: Selection = Arc::new(move |path, dir| {
                let Ok(rel) = path.strip_prefix(&scope) else {
                    return false;
                };
                !rules.matches(&rel.to_string_lossy())
                    && rules.1.as_ref().is_none_or(|accept| accept(path, dir))
            });
            Some(check)
        };
        let (sender, receiver) = bounded::<Vec<FileEntry>>(16);
        let indexed = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        if let Some((paths, _)) = &self.changes {
            // The provider filter may be narrower than the Git path scope.
            // Only deleted paths already admitted by the caller lack metadata.
            let paths = paths.clone();
            let scope = root.clone();
            let filter = self.selection.clone();
            let count = indexed.clone();
            thread::spawn(move || {
                for chunk in paths.chunks(CHUNK_SIZE) {
                    let entries = chunk
                        .iter()
                        .filter(|p| {
                            filter
                                .as_ref()
                                .is_none_or(|accept| match p.symlink_metadata() {
                                    Ok(meta) => accept(p, meta.is_dir()),
                                    Err(e) => e.kind() == io::ErrorKind::NotFound,
                                })
                        })
                        .map(|p| FileEntry::new(p.clone(), &scope))
                        .collect::<Vec<_>>();
                    count.fetch_add(entries.len(), AtomicOrdering::Relaxed);
                    if sender.send(entries).is_err() {
                        break;
                    }
                }
            });
        } else {
            spawn_indexer(
                root.clone(),
                self.respect_gitignore,
                rules,
                sender,
                Arc::clone(&indexed),
                Arc::clone(&done),
            );
        }

        let fuzzy = &self.config.listers.fuzzy;
        // Only persist an unrestricted index. A filtered search can read it
        // after checking each candidate, but must not poison subsequent runs.
        // Git ignore files can change independently of finder settings.
        let cache = (fuzzy.remember_index && self.changes.is_none() && !self.respect_gitignore)
            .then(|| index_cache::location(&root, self.respect_gitignore, &fuzzy.ignore_patterns))
            .flatten();
        let save_to = cache.clone().filter(|_| self.selection.is_none());
        let remembered = cache
            .filter(|path| path.exists())
            .map(|path| spawn_remembered(root.clone(), path, selection.clone()));
        let (search_sender, search_requests) = unbounded();
        let (update_sender, updates) = bounded(4);
        let generation = Arc::new(AtomicU64::new(0));
        spawn_searcher(
            root,
            Sources {
                walk: receiver,
                remembered,
                save_to,
            },
            search_requests,
            update_sender,
            Arc::clone(&generation),
        );
        let (preview_sender, preview_requests) = unbounded();
        let (preview_done, previews) = unbounded();
        let patch = self.changes.as_ref().map(|(_, cb)| cb.clone());
        preview::spawn_worker(
            preview_requests,
            preview_done,
            patch.clone(),
            selection.clone(),
            self.respect_gitignore,
        );
        preview::warm_up();

        let mut session = TerminalSession::enter()?;
        let mut app = App::new(
            self.show_icons,
            self.mode,
            search_sender,
            generation,
            preview_sender,
        );
        app.selection = selection;
        app.patch = patch;
        if self.mode != SearchMode::Files {
            app.search();
        }
        let mut accept_when_ready = false;
        let spinner_interval = Duration::from_millis(SPINNER_INTERVAL_MS);
        let mut last_draw = Instant::now();
        let mut dirty = true;

        loop {
            // Wait for input, then drain everything already queued so a burst
            // of keystrokes triggers a single search and a single redraw.
            let wait = if dirty || !updates.is_empty() || !previews.is_empty() {
                Duration::ZERO
            } else if app.busy || !app.indexing_done || app.preview_pending.is_some() {
                Duration::from_millis(1)
            } else {
                spinner_interval
            };
            let mut request_search = false;
            if event::poll(wait)? {
                loop {
                    match event::read()? {
                        Event::Key(key) if key.kind != KeyEventKind::Release => {
                            accept_when_ready = false;
                            // Expand operates on the query just typed in this burst.
                            if request_search && key.code == KeyCode::F(3) {
                                app.search();
                                request_search = false;
                            }
                            match app.handle_key(key) {
                                Action::None => {}
                                Action::Redraw => dirty = true,
                                Action::Search => {
                                    // Do not let Enter or another action use the previous query.
                                    app.results.set(Vec::new(), 0, true);
                                    app.preview_pending = None;
                                    app.busy = true;
                                    request_search = true;
                                    dirty = true;
                                }
                                Action::Accept
                                    if app.results.marked.is_empty()
                                        && app.selected_entry().is_none()
                                        && (app.busy || !app.indexing_done) =>
                                {
                                    accept_when_ready = true;
                                }
                                Action::Accept => return Ok(app.accept()),
                                Action::Cancel => return Ok(Vec::new()),
                                Action::Edit(paths, line) => {
                                    session.suspend()?;
                                    app.placed = None;
                                    let opened = open_in_editor(
                                        &paths,
                                        line,
                                        self.config.listers.fuzzy.editor.as_deref(),
                                    );
                                    session.resume()?;
                                    match opened {
                                        Ok(()) => app.set_status(format!(
                                            "Opened editor for {} file(s)",
                                            paths.len()
                                        )),
                                        Err(e) => {
                                            app.set_status(format!("Failed to open editor: {}", e))
                                        }
                                    }
                                    dirty = true;
                                }
                            }
                        }
                        Event::Resize(_, _) => dirty = true,
                        _ => {}
                    }
                    if !event::poll(Duration::ZERO)? {
                        break;
                    }
                }
            }

            if request_search {
                app.search();
            }
            // Handle keys against the row the user saw before changing rank.
            let mut latest = None;
            let mut reset = false;
            while let Ok(update) = updates.try_recv() {
                if update.generation != app.generation.load(AtomicOrdering::SeqCst)
                    || update.query != app.query.text
                    || update.mode != app.mode_kind
                {
                    continue;
                }
                reset |= update.reset;
                latest = Some(update);
            }
            if let Some(update) = latest {
                app.apply(update, reset);
                dirty = true;
            }
            while let Ok(preview) = previews.try_recv() {
                app.show_preview(preview);
                dirty = true;
            }
            app.indexed = indexed.load(AtomicOrdering::SeqCst);

            if accept_when_ready && !app.busy && app.indexing_done {
                let paths = app.accept();
                if !paths.is_empty() || app.selected_entry().is_none() {
                    return Ok(paths);
                }
                accept_when_ready = false;
                app.set_status("This entry is missing or filtered out");
                dirty = true;
            }
            if app.expire_status() {
                dirty = true;
            }
            if !app.indexing_done && last_draw.elapsed() >= spinner_interval {
                dirty = true;
            }
            if dirty {
                app.draw(&mut session.out)?;
                last_draw = Instant::now();
                dirty = false;
            }
        }
    }
}

impl FileLister for FuzzyLister {
    fn list_files(
        &self,
        directory: &str,
        _recursive: bool,
        _depth: Option<usize>,
    ) -> Result<Vec<PathBuf>> {
        self.run_interactive(directory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(rel: &str) -> FileEntry {
        FileEntry::new(Path::new("/root").join(rel), Path::new("/root"))
    }

    fn index_of(paths: &[&str]) -> SearchIndex {
        let mut index = SearchIndex::new();
        index.extend(paths.iter().map(|p| entry(p)).collect());
        index
    }

    fn search(index: &mut SearchIndex, raw: &str) -> Vec<String> {
        let query = Query::parse(raw);
        index
            .search(raw, &query, MAX_RESULTS, false)
            .items
            .into_iter()
            .map(|id| index.entry(id).rel.clone())
            .collect()
    }

    /// Times typing a query one key at a time over a real tree:
    /// `LLA_FUZZY_BENCH=~ cargo test --release fuzzy_typing_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn fuzzy_typing_speed() {
        let root = PathBuf::from(std::env::var("LLA_FUZZY_BENCH").unwrap());
        let (sender, receiver) = bounded::<Vec<FileEntry>>(16);
        let indexed = Arc::new(AtomicUsize::new(0));
        let done = Arc::new(AtomicBool::new(false));
        spawn_indexer(
            root.clone(),
            true,
            Arc::new(IgnoreRules::new(&[])),
            sender,
            indexed,
            done,
        );
        let mut index = SearchIndex::new();
        for batch in receiver.iter() {
            index.extend(batch);
        }
        println!("indexed {} files", index.len());
        let mut typed = String::new();
        let mut total = Duration::ZERO;
        for step in "srcmainrs\u{8}\u{8}ts".chars() {
            if step == '\u{8}' {
                typed.pop();
            } else {
                typed.push(step);
            }
            let started = Instant::now();
            let results = index.search(&typed, &Query::parse(&typed), MAX_RESULTS, false);
            let took = started.elapsed();
            total += took;
            println!(
                "{typed:>10}  {:>8} matches  {:>7.1} ms",
                results.matched,
                took.as_secs_f64() * 1000.0
            );
        }
        println!("total {:.1} ms", total.as_secs_f64() * 1000.0);
    }

    #[test]
    fn file_entry_splits_name_and_dir() {
        let e = entry("src/über/main.rs");
        assert_eq!(e.name(), "main.rs");
        assert_eq!(e.dir(), "src/über");
        assert_eq!(e.name_char, "src/über/".chars().count());
        assert_eq!(e.depth, 3);
        let top = entry("Cargo.toml");
        assert_eq!(top.dir(), "");
        assert_eq!(top.name_char, 0);
    }

    #[test]
    fn parses_term_kinds() {
        let q = Query::parse("foo 'bar ^baz qux$ ^exact$ !neg !^np");
        let kinds: Vec<_> = q
            .terms
            .iter()
            .map(|t| (t.text.as_str(), t.kind, t.negate))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("foo", TermKind::Fuzzy, false),
                ("bar", TermKind::Exact, false),
                ("baz", TermKind::Prefix, false),
                ("qux", TermKind::Suffix, false),
                ("exact", TermKind::Equal, false),
                ("neg", TermKind::Exact, true),
                ("np", TermKind::Prefix, true),
            ]
        );
    }

    #[test]
    fn bare_operators_are_ignored() {
        assert!(Query::parse("! ' ^ $  ").is_empty());
    }

    #[test]
    fn smart_case() {
        let q = Query::parse("readme README");
        assert!(!q.terms[0].case_sensitive);
        assert!(q.terms[1].case_sensitive);

        let mut index = index_of(&["README.md", "readme.txt"]);
        assert_eq!(search(&mut index, "'readme").len(), 2);
        assert_eq!(search(&mut index, "'README"), vec!["README.md"]);
        assert_eq!(search(&mut index, "README").len(), 1);
    }

    #[test]
    fn terms_are_anded_and_negation_excludes() {
        let mut index = index_of(&[
            "src/main.rs",
            "src/lib.rs",
            "tests/main_test.rs",
            "docs/main.md",
        ]);
        let mut results = search(&mut index, "main .rs$");
        results.sort();
        assert_eq!(results, vec!["src/main.rs", "tests/main_test.rs"]);
        assert_eq!(search(&mut index, "main .rs$ !test"), vec!["src/main.rs"]);
        assert_eq!(search(&mut index, "^src lib"), vec!["src/lib.rs"]);
        assert_eq!(search(&mut index, "^main.md$"), vec!["docs/main.md"]);
    }

    #[test]
    fn file_name_matches_rank_above_directory_matches() {
        let mut index = index_of(&["config/zzz.txt", "src/config.rs"]);
        assert_eq!(search(&mut index, "config")[0], "src/config.rs");
    }

    #[test]
    fn shorter_paths_win_ties() {
        let mut index = index_of(&["a/b/c/notes.md", "notes.md"]);
        assert_eq!(search(&mut index, "'notes")[0], "notes.md");
    }

    #[test]
    fn narrowing_finds_matches_beyond_the_result_limit() {
        // More matches for "a" than MAX_RESULTS, with the only "ab" match
        // ranked last for "a".
        let mut paths: Vec<String> = (0..MAX_RESULTS + 500).map(|i| format!("a{i}")).collect();
        paths.push("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz/x_a_y_b".to_string());
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let mut index = index_of(&refs);

        let first = Query::parse("a");
        assert_eq!(
            index.search("a", &first, MAX_RESULTS, false).matched,
            refs.len()
        );
        let narrowed = search(&mut index, "ab");
        assert_eq!(
            narrowed,
            vec!["zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz/x_a_y_b"]
        );
    }

    #[test]
    fn narrowing_includes_entries_indexed_later() {
        let mut index = index_of(&["one.rs"]);
        assert_eq!(search(&mut index, "rs").len(), 1);
        index.extend(vec![entry("two.rs")]);
        assert_eq!(search(&mut index, "rs").len(), 2);
        assert_eq!(search(&mut index, "rs ").len(), 2);
    }

    #[test]
    fn live_pages_grow_to_the_same_final_ranking_as_a_fresh_search() {
        let files: Vec<_> = (0..SEARCH_CHUNK + 400)
            .map(|n| entry(&format!("tree/file{n:05}.rs")))
            .collect();
        let mut growing = SearchIndex::new();
        for raw in ["", "fi", "file", "'file", "!", "!123", "rs$"] {
            let query = Query::parse(raw);
            growing.entries.clear();
            growing.cache = None;
            for chunk in files.chunks(750) {
                growing.extend(chunk.to_vec());
                let live = growing.search(raw, &query, LIVE_RESULTS, false);
                assert!(live.items.len() <= LIVE_RESULTS);
            }
            growing.extend(vec![entry("file.rs")]);
            let actual = growing.search(raw, &query, MAX_RESULTS, false);
            let mut fresh = SearchIndex::new();
            fresh.extend(growing.entries.clone());
            let expected = fresh.search(raw, &query, MAX_RESULTS, false);
            assert_eq!(actual.matched, expected.matched, "{raw}");
            assert_eq!(actual.items, expected.items, "{raw}");
        }
    }

    #[test]
    fn replacing_a_query_interrupts_scoring_before_the_last_chunk() {
        let mut index = SearchIndex::new();
        index.extend(vec![entry("one"); SEARCH_CHUNK + 1]);
        index.extend(vec![entry("other")]);
        let stop = std::cell::Cell::new(false);
        let result = index.search_progressive(
            "o",
            &Query::parse("o"),
            MAX_RESULTS,
            false,
            || stop.get(),
            |_, page| {
                assert_eq!(page.matched, SEARCH_CHUNK);
                assert_eq!(page.items.len(), LIVE_RESULTS);
                stop.set(true);
                true
            },
        );
        assert!(stop.get() && result.is_none());
        assert_eq!(search(&mut index, "other"), ["other"]);
    }

    #[test]
    fn queries_while_the_walker_is_open_include_late_files_and_folders() {
        let (feed, walk) = bounded(4);
        let (query, requests) = unbounded();
        let (output, updates) = bounded(4);
        spawn_searcher(
            PathBuf::from("/root"),
            Sources {
                walk,
                remembered: None,
                save_to: None,
            },
            requests,
            output,
            Arc::new(AtomicU64::new(0)),
        );
        let next = |mode, text: &str, name: &str, done| loop {
            let frame = updates.recv_timeout(Duration::from_secs(5)).unwrap();
            if frame.mode == mode
                && frame.query == text
                && !frame.busy
                && frame.indexing_done == done
                && frame.rows.first().is_some_and(|r| r.entry.rel == name)
            {
                return;
            }
        };
        feed.send(vec![entry("first")]).unwrap();
        next(SearchMode::Files, "", "first", false);
        query
            .send((
                0,
                SearchRequest::Query {
                    text: "late".into(),
                    mode: SearchMode::Files,
                },
            ))
            .unwrap();
        feed.send(vec![entry("late.txt")]).unwrap();
        next(SearchMode::Files, "late", "late.txt", false);
        query
            .send((
                0,
                SearchRequest::Query {
                    text: "late".into(),
                    mode: SearchMode::Folders,
                },
            ))
            .unwrap();
        feed.send(vec![FileEntry::folder(
            "/root/late".into(),
            Path::new("/root"),
        )])
        .unwrap();
        next(SearchMode::Folders, "late", "late", false);
        drop(feed);
        next(SearchMode::Folders, "late", "late", true);
    }

    #[test]
    fn negation_and_anchors_force_full_rescan() {
        assert!(can_narrow("ma", "mai"));
        assert!(can_narrow("main", "main rs"));
        assert!(can_narrow("!x", "!x"));
        assert!(!can_narrow("!x", "!xy"));
        assert!(!can_narrow("rs", "rs$"));
        assert!(!can_narrow("", "a"));
        assert!(!can_narrow("ab", "a"));

        let mut index = index_of(&["x.rs", "xy.rs", "z.rs"]);
        assert_eq!(search(&mut index, "!x").len(), 1);
        assert_eq!(search(&mut index, "!xy").len(), 2);
    }

    #[test]
    fn empty_query_lists_shallow_paths_first() {
        let mut index = index_of(&["b/deep.rs", "z.rs", "a/b/c.rs", "a.rs"]);
        assert_eq!(
            search(&mut index, ""),
            vec!["a.rs", "z.rs", "b/deep.rs", "a/b/c.rs"]
        );
        assert_eq!(index.search("", &Query::default(), 2, false).matched, 4);
        assert_eq!(index.search("", &Query::default(), 2, false).items.len(), 2);
    }

    #[test]
    fn highlight_positions_prefer_the_file_name() {
        let matcher = &mut Matcher::new(match_config());
        let e = entry("main/src/main.rs");
        let positions = Query::parse("main").positions(&e, matcher);
        assert_eq!(positions, (9..13).collect::<Vec<_>>());
        let positions = Query::parse("'src").positions(&e, matcher);
        assert_eq!(positions, (5..8).collect::<Vec<_>>());
        let positions = Query::parse(".rs$").positions(&e, matcher);
        assert_eq!(positions, (13..16).collect::<Vec<_>>());
        assert!(Query::parse("!main").positions(&e, matcher).is_empty());
    }

    #[test]
    fn highlight_runs_groups_consecutive_chars() {
        let out = highlight_runs(
            "main.rs",
            10,
            &[10, 11, 15],
            |s| s.to_string(),
            |s| format!("[{s}]"),
        );
        assert_eq!(out, "[ma]in.[r]s");
        let out = highlight_runs("über", 0, &[0], |s| s.to_string(), |s| format!("[{s}]"));
        assert_eq!(out, "[ü]ber");
    }

    #[test]
    fn line_editor_is_char_safe() {
        let mut editor = LineEditor::default();
        for c in "héllo 🦀".chars() {
            editor.insert(c);
        }
        assert_eq!(editor.text, "héllo 🦀");
        assert_eq!(editor.cursor, 7);
        assert!(editor.backspace());
        assert_eq!(editor.text, "héllo ");
        editor.cursor = 2;
        assert!(editor.backspace());
        assert_eq!(editor.text, "hllo ");
        editor.insert('é');
        assert_eq!(editor.text, "héllo ");
        assert_eq!(editor.before_cursor(), "hé");
        assert!(editor.delete());
        assert_eq!(editor.text, "hélo ");
    }

    #[test]
    fn line_editor_delete_word() {
        let mut editor = LineEditor::with_text("src/ünï  main".to_string());
        assert!(editor.delete_word());
        assert_eq!(editor.text, "src/ünï  ");
        assert!(editor.delete_word());
        assert_eq!(editor.text, "");
        assert!(!editor.delete_word());
    }

    #[test]
    fn line_editor_keys() {
        let key = |code, modifiers| KeyEvent::new(code, modifiers);
        let mut editor = LineEditor::with_text("ab".to_string());
        assert_eq!(
            editor.handle_key(&key(KeyCode::Home, KeyModifiers::NONE)),
            Some(false)
        );
        assert_eq!(
            editor.handle_key(&key(KeyCode::Char('X'), KeyModifiers::SHIFT)),
            Some(true)
        );
        assert_eq!(editor.text, "Xab");
        assert_eq!(
            editor.handle_key(&key(KeyCode::Char('e'), KeyModifiers::CONTROL)),
            None
        );
        assert_eq!(
            editor.handle_key(&key(KeyCode::End, KeyModifiers::NONE)),
            Some(false)
        );
        assert_eq!(editor.cursor, 3);
    }

    #[test]
    fn result_list_keeps_selection_when_results_grow() {
        let entries = |names: &[&str]| {
            names
                .iter()
                .map(|name| Row {
                    entry: entry(name),
                    hit: None,
                })
                .collect::<Vec<_>>()
        };
        let selected = |list: &ResultList| list.selected_entry().map(|entry| entry.rel.clone());
        let mut list = ResultList::default();
        list.set_height(2);
        list.set(entries(&["a", "b", "c"]), 3, true);
        list.move_by(2);
        assert_eq!(selected(&list).as_deref(), Some("c"));
        assert_eq!(list.offset, 1);
        list.set(entries(&["z", "a", "b", "c"]), 4, false);
        assert_eq!(selected(&list).as_deref(), Some("c"));
        list.set(entries(&["q"]), 1, true);
        assert_eq!(list.selected, 0);
        assert_eq!(list.offset, 0);
        list.move_by(-5);
        assert_eq!(list.selected, 0);
    }

    /// Indexes `root` like the finder does and runs one query in `mode`.
    fn search_tree(root: &Path, text: &str, mode: SearchMode) -> SearchUpdate {
        let (sender, batches) = bounded(16);
        spawn_indexer(
            root.to_path_buf(),
            false,
            Arc::new(IgnoreRules::new(&[])),
            sender,
            Arc::new(AtomicUsize::new(0)),
            Arc::new(AtomicBool::new(false)),
        );
        let (requests, request_receiver) = unbounded();
        let (update_sender, updates) = unbounded();
        spawn_searcher(
            root.to_path_buf(),
            Sources {
                walk: batches,
                remembered: None,
                save_to: None,
            },
            request_receiver,
            update_sender,
            Arc::new(AtomicU64::new(0)),
        );
        requests
            .send((
                0,
                SearchRequest::Query {
                    text: text.into(),
                    mode,
                },
            ))
            .unwrap();
        let update = updates
            .iter()
            .find(|update| update.query == text && update.indexing_done && !update.busy)
            .unwrap();
        drop(requests);
        update
    }

    #[test]
    fn folder_and_text_modes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("src/lister")).unwrap();
        std::fs::write(
            root.join("src/lister/fuzzy.rs"),
            "fn search() {}\n// TODO later\n",
        )
        .unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(root.join("notes.txt"), "nothing\nTODO: write docs\n").unwrap();

        let folders = search_tree(root, "lister", SearchMode::Folders);
        let names: Vec<_> = folders
            .rows
            .iter()
            .map(|row| row.entry.name().to_string())
            .collect();
        assert_eq!(names, vec!["lister"]);
        assert!(folders.rows.iter().all(|row| row.entry.folder));

        let files = search_tree(root, "lister", SearchMode::Files);
        assert!(files.rows.iter().all(|row| !row.entry.folder));
        assert_eq!(files.rows[0].entry.name(), "fuzzy.rs");

        let text = search_tree(root, "todo", SearchMode::Text);
        let mut found: Vec<_> = text
            .rows
            .iter()
            .map(|row| (row.entry.name().to_string(), row.hit.as_ref().unwrap().line))
            .collect();
        found.sort();
        assert_eq!(
            found,
            vec![("fuzzy.rs".to_string(), 2), ("notes.txt".to_string(), 2)]
        );

        // One character is not enough to search file contents.
        assert!(search_tree(root, "t", SearchMode::Text).rows.is_empty());
    }

    /// `LLA_FUZZY_BENCH=~ cargo test --release remembered_index_speed -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn remembered_index_speed() {
        let root = PathBuf::from(std::env::var("LLA_FUZZY_BENCH").unwrap());
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("bench.idx");
        let first_results = |remembered: bool| {
            let started = Instant::now();
            let (sender, walk) = bounded(256);
            spawn_indexer(
                root.clone(),
                true,
                Arc::new(IgnoreRules::new(&[])),
                sender,
                Arc::new(AtomicUsize::new(0)),
                Arc::new(AtomicBool::new(false)),
            );
            let (requests, request_receiver) = unbounded();
            let (update_sender, updates) = unbounded();
            spawn_searcher(
                root.clone(),
                Sources {
                    walk,
                    remembered: remembered
                        .then(|| spawn_remembered(root.clone(), cache.clone(), None)),
                    save_to: Some(cache.clone()),
                },
                request_receiver,
                update_sender,
                Arc::new(AtomicU64::new(0)),
            );
            requests
                .send((
                    0,
                    SearchRequest::Query {
                        text: "main.rs".into(),
                        mode: SearchMode::Files,
                    },
                ))
                .unwrap();
            let mut first = None;
            let mut most = None;
            let mut total = 0;
            for update in updates.iter() {
                if update.query == "main.rs" && first.is_none() && update.total > 100_000 {
                    first = Some(started.elapsed());
                }
                if most.is_none() && update.total > 2_400_000 {
                    most = Some(started.elapsed());
                    println!("  2.4M+ searchable after {most:?}");
                }
                total = update.total;
                if update.indexing_done {
                    break;
                }
            }
            (first, started.elapsed(), total)
        };
        let (first, all, total) = first_results(false);
        println!("cold: {total} entries, 100k+ searchable after {first:?}, walk done {all:?}");
        let deadline = Instant::now() + Duration::from_secs(60);
        while !cache.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(500));
        println!(
            "cache file: {:.1} MB",
            std::fs::metadata(&cache).unwrap().len() as f64 / 1e6
        );
        let started = Instant::now();
        let mut loaded = 0;
        index_cache::load(&cache, |batch| {
            loaded += batch.len();
            true
        })
        .unwrap();
        println!("load alone: {loaded} entries in {:?}", started.elapsed());
        let (first, all, total) = first_results(true);
        println!("warm: {total} entries, 100k+ searchable after {first:?}, walk done {all:?}");
    }

    #[test]
    fn remembered_index_answers_first_then_the_walk_replaces_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("tree");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("kept.txt"), "").unwrap();
        let cache = dir.path().join("cache.idx");
        index_cache::save(
            &cache,
            vec![("kept.txt".into(), false), ("deleted.txt".into(), false)],
        )
        .unwrap();

        let (walk_sender, walk) = bounded(4);
        let (requests, request_receiver) = unbounded();
        let (update_sender, updates) = unbounded();
        spawn_searcher(
            root.clone(),
            Sources {
                walk,
                remembered: Some(spawn_remembered(root.clone(), cache.clone(), None)),
                save_to: Some(cache.clone()),
            },
            request_receiver,
            update_sender,
            Arc::new(AtomicU64::new(0)),
        );
        let names = |update: &SearchUpdate| {
            let mut names: Vec<_> = update
                .rows
                .iter()
                .map(|row| row.entry.rel.clone())
                .collect();
            names.sort();
            names
        };
        // Before the walk has sent anything, the remembered files are there.
        let early = updates.iter().find(|update| update.total == 2).unwrap();
        assert!(!early.indexing_done);
        assert_eq!(names(&early), vec!["deleted.txt", "kept.txt"]);

        walk_sender
            .send(vec![FileEntry::new(root.join("kept.txt"), &root)])
            .unwrap();
        drop(walk_sender);
        let done = updates.iter().find(|update| update.indexing_done).unwrap();
        assert_eq!(names(&done), vec!["kept.txt"]);
        drop(requests);

        // The cache is rewritten from the walk.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let mut saved = Vec::new();
            let _ = index_cache::load(&cache, |batch| {
                saved.extend(batch);
                true
            });
            if saved == vec![("kept.txt".to_string(), false)] {
                break;
            }
            assert!(Instant::now() < deadline, "cache not rewritten: {saved:?}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn editors_get_the_line_in_their_own_syntax() {
        let path = Path::new("src/main.rs");
        let args = |program: &str| {
            editor_line_args(program, path, 42)
                .into_iter()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(args("nvim"), vec!["+42", "src/main.rs"]);
        assert_eq!(args("/usr/local/bin/code"), vec!["-g", "src/main.rs:42"]);
        assert_eq!(args("hx"), vec!["src/main.rs:42"]);
        assert_eq!(args("notepad"), vec!["src/main.rs"]);
    }

    #[test]
    fn searches_run_on_their_own_thread() {
        let (batch_sender, batches) = bounded(4);
        let (requests, request_receiver) = unbounded();
        let (update_sender, updates) = unbounded();
        spawn_searcher(
            PathBuf::from("/root"),
            Sources {
                walk: batches,
                remembered: None,
                save_to: None,
            },
            request_receiver,
            update_sender,
            Arc::new(AtomicU64::new(0)),
        );
        batch_sender
            .send(vec![entry("src/main.rs"), entry("README.md")])
            .unwrap();
        drop(batch_sender);
        requests
            .send((
                0,
                SearchRequest::Query {
                    text: "main".into(),
                    mode: SearchMode::Files,
                },
            ))
            .unwrap();
        let update = updates
            .iter()
            .find(|update| update.query == "main" && update.indexing_done)
            .unwrap();
        assert_eq!(update.total, 2);
        assert_eq!(update.rows.len(), 1);
        assert_eq!(update.rows[0].entry.rel, "src/main.rs");
    }

    #[test]
    fn ignore_rules_match_relative_paths() {
        let rules = IgnoreRules::new(&[
            "node_modules".to_string(),
            "glob:*.min.js".to_string(),
            "regex:\\.pyc$".to_string(),
            String::new(),
            "regex:(".to_string(),
        ]);
        assert!(rules.matches("web/node_modules/x.js"));
        assert!(rules.matches("dist/app.min.js"));
        assert!(rules.matches("pkg/mod.pyc"));
        assert!(!rules.matches("src/main.rs"));
        assert!(rules.prunes_dir("web/node_modules"));
        assert!(!rules.prunes_dir("dist"));
    }

    #[test]
    fn visible_row_metadata_respects_width_and_refreshes_file_kind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("item");
        std::fs::write(&path, b"test").unwrap();
        assert_eq!(entry_meta(&path, 69), (FileKind::File, String::new()));
        let (kind, details) = entry_meta(&path, 70);
        assert_eq!(kind, FileKind::File);
        assert!(!details.is_empty());
        assert!(entry_meta(&path, 100).1.ends_with(&details));

        std::fs::remove_file(&path).unwrap();
        assert_eq!(entry_meta(&path, 100), (FileKind::File, String::new()));
        std::fs::create_dir(&path).unwrap();
        assert_eq!(entry_meta(&path, 100).0, FileKind::Directory);
    }

    #[cfg(unix)]
    #[test]
    fn visible_symlink_keeps_link_style_and_target_details() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let link = dir.path().join("link");
        std::fs::write(&target, b"test").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let details = entry_meta(&target, 100).1;
        assert!(!details.is_empty());
        assert_eq!(entry_meta(&link, 100), (FileKind::Symlink, details));
        std::fs::remove_file(&target).unwrap();
        assert_eq!(entry_meta(&link, 100), (FileKind::Symlink, String::new()));
    }

    #[test]
    fn fit_pads_and_truncates_to_the_exact_width() {
        assert_eq!(fit("abc", 5), "abc  ");
        assert_eq!(fit("abcdef", 6), "abcdef");
        assert_eq!(fit("abcdefg", 6), "abcde…");
        assert_eq!(console::measure_text_width(&fit("über🦀", 4)), 4);
    }

    #[test]
    fn ignore_rules_skip_whole_components() {
        let rules = IgnoreRules::new(&[".git".to_string(), "target".to_string()]);
        assert!(rules.matches(".git/HEAD"));
        assert!(rules.matches("crate/target/debug/x"));
        assert!(!rules.matches(".github/workflows/ci.yml"));
        assert!(!rules.matches("src/targets.rs"));
    }

    #[test]
    fn rename_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, "a").unwrap();
        std::fs::write(dir.path().join("b.txt"), "b").unwrap();
        assert_eq!(
            rename_file(&a, "b.txt").unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(rename_file(&a, "sub/c.txt").is_err());
        let renamed = rename_file(&a, "c.txt").unwrap();
        assert_eq!(std::fs::read_to_string(renamed).unwrap(), "a");
    }

    #[test]
    fn renaming_folder_remaps_only_descendants_and_rechecks_scope() {
        let root = PathBuf::from("/root");
        let mut searcher = Searcher::new(root.clone(), Arc::new(AtomicU64::default()));
        searcher.add(vec![
            FileEntry::folder(root.join("src"), &root),
            FileEntry::folder(root.join("src/lib"), &root),
            entry("src/lib/t.rs"),
            entry("src/omit"),
            entry("src2/lib/t.rs"),
        ]);
        searcher.apply(SearchRequest::Rename {
            old: root.join("src"),
            new: root.join("new"),
            selection: Some(Arc::new(|p, _| !p.ends_with("new/omit"))),
        });
        let entries = &searcher.index.entries;
        assert_eq!(entries.len(), 4);
        assert!(entries[0].folder && entries[1].folder);
        assert_eq!(entries[2].path, root.join("new/lib/t.rs"));
        assert_eq!(entries[3].path, root.join("src2/lib/t.rs"));
    }

    #[test]
    fn both_sources_obey_scope_before_results() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("tree");
        std::fs::create_dir(&root).unwrap();
        for name in ["private", "allowed"] {
            std::fs::write(root.join(name), "").unwrap();
        }
        let cache = d.path().join("cache");
        index_cache::save(
            &cache,
            vec![
                ("private".into(), false),
                ("allowed".into(), false),
                ("../outside".into(), false),
            ],
        )
        .unwrap();
        let allow: Selection = Arc::new(|p, _| !p.ends_with("private"));
        let saved = spawn_remembered(root.clone(), cache, Some(allow.clone()));
        let (tx, fresh) = unbounded();
        spawn_indexer(
            root,
            false,
            Arc::new(IgnoreRules(vec![], Some(allow))),
            tx,
            Arc::new(AtomicUsize::default()),
            Arc::new(AtomicBool::default()),
        );
        for source in [saved, fresh] {
            let names: Vec<_> = source.iter().flatten().map(|entry| entry.rel).collect();
            assert_eq!(names, ["allowed"]);
        }
    }

    #[test]
    fn text_discloses_skips_and_expansion_restarts_at_first_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        std::fs::write(root.join("data"), "match\n".repeat(30)).unwrap();
        std::fs::write(root.join("binary"), b"match\0").unwrap();
        std::fs::File::create(root.join("large"))
            .unwrap()
            .set_len(8 * 1024 * 1024 + 1)
            .unwrap();
        let mut worker = Searcher::new(root.to_path_buf(), Arc::new(AtomicU64::default()));
        worker.add(
            ["data", "binary", "large"]
                .into_iter()
                .map(|p| FileEntry::new(root.join(p), root))
                .collect(),
        );
        worker.apply(SearchRequest::Query {
            text: "match".into(),
            mode: SearchMode::Text,
        });
        let (tx, rx) = unbounded();
        worker.update(&tx);
        let first = rx.recv().unwrap();
        assert_eq!(first.rows.len(), 20);
        assert_eq!(first.text_stats.skipped, 2);
        assert_eq!(first.text_stats.capped, 1);
        worker.apply(SearchRequest::Expand);
        worker.update(&tx);
        let next = rx.recv().unwrap();
        assert_eq!(next.text_stats.capped, 0);
        assert_eq!(next.rows.len(), 30);
        assert_eq!(next.text_stats.limit, 4000);
    }

    #[test]
    fn terminal_controls_are_escaped_without_changing_picked_path() {
        let e = entry("src/a\x1b[2J\t.rs");
        assert_eq!(e.path.file_name().unwrap(), "a\x1b[2J\t.rs");
        assert!(!e.name().chars().any(char::is_control));
    }

    #[test]
    fn patch_preview_respects_filter_for_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("file.txt");
        std::fs::write(&path, "private").unwrap();
        let (tx, rx) = unbounded();
        let mut app = App::new(
            false,
            SearchMode::Files,
            unbounded().0,
            Arc::new(AtomicU64::default()),
            tx,
        );
        app.selection = Some(Arc::new(|_, _| false));
        app.patch = Some(Arc::new(|_| ("patch".into(), Some(1))));
        app.results.set(
            vec![Row {
                entry: FileEntry::new(path.clone(), root.path()),
                hit: None,
            }],
            1,
            true,
        );
        assert!(app.preview_lines(20, 60).is_empty());
        assert!(rx.is_empty());
        assert!(app.accept().is_empty());
        std::fs::remove_file(&path).unwrap();
        app.preview_lines(20, 60);
        assert_eq!(rx.try_recv().unwrap().path, path);
        assert!(app.accept().is_empty());
    }
}
