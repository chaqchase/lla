//! Interactive view for `lla scan`.

use super::clean::{self, Method, Target};
use super::disk::{self, Volume};
use super::dupes::Duplicates;
use super::format;
use super::model::{self, culprit, Report, Scan};
use super::rules::{artifact_info, Category, Rules, Safety};
use super::walk::Node;
use super::{category_tone, dupe_progress, now, unreadable_hint, DupeJob, Job, RootPhase};
use crate::error::Result;
use crate::theme::palette::{self, Palette as ThemePalette, Tone};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::{cursor, execute, terminal};
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};
use ratatui::{Frame, Terminal};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const MAP_ROWS: usize = 3;

type Rgb = (u8, u8, u8);

fn ui() -> &'static ThemePalette {
    palette::current()
}

fn safety_tone(safety: Safety) -> Tone {
    match safety {
        Safety::Safe => ui().success,
        Safety::Review => ui().warning,
        Safety::Keep => ui().muted,
    }
}

#[derive(Clone, Copy)]
struct Palette {
    truecolor: bool,
    mono: bool,
}

impl Palette {
    fn detect() -> Self {
        let mono = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
        let colorterm = std::env::var("COLORTERM").unwrap_or_default();
        let program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        let truecolor = colorterm.contains("truecolor")
            || colorterm.contains("24bit")
            || std::env::var_os("WT_SESSION").is_some()
            || matches!(
                program.as_str(),
                "iTerm.app" | "WezTerm" | "ghostty" | "vscode" | "Hyper" | "rio" | "Tabby"
            );
        Self { truecolor, mono }
    }

    /// Named theme colors stay palette indexes so the terminal's own
    /// palette applies; everything else is RGB, or the nearest of 256 colors.
    fn color(&self, tone: Tone) -> Color {
        if self.mono {
            Color::Reset
        } else if let Some(index) = tone.ansi {
            Color::Indexed(index)
        } else if self.truecolor {
            Color::Rgb(tone.rgb.0, tone.rgb.1, tone.rgb.2)
        } else {
            Color::Indexed(ansi256(tone.rgb))
        }
    }

    fn fg(&self, tone: Tone) -> Style {
        Style::default().fg(self.color(tone))
    }

    fn dim(&self) -> Style {
        if self.mono {
            Style::default().add_modifier(Modifier::DIM)
        } else {
            self.fg(ui().muted)
        }
    }
}

fn ansi256((r, g, b): Rgb) -> u8 {
    if r == g && g == b {
        return match r {
            0..=7 => 16,
            249..=255 => 231,
            _ => 232 + ((u16::from(r) - 8) * 24 / 241) as u8,
        };
    }
    let level = |v: u8| ((u16::from(v) * 5 + 127) / 255) as u8;
    16 + 36 * level(r) + 6 * level(g) + level(b)
}

fn shade(tone: Tone, factor: f32) -> Tone {
    tone.shade(factor)
}

/// Deterministic per-cell noise so the disk map has some texture.
fn noise(x: usize, y: usize) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393) ^ (y as u32).wrapping_mul(668_265_263);
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    (h & 0xffff) as f32 / 65_535.0
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Categories,
    Items,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Size,
    Age,
    Name,
}

impl Sort {
    fn next(self) -> Self {
        match self {
            Sort::Size => Sort::Age,
            Sort::Age => Sort::Name,
            Sort::Name => Sort::Size,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Sort::Size => "size",
            Sort::Age => "oldest first",
            Sort::Name => "name",
        }
    }
}

#[derive(Clone)]
struct Browse {
    path: PathBuf,
    /// The item this drill-down started from.
    base: PathBuf,
    safety: Safety,
    reason: &'static str,
    permanent: bool,
    sel: usize,
    offset: usize,
}

#[derive(Clone)]
struct Row {
    name: String,
    location: String,
    path: Option<PathBuf>,
    size: u64,
    files: u64,
    newest: i64,
    dir: bool,
    safety: Safety,
    reason: &'static str,
    permanent: bool,
    protected: bool,
    loose: bool,
    kind: Kind,
}

#[derive(Clone, PartialEq, Eq)]
enum Kind {
    Item,
    /// A set of identical files, keyed by its first copy.
    Group {
        key: PathBuf,
        open: bool,
    },
    Copy,
}

impl Row {
    fn markable(&self) -> bool {
        self.path.is_some() && !self.loose && !self.protected
    }
}

#[derive(Clone, Copy)]
struct Mark {
    size: u64,
    permanent: bool,
}

enum Modal {
    Confirm {
        method: Method,
        targets: Vec<Target>,
    },
    Help,
}

#[derive(Clone, Copy)]
enum Notice {
    Good,
    Warn,
    Info,
}

struct Toast {
    text: String,
    tone: Notice,
    at: Instant,
}

struct App {
    rules: Rules,
    targets: Vec<PathBuf>,
    custom: bool,
    job: Option<Job>,
    scan: Option<Scan>,
    report: Option<Report>,
    volume: Option<Volume>,
    order: Vec<Category>,
    cat: usize,
    focus: Focus,
    sel: usize,
    offset: usize,
    browse: Vec<Browse>,
    rows: Vec<Row>,
    marks: BTreeMap<PathBuf, Mark>,
    filter: bool,
    sort: Sort,
    modal: Option<Modal>,
    confirm_y: usize,
    confirm_x: usize,
    too_small: bool,
    quarantine: bool,
    history: Option<PathBuf>,
    toast: Option<Toast>,
    tick: u64,
    done_tick: u64,
    pal: Palette,
    quit: bool,
    /// Rows that fit in the list, updated on every draw.
    page: usize,
    /// Whether to look for duplicates, shown as an entry after the categories.
    duplicates: bool,
    dupe_job: Option<DupeJob>,
    dupes: Option<Duplicates>,
    expanded: BTreeSet<PathBuf>,
}

struct Guard;

impl Guard {
    fn enter() -> io::Result<Self> {
        terminal::enable_raw_mode()?;
        if let Err(error) = execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide) {
            let _ = terminal::disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

fn restore_terminal() {
    let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
    let _ = terminal::disable_raw_mode();
}

impl Drop for Guard {
    fn drop(&mut self) {
        restore_terminal();
    }
}

pub fn run(
    rules: Rules,
    targets: Vec<PathBuf>,
    custom: bool,
    duplicates: bool,
    quarantine: bool,
) -> Result<()> {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));

    let guard = Guard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let job = Job::start(targets.clone(), custom, duplicates.then(|| rules.clone()));
    let mut app = App::new(rules, targets, custom, Some(job), Palette::detect());
    app.duplicates = duplicates;
    app.quarantine = quarantine;
    let result = app.event_loop(&mut terminal);
    if let Some(job) = &app.job {
        job.cancel();
    }
    if let Some(job) = &app.dupe_job {
        job.cancel();
    }
    drop(terminal);
    drop(guard);
    result
}

impl App {
    fn new(
        rules: Rules,
        targets: Vec<PathBuf>,
        custom: bool,
        job: Option<Job>,
        pal: Palette,
    ) -> Self {
        let volume = targets.first().and_then(|path| disk::volume(path));
        Self {
            job,
            rules,
            targets,
            custom,
            scan: None,
            report: None,
            volume,
            order: Vec::new(),
            cat: 0,
            focus: Focus::Categories,
            sel: 0,
            offset: 0,
            browse: Vec::new(),
            rows: Vec::new(),
            marks: BTreeMap::new(),
            filter: false,
            sort: Sort::Size,
            modal: None,
            confirm_y: 0,
            confirm_x: 0,
            too_small: false,
            quarantine: false,
            history: super::history::root().ok(),
            toast: None,
            tick: 0,
            done_tick: 0,
            pal,
            quit: false,
            page: 10,
            duplicates: false,
            dupe_job: None,
            dupes: None,
            expanded: BTreeSet::new(),
        }
    }

    fn event_loop(&mut self, terminal: &mut Terminal<CrosstermBackend<io::Stdout>>) -> Result<()> {
        while !self.quit {
            self.poll_job();
            if self
                .toast
                .as_ref()
                .is_some_and(|toast| toast.at.elapsed() > Duration::from_secs(6))
            {
                self.toast = None;
            }
            terminal.draw(|frame| self.draw(frame))?;
            let animating =
                self.job.is_some() || self.dupe_job.is_some() || self.tick < self.done_tick + 30;
            let wait = if animating { 60 } else { 250 };
            if event::poll(Duration::from_millis(wait))? {
                if let Event::Key(key) = event::read()? {
                    if key.kind != KeyEventKind::Release {
                        self.key(key);
                    }
                }
            }
            self.tick += 1;
        }
        Ok(())
    }

    fn poll_job(&mut self) {
        if let Some(scan) = self.job.as_ref().and_then(Job::try_finish) {
            if let Some(mut job) = self.job.take() {
                self.dupe_job = job.take_dupes();
            }
            self.finish(scan);
        }
        if let Some(mut found) = self.dupe_job.as_ref().and_then(DupeJob::try_finish) {
            self.dupe_job = None;
            found.check_presence();
            self.dupes = Some(found);
            if self.in_dupes() {
                self.refresh_rows();
            }
        }
    }

    fn finish(&mut self, scan: Scan) {
        self.volume = scan.volume.clone().or(self.volume.take());
        self.scan = Some(scan);
        self.done_tick = self.tick;
        self.rebuild();
        self.focus = Focus::Categories;
        self.cat = 0;
        self.sel = 0;
        self.offset = 0;
    }

    fn rebuild(&mut self) {
        let Some(scan) = &self.scan else {
            return;
        };
        let report = model::build(scan, &self.rules, now());
        self.order = report.ordered();
        self.report = Some(report);
        self.cat = self.cat.min(self.entries().saturating_sub(1));
        // Drop drill-downs into things that are gone.
        while let Some(top) = self.browse.last() {
            if scan.locate(&top.path).is_some() {
                break;
            }
            self.browse.pop();
        }
        self.refresh_rows();
    }

    fn label(&self, category: Category) -> &'static str {
        self.scan
            .as_ref()
            .map_or(category.label(), |scan| scan.label(category))
    }

    fn category(&self) -> Option<Category> {
        self.order.get(self.cat).copied()
    }

    /// Categories plus the duplicates entry.
    fn entries(&self) -> usize {
        self.order.len() + usize::from(self.duplicates)
    }

    fn in_dupes(&self) -> bool {
        self.duplicates && self.cat == self.order.len() && self.browse.is_empty()
    }

    fn refresh_rows(&mut self) {
        self.rows = match self.browse.last() {
            Some(browse) => self.browse_rows(browse),
            None if self.in_dupes() => self.dupe_rows(),
            None => self.category_rows(),
        };
        let len = self.rows.len();
        let sel = match self.browse.last_mut() {
            Some(browse) => &mut browse.sel,
            None => &mut self.sel,
        };
        *sel = (*sel).min(len.saturating_sub(1));
    }

    fn category_rows(&self) -> Vec<Row> {
        let (Some(report), Some(category)) = (&self.report, self.category()) else {
            return Vec::new();
        };
        let home = self.rules.home.as_deref();
        let items = &report.group(category).items;
        // Only show where things live when they do not all live in the same place.
        let first_parent = items.first().and_then(|item| item.path.parent());
        let one_place = items
            .iter()
            .all(|item| item.loose || item.path.parent() == first_parent);
        let mut rows: Vec<Row> = items
            .iter()
            .filter(|item| !self.filter || item.cleanable())
            .map(|item| {
                let (name, location) = if item.loose {
                    (
                        format!("{} smaller files", format::count(item.files)),
                        format::tilde(&item.path, home),
                    )
                } else {
                    let name = item.label.clone().unwrap_or_else(|| {
                        item.path.file_name().map_or_else(
                            || format::visible(&item.path),
                            |n| format::visible(Path::new(n)),
                        )
                    });
                    let parent = if one_place {
                        String::new()
                    } else {
                        item.path
                            .parent()
                            .map(|p| format::tilde(p, home))
                            .unwrap_or_default()
                    };
                    let slash = item.dir && item.label.is_none();
                    (if slash { format!("{name}/") } else { name }, parent)
                };
                Row {
                    name,
                    location,
                    path: (!item.loose).then(|| item.path.clone()),
                    size: item.size,
                    files: item.files,
                    newest: item.newest,
                    dir: item.dir,
                    safety: item.safety,
                    reason: item.reason,
                    permanent: item.permanent,
                    protected: item.protected,
                    loose: item.loose,
                    kind: Kind::Item,
                }
            })
            .collect();
        self.sort_rows(&mut rows);
        rows
    }

    fn browse_rows(&self, browse: &Browse) -> Vec<Row> {
        let Some(node) = self
            .scan
            .as_ref()
            .and_then(|scan| scan.locate(&browse.path))
        else {
            return Vec::new();
        };
        let mut rows: Vec<Row> = node
            .children
            .iter()
            .map(|child| {
                let path = browse.path.join(&*child.name);
                let (safety, reason) = match (artifact_info(child.tag), self.rules.exact(&path)) {
                    (_, Some(rule)) => (rule.safety, rule.reason),
                    (Some(artifact), None) => (artifact.safety, artifact.reason),
                    (None, None) => (browse.safety, browse.reason),
                };
                let (safety, reason, protected) = self.rules.classify(&path, child, safety, reason);
                let name = format::visible(Path::new(&child.name));
                Row {
                    name: if child.dir { format!("{name}/") } else { name },
                    location: String::new(),
                    protected,
                    path: Some(path),
                    size: child.size,
                    files: child.files,
                    newest: child.newest,
                    dir: child.dir,
                    safety,
                    reason,
                    permanent: browse.permanent,
                    loose: false,
                    kind: Kind::Item,
                }
            })
            .collect();
        if node.small > 0 {
            rows.push(Row {
                name: format!("{} smaller files", format::count(node.small_count)),
                location: String::new(),
                path: None,
                size: node.small,
                files: node.small_count,
                newest: 0,
                dir: false,
                safety: browse.safety,
                reason: browse.reason,
                permanent: browse.permanent,
                protected: true,
                loose: true,
                kind: Kind::Item,
            });
        }
        if self.filter {
            rows.retain(|row| row.markable() && row.safety == Safety::Safe);
        }
        self.sort_rows(&mut rows);
        rows
    }

    /// One row per set of copies, largest waste first, with its copies below
    /// it when open.
    fn dupe_rows(&self) -> Vec<Row> {
        let Some(dupes) = &self.dupes else {
            return Vec::new();
        };
        let home = self.rules.home.as_deref();
        let newest = |path: &Path| {
            self.scan
                .as_ref()
                .and_then(|scan| scan.locate(path))
                .map_or(0, |node| node.newest)
        };
        let mut rows = Vec::new();
        for group in &dupes.groups {
            let key = group.paths[0].clone();
            let open = self.expanded.contains(&key);
            rows.push(Row {
                name: key
                    .file_name()
                    .map_or_else(|| format::visible(&key), |n| format::visible(Path::new(n))),
                location: format!(
                    "{} copies of {}",
                    group.paths.len(),
                    format::size(group.size)
                ),
                path: None,
                size: group.wasted(),
                files: group.paths.len() as u64,
                newest: group
                    .paths
                    .iter()
                    .map(|path| newest(path))
                    .max()
                    .unwrap_or(0),
                dir: false,
                safety: Safety::Review,
                reason: "the same file in more than one place",
                permanent: false,
                protected: false,
                loose: false,
                kind: Kind::Group {
                    key: key.clone(),
                    open,
                },
            });
            if open {
                for copy in &group.paths {
                    rows.push(Row {
                        name: format::tilde(copy, home),
                        location: String::new(),
                        path: Some(copy.clone()),
                        size: group.size,
                        files: 1,
                        newest: newest(copy),
                        dir: false,
                        safety: Safety::Review,
                        reason: "identical copy, lla always keeps one",
                        permanent: false,
                        protected: self.rules.is_protected(copy),
                        loose: false,
                        kind: Kind::Copy,
                    });
                }
            }
        }
        rows
    }

    fn sort_rows(&self, rows: &mut [Row]) {
        match self.sort {
            Sort::Size => rows.sort_by_key(|row| std::cmp::Reverse(row.size)),
            Sort::Age => rows.sort_by(|a, b| {
                let key = |row: &Row| {
                    if row.newest == 0 {
                        i64::MAX
                    } else {
                        row.newest
                    }
                };
                key(a).cmp(&key(b)).then(b.size.cmp(&a.size))
            }),
            Sort::Name => rows.sort_by_key(|a| a.name.to_lowercase()),
        }
    }

    fn selected(&self) -> usize {
        self.browse.last().map_or(self.sel, |browse| browse.sel)
    }

    fn set_selected(&mut self, value: usize) {
        let value = value.min(self.rows.len().saturating_sub(1));
        match self.browse.last_mut() {
            Some(browse) => browse.sel = value,
            None => self.sel = value,
        }
    }

    fn current_row(&self) -> Option<&Row> {
        self.rows.get(self.selected())
    }

    fn toast(&mut self, text: impl Into<String>, tone: Notice) {
        self.toast = Some(Toast {
            text: text.into(),
            tone,
            at: Instant::now(),
        });
    }

    // ── input ────────────────────────────────────────────────────────────

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('c')) {
            self.quit = true;
            return;
        }
        if self.too_small && !matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
            return;
        }
        if let Some(modal) = self.modal.take() {
            match (modal, key.code) {
                (Modal::Confirm { method, targets }, KeyCode::Char('y') | KeyCode::Enter) => {
                    self.clean(method, targets)
                }
                (Modal::Help, KeyCode::Char('?')) => {}
                (Modal::Help, _) => {}
                (modal @ Modal::Confirm { .. }, code)
                    if !matches!(code, KeyCode::Char('n') | KeyCode::Esc | KeyCode::Char('q')) =>
                {
                    let Modal::Confirm { targets, .. } = &modal else {
                        unreachable!()
                    };
                    let last = targets.len().saturating_sub(1);
                    match code {
                        KeyCode::Up | KeyCode::Char('k') => {
                            self.confirm_y = self.confirm_y.saturating_sub(1)
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            self.confirm_y = (self.confirm_y + 1).min(last)
                        }
                        KeyCode::PageDown => self.confirm_y = (self.confirm_y + 8).min(last),
                        KeyCode::PageUp => self.confirm_y = self.confirm_y.saturating_sub(8),
                        KeyCode::Home => self.confirm_y = 0,
                        KeyCode::End => self.confirm_y = last,
                        KeyCode::Left => self.confirm_x = self.confirm_x.saturating_sub(8),
                        KeyCode::Right => {
                            self.confirm_x = (self.confirm_x + 8).min(
                                targets
                                    .iter()
                                    .map(|t| format::visible(&t.path).chars().count())
                                    .max()
                                    .unwrap_or_default(),
                            )
                        }
                        _ => {}
                    }
                    self.modal = Some(modal)
                }
                _ => {}
            }
            return;
        }

        if self.report.is_none() {
            if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc) {
                self.quit = true;
            }
            return;
        }

        match key.code {
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Esc => {
                if self.browse.pop().is_some() {
                    self.refresh_rows();
                } else if self.focus == Focus::Items {
                    self.focus = Focus::Categories;
                } else {
                    self.quit = true;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            KeyCode::PageUp => self.step(-(self.page as isize)),
            KeyCode::PageDown => self.step(self.page as isize),
            KeyCode::Home => self.step(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.step(isize::MAX / 2),
            KeyCode::Tab => self.cycle_category(1),
            KeyCode::BackTab => self.cycle_category(-1),
            KeyCode::Left | KeyCode::Char('h') | KeyCode::Backspace => {
                if self.browse.pop().is_some() {
                    self.refresh_rows();
                } else {
                    self.focus = Focus::Categories;
                }
            }
            KeyCode::Right | KeyCode::Char('l') | KeyCode::Enter => self.open(),
            KeyCode::Char(' ') => self.toggle_mark(),
            KeyCode::Char('a') => self.mark_all(),
            KeyCode::Char('u') => {
                self.marks.clear();
                self.toast("Cleared all marks", Notice::Info);
            }
            KeyCode::Char('d') | KeyCode::Delete => self.ask_clean(if self.quarantine {
                Method::Quarantine
            } else {
                Method::Trash
            }),
            KeyCode::Char('Q') => self.ask_clean(Method::Quarantine),
            KeyCode::Char('D') => self.ask_clean(Method::Delete),
            KeyCode::Char('f') => {
                self.filter = !self.filter;
                self.sel = 0;
                self.offset = 0;
                self.refresh_rows();
            }
            KeyCode::Char('s') => {
                self.sort = self.sort.next();
                self.refresh_rows();
                self.toast(format!("Sorted by {}", self.sort.label()), Notice::Info);
            }
            KeyCode::Char('o') => self.reveal(),
            KeyCode::Char('g') => self.go_to_culprit(),
            KeyCode::Char('r') => self.rescan(),
            _ => {}
        }
    }

    fn step(&mut self, delta: isize) {
        if self.focus == Focus::Categories && self.browse.is_empty() {
            let len = self.entries() as isize;
            if len == 0 {
                return;
            }
            let next = (self.cat as isize + delta).clamp(0, len - 1) as usize;
            if next != self.cat {
                self.cat = next;
                self.sel = 0;
                self.offset = 0;
                self.refresh_rows();
            }
            return;
        }
        let len = self.rows.len() as isize;
        if len == 0 {
            return;
        }
        let next = (self.selected() as isize)
            .saturating_add(delta)
            .clamp(0, len - 1);
        self.set_selected(next as usize);
    }

    fn cycle_category(&mut self, delta: isize) {
        if self.order.is_empty() {
            return;
        }
        let len = self.entries() as isize;
        self.cat = (self.cat as isize + delta).rem_euclid(len) as usize;
        self.browse.clear();
        self.sel = 0;
        self.offset = 0;
        self.refresh_rows();
    }

    fn open(&mut self) {
        if self.focus == Focus::Categories && self.browse.is_empty() {
            if self.category() != Some(Category::System) && !self.rows.is_empty() {
                self.focus = Focus::Items;
            }
            return;
        }
        let Some(row) = self.current_row().cloned() else {
            return;
        };
        if let Kind::Group { key, open } = &row.kind {
            if *open {
                self.expanded.remove(key);
            } else {
                self.expanded.insert(key.clone());
            }
            self.refresh_rows();
            return;
        }
        if !row.dir {
            return;
        }
        let Some(path) = row.path.clone() else {
            return;
        };
        self.push_browse(path, &row);
    }

    fn push_browse(&mut self, path: PathBuf, row: &Row) {
        let base = self
            .browse
            .first()
            .map_or_else(|| path.clone(), |browse| browse.base.clone());
        self.browse.push(Browse {
            path,
            base,
            safety: row.safety,
            reason: row.reason,
            permanent: row.permanent,
            sel: 0,
            offset: 0,
        });
        self.focus = Focus::Items;
        self.refresh_rows();
    }

    fn go_to_culprit(&mut self) {
        let Some(row) = self.current_row().cloned() else {
            return;
        };
        let (Some(path), true) = (row.path.clone(), row.dir) else {
            return;
        };
        let Some(node) = self.scan.as_ref().and_then(|scan| scan.locate(&path)) else {
            return;
        };
        let Some((rel, _)) = culprit(node) else {
            self.toast("No single folder dominates this one", Notice::Info);
            return;
        };
        self.push_browse(path.clone(), &row);
        let mut current = path;
        let parts: Vec<_> = rel.iter().map(|part| part.to_os_string()).collect();
        for (index, part) in parts.iter().enumerate() {
            let target = current.join(part);
            let position = self
                .rows
                .iter()
                .position(|candidate| candidate.path.as_deref() == Some(target.as_path()));
            let Some(position) = position else {
                break;
            };
            self.set_selected(position);
            let last = index + 1 == parts.len();
            let candidate = self.rows[position].clone();
            if last || !candidate.dir {
                break;
            }
            self.push_browse(target.clone(), &candidate);
            current = target;
        }
    }

    fn toggle_mark(&mut self) {
        if self.focus == Focus::Categories && self.browse.is_empty() {
            self.focus = Focus::Items;
            return;
        }
        let Some(row) = self.current_row().cloned() else {
            return;
        };
        if let Kind::Group { open: false, .. } = row.kind {
            self.open();
            return;
        }
        if !row.markable() {
            let why = if matches!(row.kind, Kind::Group { .. }) {
                "Mark the copies you want gone; press ⏎ to hide them"
            } else if row.loose {
                "Loose files can only be removed one by one; press ⏎ on the folder"
            } else {
                "This folder holds things your system expects, so lla will not remove it"
            };
            self.toast(why, Notice::Warn);
            return;
        }
        let path = row.path.clone().unwrap_or_default();
        if self.marks.remove(&path).is_none() {
            let leaves_a_copy = self
                .dupes
                .as_ref()
                .is_none_or(|dupes| dupes.may_mark(&path, |copy| self.marks.contains_key(copy)));
            if !leaves_a_copy {
                self.toast(
                    "That would remove every copy; one always stays",
                    Notice::Warn,
                );
                return;
            }
            self.marks.insert(
                path,
                Mark {
                    size: row.size,
                    permanent: row.permanent,
                },
            );
        }
        self.step(1);
    }

    fn mark_all(&mut self) {
        if self.in_dupes() {
            self.mark_extra_copies();
            return;
        }
        let wanted: Vec<Row> = self
            .rows
            .iter()
            .filter(|row| row.markable() && row.safety == Safety::Safe)
            .cloned()
            .collect();
        if wanted.is_empty() {
            self.toast("Nothing here is safe to mark in bulk", Notice::Info);
            return;
        }
        let all_marked = wanted.iter().all(|row| {
            row.path
                .as_ref()
                .is_some_and(|p| self.marks.contains_key(p))
        });
        for row in &wanted {
            let path = row.path.clone().unwrap_or_default();
            if all_marked {
                self.marks.remove(&path);
            } else {
                self.marks.insert(
                    path,
                    Mark {
                        size: row.size,
                        permanent: row.permanent,
                    },
                );
            }
        }
        if all_marked {
            self.toast("Unmarked them", Notice::Info);
        } else {
            let label = "cleanable";
            let size: u64 = wanted.iter().map(|row| row.size).sum();
            self.toast(
                format!(
                    "Marked {} {label} items, {}",
                    wanted.len(),
                    format::size(size)
                )
                .replace("  ", " "),
                Notice::Info,
            );
        }
        self.focus = Focus::Items;
    }

    /// Marks every copy but the first of each set, or unmarks them all.
    fn mark_extra_copies(&mut self) {
        let Some(dupes) = &self.dupes else {
            return;
        };
        let extras: Vec<(PathBuf, u64)> = dupes
            .groups
            .iter()
            .flat_map(|group| {
                group.paths[1..]
                    .iter()
                    .map(|path| (path.clone(), group.size))
            })
            .filter(|(path, _)| !self.rules.is_protected(path))
            .collect();
        if extras.is_empty() {
            self.toast("No duplicates to mark", Notice::Info);
            return;
        }
        let all_marked = extras.iter().all(|(path, _)| self.marks.contains_key(path));
        let mut marked = 0;
        let mut size = 0;
        for (path, bytes) in &extras {
            if all_marked {
                self.marks.remove(path);
            } else if dupes.may_mark(path, |copy| self.marks.contains_key(copy)) {
                if !self.marks.contains_key(path) {
                    marked += 1;
                    size += bytes;
                }
                self.marks.insert(
                    path.clone(),
                    Mark {
                        size: *bytes,
                        permanent: false,
                    },
                );
            }
        }
        if all_marked {
            self.toast("Unmarked them", Notice::Info);
        } else {
            let copies = if marked == 1 { "copy" } else { "copies" };
            self.toast(
                format!(
                    "Marked {marked} extra {copies}, {}; one of each stays",
                    format::size(size)
                ),
                Notice::Info,
            );
        }
        self.focus = Focus::Items;
    }

    /// Marked paths without the ones already covered by a marked parent.
    fn marked_targets(&self) -> Vec<Target> {
        let mut targets: Vec<Target> = Vec::new();
        for (path, mark) in &self.marks {
            // BTreeMap order puts parents before their children.
            if targets.iter().any(|target| path.starts_with(&target.path)) {
                continue;
            }
            targets.push(Target {
                path: path.clone(),
                size: mark.size,
                permanent: mark.permanent,
            });
        }
        targets
    }

    fn ask_clean(&mut self, method: Method) {
        if self.dupe_job.is_some() || self.dupes.as_ref().is_some_and(|d| d.incomplete) {
            self.toast(
                "Duplicate verification incomplete, wait or rescan before cleaning",
                Notice::Warn,
            );
            return;
        }
        let mut targets = self.marked_targets();
        if targets.is_empty() {
            let Some(row) = self.current_row().cloned() else {
                return;
            };
            if self.focus == Focus::Categories && self.browse.is_empty() {
                self.toast(
                    "Mark items with space first, or move into the list",
                    Notice::Info,
                );
                return;
            }
            if !row.markable() {
                self.toast("lla will not remove this one", Notice::Warn);
                return;
            }
            targets.push(Target {
                path: row.path.clone().unwrap_or_default(),
                size: row.size,
                permanent: row.permanent,
            });
        }
        if let Some(dupes) = &self.dupes {
            let kept = dupes.keep_one(&mut targets);
            if let Some(first) = kept.first() {
                let name = first
                    .file_name()
                    .unwrap_or(first.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                self.toast(format!("Keeping {name} so one copy stays"), Notice::Warn);
            }
            if targets.is_empty() {
                return;
            }
        }
        if method == Method::Quarantine && targets.iter().any(|t| t.permanent) {
            self.toast(
                "Remove items already in Trash from this selection before quarantining",
                Notice::Warn,
            );
            return;
        }
        self.confirm_y = 0;
        self.confirm_x = 0;
        // Category rows exclude separately classified nested artifacts.
        // Removing the parent includes them, so confirm its full measured total.
        if let Some(scan) = &self.scan {
            for target in &mut targets {
                if let Some(node) = scan.locate(&target.path) {
                    target.size = node.size;
                }
            }
        }
        targets.sort_by_key(|target| std::cmp::Reverse(target.size));
        self.modal = Some(Modal::Confirm { method, targets });
    }

    fn clean(&mut self, method: Method, targets: Vec<Target>) {
        let (Some(scan), Some(state)) = (&self.scan, &self.history) else {
            self.toast("Cleanup history unavailable", Notice::Warn);
            return;
        };
        let outcome = clean::clean_checked(
            &targets,
            method,
            &self.rules,
            scan,
            self.dupes.as_ref(),
            state,
        );
        let trash_folder = self.rules.home.as_deref().and_then(clean::trash_folder);
        if let Some(scan) = &mut self.scan {
            for path in &outcome.trashed {
                if let Some(node) = scan.remove(path) {
                    if let Some(folder) = &trash_folder {
                        scan.insert(folder, node);
                    }
                }
            }
            for path in outcome
                .deleted
                .iter()
                .chain(outcome.quarantined.iter().map(|(path, _)| path))
            {
                scan.remove(path);
            }
            if let Some(volume) = self.targets.first().and_then(|path| disk::volume(path)) {
                scan.volume = Some(volume.clone());
                self.volume = Some(volume);
            }
        }
        for path in outcome
            .trashed
            .iter()
            .chain(&outcome.deleted)
            .chain(outcome.quarantined.iter().map(|(path, _)| path))
        {
            self.marks.retain(|p, _| !p.starts_with(path));
        }
        if let Some(dupes) = &mut self.dupes {
            let gone: Vec<PathBuf> = outcome
                .trashed
                .iter()
                .chain(&outcome.deleted)
                .chain(outcome.quarantined.iter().map(|(path, _)| path))
                .cloned()
                .collect();
            dupes.forget(&gone);
        }
        self.rebuild();

        let count = outcome.trashed.len() + outcome.deleted.len() + outcome.quarantined.len();
        let size = format::size(outcome.bytes);
        let mut text = if count == 0 {
            String::new()
        } else if !outcome.quarantined.is_empty() {
            format!("Quarantined {count} ({size}). Restore via lla scan --history.")
        } else if !outcome.trashed.is_empty() && outcome.deleted.is_empty() {
            let place = if cfg!(target_os = "macos") {
                "the Trash"
            } else {
                "the trash"
            };
            format!(
                "Moved {} to {place}, {size}. Empty it to get the space back.",
                plural(count, "item")
            )
        } else {
            format!(
                "{} deleted permanently, {} moved to Trash ({size} total).",
                outcome.deleted.len(),
                outcome.trashed.len()
            )
        };
        let tone = if outcome.failed.is_empty() {
            Notice::Good
        } else {
            let (path, error) = &outcome.failed[0];
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy();
            if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&format!(
                "{} failed: {name}: {error}",
                plural(outcome.failed.len(), "item")
            ));
            Notice::Warn
        };
        self.toast(text, tone);
    }

    fn reveal(&mut self) {
        let Some(path) = self
            .current_row()
            .and_then(|row| row.path.clone())
            .or_else(|| self.browse.last().map(|browse| browse.path.clone()))
        else {
            return;
        };
        if let Err(error) = clean::reveal(&path) {
            self.toast(
                format!("Could not open the file manager: {error}"),
                Notice::Warn,
            );
        }
    }

    fn rescan(&mut self) {
        if self.job.is_some() {
            return;
        }
        if let Some(job) = self.dupe_job.take() {
            job.cancel();
        }
        self.job = Some(Job::start(
            self.targets.clone(),
            self.custom,
            self.duplicates.then(|| self.rules.clone()),
        ));
        self.dupes = None;
        self.expanded.clear();
        self.scan = None;
        self.report = None;
        self.rows.clear();
        self.browse.clear();
        self.marks.clear();
        self.order.clear();
    }

    // ── drawing ──────────────────────────────────────────────────────────

    fn draw(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let inner = Rect {
            x: area.x + 2,
            y: area.y + 1,
            width: area.width.saturating_sub(4),
            height: area.height.saturating_sub(1),
        };
        self.too_small = inner.width < 40 || inner.height < 12;
        if self.too_small {
            frame.render_widget(
                Paragraph::new("Make the window a little bigger").style(self.pal.dim()),
                inner,
            );
            return;
        }
        let show_map = inner.height >= 22;
        let [header, _, map, _, body, footer] = Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(1),
            Constraint::Length(if show_map { MAP_ROWS as u16 } else { 0 }),
            Constraint::Length(if show_map { 1 } else { 0 }),
            Constraint::Min(6),
            Constraint::Length(1),
        ])
        .areas(inner);

        self.draw_header(frame, header);
        if show_map {
            self.draw_map(frame, map);
        }
        if self.report.is_some() {
            self.draw_body(frame, body);
        } else {
            self.draw_scanning(frame, body);
        }
        self.draw_footer(frame, footer);

        match &self.modal {
            Some(Modal::Confirm { method, targets }) => {
                self.draw_confirm(frame, area, *method, targets)
            }
            Some(Modal::Help) => self.draw_help(frame, area),
            None => {}
        }
    }

    fn spread(
        &self,
        left: Vec<Span<'static>>,
        right: Vec<Span<'static>>,
        width: u16,
    ) -> Line<'static> {
        let used: usize = left
            .iter()
            .chain(right.iter())
            .map(|span| format::width(&span.content))
            .sum();
        let gap = (width as usize).saturating_sub(used).max(1);
        let mut spans = left;
        spans.push(Span::raw(" ".repeat(gap)));
        spans.extend(right);
        Line::from(spans)
    }

    fn scope(&self) -> String {
        let home = self.rules.home.as_deref();
        if self.custom {
            return self
                .targets
                .first()
                .map(|path| format::tilde(path, home))
                .unwrap_or_default();
        }
        let mut parts = vec!["home".to_string()];
        parts.extend(
            self.targets
                .iter()
                .skip(1)
                .map(|path| format::tilde(path, home)),
        );
        parts.join(" + ")
    }

    fn draw_header(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let width = area.width as usize;
        let right = match &self.job {
            Some(job) => {
                let spinner = SPINNER[(self.tick as usize / 2) % SPINNER.len()];
                vec![
                    Span::styled(format!("{spinner} "), pal.fg(ui().accent)),
                    Span::styled(
                        format!("scanning {:.0}s", job.started.elapsed().as_secs_f64()),
                        pal.dim(),
                    ),
                ]
            }
            None if self.dupe_job.is_some() => {
                let spinner = SPINNER[(self.tick as usize / 2) % SPINNER.len()];
                let done = self
                    .dupe_job
                    .as_ref()
                    .and_then(|job| dupe_progress(&job.progress));
                vec![
                    Span::styled(format!("{spinner} "), pal.fg(ui().accent)),
                    Span::styled(
                        match done {
                            Some(done) if width >= format::width(&done) + 36 => {
                                format!("checking duplicates… {done}")
                            }
                            _ => "checking duplicates…".to_string(),
                        },
                        pal.dim(),
                    ),
                ]
            }
            None => {
                let unreadable = self.scan.as_ref().map_or(0, Scan::unreadable);
                if unreadable > 0 {
                    vec![
                        Span::styled("▲ ", pal.fg(ui().warning)),
                        Span::styled(
                            format!("{} folders unreadable", format::count(unreadable)),
                            pal.fg(ui().warning),
                        ),
                        Span::styled(format!(" · {}", unreadable_hint()), pal.dim()),
                    ]
                } else if !self.duplicates {
                    vec![Span::styled("duplicate check off", pal.fg(ui().warning))]
                } else if self.dupes.as_ref().is_some_and(|d| d.incomplete) {
                    vec![Span::styled(
                        "duplicate check incomplete",
                        pal.fg(ui().warning),
                    )]
                } else {
                    Vec::new()
                }
            }
        };
        // Reserve the live status first. Keep the useful end of a long path.
        let mut right = right;
        if right.len() == 3 && right.iter().map(Span::width).sum::<usize>() + 15 > width {
            right.pop(); // Optional permission hint.
        }
        let room = width.saturating_sub(right.iter().map(Span::width).sum::<usize>() + 11);
        let mut scope = self.scope();
        if let Some(volume) = &self.volume {
            if !volume.label.is_empty()
                && format::width(&scope) + format::width(&volume.label) + 5 <= room
            {
                scope.push_str("  ·  ");
                scope.push_str(&volume.label);
            }
        }
        let left = vec![
            Span::styled("lla scan", bold),
            Span::styled(format!("  {}", format::fit_start(&scope, room)), pal.dim()),
        ];
        let line1 = self.spread(left, right, area.width);

        let mut stats = Vec::new();
        if let Some(volume) = &self.volume {
            stats.extend([
                Span::styled(format::size(volume.used()), bold),
                Span::styled(
                    format!(" used of {}", format::size(volume.total)),
                    pal.dim(),
                ),
                Span::styled("  ·  ", pal.dim()),
                Span::styled(format::size(volume.free), bold),
                Span::styled(" free", pal.dim()),
                Span::styled("  ·  ", pal.dim()),
                Span::styled(format::percent(volume.used(), volume.total), bold),
                Span::styled(" full", pal.dim()),
            ]);
        }
        let mut right = Vec::new();
        if let Some(report) = &self.report {
            let safe = report.safe_total();
            if safe > 0 {
                right.extend([
                    Span::styled("✦ ", pal.fg(ui().success)),
                    Span::styled(
                        format::size(safe),
                        pal.fg(ui().success).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(" safe to clean", pal.dim()),
                ]);
            }
        }
        let room = width.saturating_sub(right.iter().map(Span::width).sum::<usize>() + 1);
        if stats.iter().map(Span::width).sum::<usize>() > room {
            stats.truncate(5); // Keep used and free space, drop the percentage.
            if stats.iter().map(Span::width).sum::<usize>() > room {
                stats.drain(..3); // Just free space.
            }
        }
        let line2 = self.spread(stats, right, area.width);
        frame.render_widget(Paragraph::new(vec![line1, line2]), area);
    }

    /// A dotted map of the whole disk, one column block per category.
    fn draw_map(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let cols = area.width as usize;
        let cells = cols * MAP_ROWS;
        if cells == 0 {
            return;
        }
        // Which category owns each cell, filled column by column.
        let mut owner: Vec<Option<Category>> = vec![None; cells];
        let total = self.volume.as_ref().map_or(0, |volume| volume.total);
        let selected = if self.focus == Focus::Items || !self.browse.is_empty() {
            self.category()
        } else {
            self.category().filter(|_| self.report.is_some())
        };
        let mut scanned_cells = 0;
        if let (Some(report), true) = (&self.report, total > 0) {
            let mut running = 0u64;
            let mut start = 0usize;
            for category in &self.order {
                running += report.group(*category).size;
                let end = ((running as f64 / total as f64) * cells as f64).round() as usize;
                for cell in owner.iter_mut().take(end.min(cells)).skip(start) {
                    *cell = Some(*category);
                }
                start = start.max(end.min(cells));
            }
        } else if let (Some(job), true) = (&self.job, total > 0) {
            let bytes = job.progress.bytes.load(Ordering::Relaxed);
            scanned_cells = ((bytes as f64 / total as f64) * cells as f64) as usize;
        }

        let reveal = if self.report.is_some() {
            ((self.tick.saturating_sub(self.done_tick)) as f32 / 18.0).min(1.0)
        } else {
            0.0
        };
        let mut lines = Vec::with_capacity(MAP_ROWS);
        for row in 0..MAP_ROWS {
            let mut spans = Vec::with_capacity(cols);
            for col in 0..cols {
                let index = col * MAP_ROWS + row;
                let texture = 0.62 + 0.38 * noise(col, row);
                let (glyph, rgb) = match owner[index] {
                    Some(category) if (col as f32) <= reveal * cols as f32 => {
                        let mut factor = texture;
                        if let Some(selected) = selected {
                            if selected != category {
                                factor *= 0.45;
                            } else {
                                factor = factor.max(0.9);
                            }
                        }
                        ("•", shade(category_tone(category), factor))
                    }
                    Some(_) => ("•", shade(ui().accent, 0.35 + 0.3 * texture)),
                    None if index < scanned_cells => {
                        let wave =
                            ((self.tick as f32 * 0.25) - col as f32 * 0.12).sin() * 0.5 + 0.5;
                        ("•", shade(ui().accent, 0.35 + 0.65 * wave * texture))
                    }
                    None => ("·", shade(ui().faint, 0.7 + 0.3 * texture)),
                };
                spans.push(Span::styled(glyph, pal.fg(rgb)));
            }
            lines.push(Line::from(spans));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn draw_scanning(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let Some(job) = &self.job else {
            return;
        };
        let home = self.rules.home.as_deref();
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let files = job.progress.files.load(Ordering::Relaxed);
        let bytes = job.progress.bytes.load(Ordering::Relaxed);
        let unreadable = job.progress.unreadable.load(Ordering::Relaxed);
        let spinner = SPINNER[(self.tick as usize / 2) % SPINNER.len()];

        let mut lines = vec![
            Line::from(Span::styled("scanning", pal.dim())),
            Line::from(""),
            Line::from(vec![
                Span::styled(format!("{:>14}", format::count(files)), bold),
                Span::styled("  files", pal.dim()),
            ]),
            Line::from(vec![
                Span::styled(format!("{:>14}", format::size(bytes)), bold),
                Span::styled("  found so far", pal.dim()),
            ]),
            Line::from(vec![
                Span::styled(
                    format!(
                        "{:>14}",
                        format!("{:.1}s", job.started.elapsed().as_secs_f64())
                    ),
                    bold,
                ),
                Span::styled("  elapsed", pal.dim()),
            ]),
        ];
        if unreadable > 0 {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{:>14}", format::count(unreadable)),
                    pal.fg(ui().warning),
                ),
                Span::styled("  folders unreadable", pal.dim()),
            ]));
        }
        lines.push(Line::from(""));
        for (path, phase) in job.roots.lock().iter() {
            let (mark, style, detail) = match phase {
                RootPhase::Waiting => ("·", pal.dim(), String::new()),
                RootPhase::Scanning => (spinner, pal.fg(ui().accent), String::new()),
                RootPhase::Done(size) => ("✓", pal.fg(ui().success), format::size(*size)),
            };
            let path = format::tilde(path, home);
            let room = (area.width as usize).saturating_sub(5 + detail.len());
            let label = format::fit_start(&path, room);
            let padding = 28.min(room).saturating_sub(format::width(&label)).max(1);
            lines.push(Line::from(vec![
                Span::styled(format!("  {mark} "), style),
                Span::raw(label),
                Span::raw(" ".repeat(padding)),
                Span::styled(detail, pal.dim()),
            ]));
        }
        if lines.len() + 1 < area.height as usize {
            lines.push(Line::from(""));
        }
        lines.truncate(area.height.saturating_sub(1) as usize);
        let current = job.progress.current.lock().clone();
        let current = format::tilde(&current, home);
        lines.push(Line::from(Span::styled(
            format!(
                "  {}",
                format::fit_start(&current, area.width.saturating_sub(4) as usize)
            ),
            pal.dim(),
        )));
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn draw_body(&mut self, frame: &mut Frame, area: Rect) {
        let left_width = if area.width >= 110 {
            38
        } else if area.width >= 80 {
            32
        } else {
            0
        };
        let [left, _, right] = Layout::horizontal([
            Constraint::Length(left_width),
            Constraint::Length(if left_width > 0 { 3 } else { 0 }),
            Constraint::Min(30),
        ])
        .areas(area);
        if left_width > 0 {
            self.draw_categories(frame, left);
        }
        self.draw_items(frame, right);
    }

    fn draw_categories(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let Some(report) = &self.report else {
            return;
        };
        let focused = self.focus == Focus::Categories && self.browse.is_empty();
        let largest = self
            .order
            .iter()
            .map(|category| report.group(*category).size)
            .max()
            .unwrap_or(1)
            .max(1);
        let bar_width = (area.width as usize)
            .saturating_sub(2 + 2 + 16 + 9 + 2)
            .min(12);
        let mut lines = vec![
            Line::from(Span::styled("categories", pal.dim())),
            Line::from(""),
        ];
        // Keep the selected row visible in short windows. Duplicates has a spacer.
        let selected_line = 2 + self.cat + usize::from(self.in_dupes());
        let skip = (selected_line + 1).saturating_sub(area.height as usize);
        for (index, category) in self.order.iter().enumerate().skip(skip) {
            let group = report.group(*category);
            let selected = index == self.cat;
            let cursor = if selected { "› " } else { "  " };
            let mut label_style = Style::default();
            if selected {
                label_style = label_style.add_modifier(Modifier::BOLD);
                if focused && !pal.mono {
                    label_style = label_style.fg(pal.color(category_tone(*category)));
                }
            }
            let filled = ((group.size as f64 / largest as f64) * bar_width as f64).ceil() as usize;
            let filled = filled.min(bar_width);
            lines.push(Line::from(vec![
                Span::styled(cursor, pal.fg(ui().accent)),
                Span::styled("■ ", pal.fg(category_tone(*category))),
                Span::styled(
                    format!("{:<16}", format::fit(self.label(*category), 16)),
                    label_style,
                ),
                Span::styled(
                    format!("{:>9}", format::size(group.size)),
                    if selected {
                        Style::default().add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                ),
                Span::raw("  "),
                Span::styled("•".repeat(filled), pal.fg(category_tone(*category))),
                Span::styled("·".repeat(bar_width - filled), pal.fg(ui().faint)),
            ]));
        }
        if self.duplicates {
            let selected = self.cat == self.order.len();
            let mut label_style = Style::default();
            if selected {
                label_style = label_style.add_modifier(Modifier::BOLD);
                if focused && !pal.mono {
                    label_style = label_style.fg(pal.color(ui().accent));
                }
            }
            let detail = match &self.dupes {
                Some(dupes) if dupes.groups.is_empty() => {
                    Span::styled(format!("{:>9}", "none"), pal.dim())
                }
                Some(dupes) => Span::styled(
                    format!("{:>9}", format::size(dupes.wasted())),
                    if selected {
                        Style::default().add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                ),
                None if self.dupe_job.is_some() => Span::styled(
                    format!("{:>9}", SPINNER[(self.tick as usize / 2) % SPINNER.len()]),
                    pal.fg(ui().accent),
                ),
                None => Span::styled(format!("{:>9}", "–"), pal.dim()),
            };
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled(if selected { "› " } else { "  " }, pal.fg(ui().accent)),
                Span::styled("◇ ", pal.fg(ui().accent)),
                Span::styled(format!("{:<16}", "Duplicates"), label_style),
                detail,
            ]));
        }
        if let Some(scan) = &self.scan {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                format!(
                    "  {} files in {:.1}s",
                    format::count(scan.files()),
                    scan.elapsed.as_secs_f64()
                ),
                pal.dim(),
            )));
        }
        if !self.marks.is_empty() {
            let targets = self.marked_targets();
            let size: u64 = targets.iter().map(|target| target.size).sum();
            lines.push(Line::from(vec![
                Span::styled("  ◉ ", pal.fg(ui().accent)),
                Span::styled(
                    format!("{} marked · {}", targets.len(), format::size(size)),
                    pal.fg(ui().accent),
                ),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn draw_items(&mut self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        if self.in_dupes() {
            self.draw_dupes(frame, area);
            return;
        }
        let Some(category) = self.category() else {
            frame.render_widget(
                Paragraph::new("Nothing found to show.").style(pal.dim()),
                area,
            );
            return;
        };
        let Some(report) = &self.report else {
            return;
        };
        let home = self.rules.home.as_deref();
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let color = category_tone(category);
        let group = report.group(category);
        let disk_total = self.volume.as_ref().map_or(0, |volume| volume.total);
        let width = area.width;
        let mut lines: Vec<Line> = Vec::new();

        let parent_size;
        match self.browse.last() {
            None => {
                parent_size = group.size;
                let mut right = vec![
                    Span::styled(format::size(group.size), bold),
                    Span::styled(
                        format!("  {} of disk", format::percent(group.size, disk_total)),
                        pal.dim(),
                    ),
                ];
                if category != Category::System {
                    let dominant = group
                        .items
                        .iter()
                        .filter(|item| !item.loose)
                        .map(|item| item.safety)
                        .min()
                        .unwrap_or(Safety::Keep);
                    right.push(Span::styled(
                        format!("  {}", dominant.label()),
                        pal.fg(safety_tone(dominant)),
                    ));
                }
                lines.push(self.spread(
                    vec![Span::styled(
                        self.label(category).to_string(),
                        pal.fg(color).add_modifier(Modifier::BOLD),
                    )],
                    right,
                    width,
                ));
                let about = self
                    .scan
                    .as_ref()
                    .map_or(category.about(), |scan| scan.about(category));
                let description = if category == Category::System {
                    about.to_owned()
                } else {
                    format::fit(about, width as usize)
                };
                lines.push(Line::styled(description, pal.dim()));
                if category == Category::System && !self.custom {
                    lines.push(Line::from(""));
                    lines.push(Line::from(Span::styled(
                        "This is the space the disk reports as used minus everything lla found.",
                        pal.dim(),
                    )));
                    lines.push(Line::from(Span::styled(
                        "Snapshots and swap shrink on their own; restarting often gives some back.",
                        pal.dim(),
                    )));
                }
                if category == Category::System {
                    let unreadable = self.scan.as_ref().map_or(0, Scan::unreadable);
                    if unreadable > 0 {
                        lines.push(Line::from(""));
                        lines.push(Line::from(vec![
                            Span::styled("▲ ", pal.fg(ui().warning)),
                            Span::styled(
                                format!(
                                    "{} folders could not be read, so their size lands here. To include them, {}.",
                                    format::count(unreadable),
                                    unreadable_hint()
                                ),
                                pal.fg(ui().warning),
                            ),
                        ]));
                    }
                    frame.render_widget(
                        Paragraph::new(lines).wrap(ratatui::widgets::Wrap { trim: false }),
                        area,
                    );
                    return;
                }
                let mut summary = Vec::new();
                if group.safe > 0 {
                    summary.push(Span::styled(
                        format::size(group.safe),
                        pal.fg(ui().success).add_modifier(Modifier::BOLD),
                    ));
                    summary.push(Span::styled(" safe to clean", pal.dim()));
                }
                let stale_only = group.stale.saturating_sub(group.safe.min(group.stale));
                if group.stale > 0 {
                    if !summary.is_empty() {
                        summary.push(Span::styled("  ·  ", pal.dim()));
                    }
                    summary.push(Span::styled(
                        format::size(group.stale.max(stale_only)),
                        pal.fg(ui().warning).add_modifier(Modifier::BOLD),
                    ));
                    summary.push(Span::styled(" untouched for 3+ months", pal.dim()));
                }
                let filter_hint = if self.filter {
                    vec![
                        Span::styled("f ", pal.fg(ui().accent).add_modifier(Modifier::BOLD)),
                        Span::styled("showing cleanable only", pal.fg(ui().accent)),
                    ]
                } else {
                    vec![
                        Span::styled("f ", bold),
                        Span::styled("only safe items", pal.dim()),
                    ]
                };
                if summary
                    .iter()
                    .chain(&filter_hint)
                    .map(Span::width)
                    .sum::<usize>()
                    >= width as usize
                {
                    lines.push(Line::from(if self.filter { filter_hint } else { summary }));
                } else {
                    lines.push(self.spread(summary, filter_hint, width));
                }
            }
            Some(browse) => {
                let node_size = self
                    .scan
                    .as_ref()
                    .and_then(|scan| scan.locate(&browse.path))
                    .map_or(0, |node| node.size);
                parent_size = node_size;
                let mut crumbs = vec![Span::styled(
                    category.label().to_string(),
                    pal.fg(color).add_modifier(Modifier::BOLD),
                )];
                let base_name = browse
                    .base
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| browse.base.display().to_string());
                let mut parts = vec![base_name];
                if let Ok(rel) = browse.path.strip_prefix(&browse.base) {
                    parts.extend(rel.iter().map(|part| part.to_string_lossy().into_owned()));
                }
                let crumb_text = parts.join(" › ");
                let room = (width as usize).saturating_sub(category.label().len() + 24);
                crumbs.push(Span::styled(" › ", pal.dim()));
                crumbs.push(Span::styled(format::fit_start(&crumb_text, room), bold));
                lines.push(self.spread(
                    crumbs,
                    vec![
                        Span::styled(format::size(node_size), bold),
                        Span::styled(
                            format!("  {} of disk", format::percent(node_size, disk_total)),
                            pal.dim(),
                        ),
                    ],
                    width,
                ));
                let path_text = format::tilde(&browse.path, home);
                lines.push(Line::from(Span::styled(
                    format::fit_start(&path_text, width as usize),
                    pal.dim(),
                )));
                lines.push(self.spread(
                    vec![
                        Span::styled(browse.safety.label(), pal.fg(safety_tone(browse.safety))),
                        Span::styled(format!(" · {}", browse.reason), pal.dim()),
                    ],
                    vec![Span::styled("esc ", bold), Span::styled("back", pal.dim())],
                    width,
                ));
            }
        }

        lines.push(Line::from(""));
        let count_label = match (self.rows.len(), self.browse.is_empty()) {
            (1, _) => "1 item".to_string(),
            (n, _) => format!("{} items", format::count(n as u64)),
        };
        let wide = width >= 72;
        let bar_width = if wide { 12 } else { 0 };
        let tail = 9 + 1 + bar_width + if wide { 1 } else { 0 } + 4 + 2 + 6;
        lines.push(self.spread(
            vec![Span::styled(
                format!("  {count_label} · by {}", self.sort.label()),
                pal.dim(),
            )],
            vec![Span::styled(
                format!("{:>9}{:>gap$}", "size", "last change", gap = tail - 9),
                pal.dim(),
            )],
            width,
        ));

        let header_lines = lines.len();
        let list_height = (area.height as usize).saturating_sub(header_lines);
        let focused = self.focus == Focus::Items || !self.browse.is_empty();
        let detail_lines = if focused { 2 } else { 0 };
        let capacity = list_height.saturating_sub(detail_lines).max(1);
        self.page = capacity;

        let sel = self.selected();
        let offset = {
            let current = self
                .browse
                .last()
                .map_or(self.offset, |browse| browse.offset);
            let mut offset = current.min(sel);
            if sel >= offset + capacity {
                offset = sel + 1 - capacity;
            }
            offset
        };
        match self.browse.last_mut() {
            Some(browse) => browse.offset = offset,
            None => self.offset = offset,
        }

        if self.rows.is_empty() {
            let message = if self.filter {
                "Nothing here is safe to clean. Press f to show everything."
            } else {
                "Empty."
            };
            lines.push(Line::from(Span::styled(format!("  {message}"), pal.dim())));
        }

        let largest = self
            .rows
            .iter()
            .map(|row| row.size)
            .max()
            .unwrap_or(1)
            .max(1);
        let now = report.now;
        for (index, row) in self.rows.iter().enumerate().skip(offset).take(capacity) {
            let is_selected = index == sel;
            let marked = row
                .path
                .as_ref()
                .is_some_and(|path| self.marks.contains_key(path));
            let stale = row.newest > 0 && now - row.newest > model::STALE_AFTER;

            let cursor = if is_selected && focused { "› " } else { "  " };
            let (bullet, bullet_style) = if marked {
                ("◉ ", pal.fg(ui().accent))
            } else if row.dir {
                ("▸ ", pal.fg(shade(color, 0.8)))
            } else {
                ("· ", pal.dim())
            };
            let mut name_style = if row.protected || row.loose {
                pal.dim()
            } else {
                Style::default()
            };
            if is_selected && focused {
                name_style = name_style.add_modifier(Modifier::BOLD);
                if !row.loose {
                    name_style = name_style.fg(pal.color(color));
                }
            }
            if marked {
                name_style = name_style.fg(pal.color(ui().accent));
            }

            let name_room = (width as usize).saturating_sub(4 + tail + 2);
            let name = format::fit(&row.name, name_room);
            let location_room = name_room.saturating_sub(format::width(&name) + 3);
            let location = if row.location.is_empty() || location_room < 6 {
                String::new()
            } else {
                format!("  {}", format::fit_start(&row.location, location_room))
            };

            let mut right = vec![Span::styled(
                format!("{:>9}", format::size(row.size)),
                if is_selected {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            )];
            if wide {
                let filled = (((row.size as f64 / largest as f64) * bar_width as f64).ceil()
                    as usize)
                    .min(bar_width);
                right.push(Span::raw(" "));
                right.push(Span::styled("•".repeat(filled), pal.fg(shade(color, 0.9))));
                right.push(Span::styled(
                    "·".repeat(bar_width - filled),
                    pal.fg(ui().faint),
                ));
            }
            right.push(Span::styled(
                format!(" {:>4}", format::percent(row.size, parent_size)),
                pal.dim(),
            ));
            right.push(Span::styled(
                format!("  {:>6}", format::age(now, row.newest)),
                if stale {
                    pal.fg(ui().warning)
                } else {
                    pal.dim()
                },
            ));

            lines.push(self.spread(
                vec![
                    Span::styled(cursor, pal.fg(ui().accent)),
                    Span::styled(bullet, bullet_style),
                    Span::styled(name, name_style),
                    Span::styled(location, pal.dim()),
                ],
                right,
                width,
            ));

            if is_selected && focused {
                lines.push(self.detail_line(row, now, width));
                lines.push(self.action_line(row));
            }
        }

        frame.render_widget(Paragraph::new(lines), area);
    }

    fn draw_dupes(&mut self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let accent = ui().accent;
        let width = area.width;
        let mut lines: Vec<Line> = Vec::new();
        let mut right = Vec::new();
        if let Some(dupes) = self.dupes.as_ref().filter(|dupes| !dupes.groups.is_empty()) {
            let extra = dupes.copies() - dupes.groups.len();
            right.extend([
                Span::styled(format::size(dupes.wasted()), bold),
                Span::styled(
                    format!(
                        "  in {} extra {}",
                        format::count(extra as u64),
                        if extra == 1 { "copy" } else { "copies" }
                    ),
                    pal.dim(),
                ),
            ]);
        }
        lines.push(self.spread(
            vec![Span::styled(
                "Duplicates",
                pal.fg(accent).add_modifier(Modifier::BOLD),
            )],
            right,
            width,
        ));
        let about = "Large files stored more than once. One copy always stays.";
        lines.push(Line::styled(
            if about.len() <= width as usize {
                about
            } else {
                "One copy always stays."
            },
            pal.dim(),
        ));
        let Some(dupes) = &self.dupes else {
            let text = match &self.dupe_job {
                Some(job) => match dupe_progress(&job.progress) {
                    Some(done) => format!("Checking duplicates… {done}"),
                    None => "Checking duplicates…".to_string(),
                },
                None => "Not checked.".to_string(),
            };
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(format!("  {text}"), pal.dim())));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        };
        if dupes.groups.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "  No duplicate files of 1 MB or more.",
                pal.dim(),
            )));
            frame.render_widget(Paragraph::new(lines), area);
            return;
        }
        lines.push(Line::from(""));
        let tail = 9 + 2 + 6;
        let mut heading = format!("  {}", plural(dupes.groups.len(), "file"));
        let sort = " · by space you would get back";
        if heading.len() + format::width(sort) + tail < width as usize {
            heading.push_str(sort);
        }
        lines.push(self.spread(
            vec![Span::styled(heading, pal.dim())],
            vec![Span::styled(
                format!(
                    "{:>width$}",
                    "wasted  copies",
                    width = tail.min(width as usize)
                ),
                pal.dim(),
            )],
            width,
        ));

        let focused = self.focus == Focus::Items;
        let capacity = (area.height as usize)
            .saturating_sub(lines.len() + if focused { 2 } else { 0 })
            .max(1);
        self.page = capacity;
        let sel = self.sel;
        let mut offset = self.offset.min(sel);
        if sel >= offset + capacity {
            offset = sel + 1 - capacity;
        }
        self.offset = offset;
        let now = self.report.as_ref().map_or(0, |report| report.now);
        for (index, row) in self.rows.iter().enumerate().skip(offset).take(capacity) {
            let is_selected = index == sel && focused;
            let marked = row
                .path
                .as_ref()
                .is_some_and(|path| self.marks.contains_key(path));
            let (indent, bullet, bullet_style) = match &row.kind {
                Kind::Group { open: true, .. } => ("", "▾ ", pal.fg(accent)),
                Kind::Group { .. } => ("", "▸ ", pal.fg(accent)),
                _ if marked => ("    ", "◉ ", pal.fg(accent)),
                _ => ("    ", "· ", pal.dim()),
            };
            let mut name_style = if row.path.is_some() {
                Style::default()
            } else {
                bold
            };
            if is_selected {
                name_style = name_style
                    .add_modifier(Modifier::BOLD)
                    .fg(pal.color(accent));
            }
            if marked {
                name_style = name_style.fg(pal.color(accent));
            }
            let right = match row.kind {
                Kind::Group { .. } => vec![
                    Span::styled(format!("{:>9}", format::size(row.size)), bold),
                    Span::styled(format!("  {:>6}", row.files), pal.dim()),
                ],
                _ => vec![
                    Span::styled(format!("{:>9}", format::size(row.size)), pal.dim()),
                    Span::styled(format!("  {:>6}", format::age(now, row.newest)), pal.dim()),
                ],
            };
            let room = (width as usize).saturating_sub(2 + indent.len() + 2 + tail + 2);
            let (name, location) = match row.kind {
                Kind::Group { .. } => {
                    let name = format::fit(&row.name, room);
                    let left = room.saturating_sub(format::width(&name) + 2);
                    let location = if left >= 8 {
                        format!("  {}", format::fit(&row.location, left))
                    } else {
                        String::new()
                    };
                    (name, location)
                }
                _ => (format::fit_start(&row.name, room), String::new()),
            };
            lines.push(self.spread(
                vec![
                    Span::styled(if is_selected { "› " } else { "  " }, pal.fg(accent)),
                    Span::raw(indent),
                    Span::styled(bullet, bullet_style),
                    Span::styled(name, name_style),
                    Span::styled(location, pal.dim()),
                ],
                right,
                width,
            ));
            if is_selected {
                lines.push(self.dupe_detail(row, now));
                lines.push(self.dupe_actions(row));
            }
        }
        frame.render_widget(Paragraph::new(lines), area);
    }

    fn dupe_detail(&self, row: &Row, now: i64) -> Line<'static> {
        let pal = self.pal;
        let mut spans = vec![Span::styled("     └ ", pal.fg(ui().faint))];
        if let Kind::Group { .. } = row.kind {
            let each = row.size / row.files.saturating_sub(1).max(1);
            spans.push(Span::styled(
                format!(
                    "{} copies of {} · keeping one frees {}",
                    row.files,
                    format::size(each),
                    format::size(row.size)
                ),
                pal.dim(),
            ));
            return Line::from(spans);
        }
        spans.push(Span::styled(
            row.safety.label(),
            pal.fg(safety_tone(row.safety)),
        ));
        spans.push(Span::styled(format!(" · {}", row.reason), pal.dim()));
        if row.newest > 0 {
            spans.push(Span::styled(
                format!(" · changed {}", format::long_age(now, row.newest)),
                pal.dim(),
            ));
        }
        Line::from(spans)
    }

    fn dupe_actions(&self, row: &Row) -> Line<'static> {
        let pal = self.pal;
        let key =
            |text: &'static str| Span::styled(text, Style::default().add_modifier(Modifier::BOLD));
        let label = |text: &'static str| Span::styled(text, pal.dim());
        let mut spans = vec![Span::raw("       ")];
        if let Kind::Group { open, .. } = row.kind {
            spans.extend([
                key("⏎ "),
                label(if open {
                    "hide copies   "
                } else {
                    "show copies   "
                }),
                key("a "),
                label("mark every extra copy"),
            ]);
            return Line::from(spans);
        }
        spans.extend([key("o "), label("reveal   ")]);
        if row.markable() {
            spans.extend([
                key("␣ "),
                label("mark   "),
                Span::styled("d ", pal.fg(ui().danger).add_modifier(Modifier::BOLD)),
                label(if self.quarantine {
                    "quarantine"
                } else {
                    "move to trash"
                }),
            ]);
        }
        Line::from(spans)
    }

    fn detail_line(&self, row: &Row, now: i64, width: u16) -> Line<'static> {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let mut spans = vec![Span::styled("     └ ", pal.fg(ui().faint))];
        if row.protected && !row.loose {
            spans.push(Span::styled("protected", pal.fg(ui().danger)));
            spans.push(Span::styled(format!(" · {}", row.reason), pal.dim()));
            if let Some(hint) = self
                .scan
                .as_ref()
                .and_then(|scan| scan.rebuild_hint(row.path.as_deref()?))
            {
                spans.push(Span::styled(format!(" · {hint}"), pal.dim()));
            }
            return Line::from(spans);
        }
        spans.push(Span::styled(
            row.safety.label(),
            pal.fg(safety_tone(row.safety)),
        ));
        spans.push(Span::styled(format!(" · {}", row.reason), pal.dim()));
        if row.newest > 0 {
            spans.push(Span::styled(
                format!(" · changed {}", format::long_age(now, row.newest)),
                pal.dim(),
            ));
        }
        if let Some(why) = self
            .scan
            .as_ref()
            .and_then(|scan| scan.inactivity(row.path.as_deref()?, now))
        {
            spans.push(Span::styled(
                format!(" · possibly inactive · {why}"),
                pal.dim(),
            ));
        }
        if row.files > 1 {
            spans.push(Span::styled(
                format!(" · {} files", format::count(row.files)),
                pal.dim(),
            ));
        }
        if let (true, Some(path)) = (row.dir, &row.path) {
            if let Some(node) = self.scan.as_ref().and_then(|scan| scan.locate(path)) {
                if let Some((rel, size)) = culprit(node) {
                    let used: usize = spans.iter().map(|span| format::width(&span.content)).sum();
                    let room = (width as usize).saturating_sub(used + 30);
                    if room > 8 {
                        spans.push(Span::styled(" · mostly in ", pal.dim()));
                        let suffix = if node_is_dir(node, &rel) { "/" } else { "" };
                        spans.push(Span::styled(
                            format::fit_start(&format!("{}{suffix}", format::visible(&rel)), room),
                            bold,
                        ));
                        spans.push(Span::styled(
                            format!(
                                " {} · {}",
                                format::size(size),
                                format::percent(size, node.size)
                            ),
                            pal.dim(),
                        ));
                    }
                }
            }
        }
        Line::from(spans)
    }

    fn action_line(&self, row: &Row) -> Line<'static> {
        let pal = self.pal;
        let key =
            |text: &'static str| Span::styled(text, Style::default().add_modifier(Modifier::BOLD));
        let label = |text: &'static str| Span::styled(text, pal.dim());
        let mut spans = vec![Span::raw("       ")];
        if row.dir && row.path.is_some() {
            spans.extend([
                key("⏎ "),
                label("open   "),
                key("g "),
                label("biggest part   "),
            ]);
        }
        if row.path.is_some() {
            spans.extend([key("o "), label("reveal   ")]);
        }
        if row.markable() {
            spans.extend([key("␣ "), label("mark   ")]);
            if row.permanent {
                spans.push(Span::styled(
                    "d ",
                    pal.fg(ui().danger).add_modifier(Modifier::BOLD),
                ));
                spans.push(label("delete for good"));
            } else {
                spans.push(Span::styled(
                    "d ",
                    pal.fg(ui().danger).add_modifier(Modifier::BOLD),
                ));
                spans.push(label(if self.quarantine {
                    "quarantine"
                } else {
                    "move to trash"
                }));
            }
        }
        Line::from(spans)
    }

    fn draw_footer(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        if let Some(toast) = &self.toast {
            let color = match toast.tone {
                Notice::Good => ui().success,
                Notice::Warn => ui().warning,
                Notice::Info => ui().accent,
            };
            let line = Line::from(vec![
                Span::styled("● ", pal.fg(color)),
                Span::styled(
                    format::fit(&toast.text, area.width.saturating_sub(2) as usize),
                    pal.fg(color),
                ),
            ]);
            frame.render_widget(Paragraph::new(line), area);
            return;
        }
        let hints: &[(&str, &str)] = if self.report.is_none() {
            &[("q", "cancel")]
        } else if self.focus == Focus::Items && self.in_dupes() {
            &[
                ("↑↓", "move"),
                ("⏎", "copies"),
                ("␣", "mark"),
                ("a", "mark extra copies"),
                ("d", "trash"),
                ("o", "reveal"),
                ("?", "help"),
            ]
        } else if self.focus == Focus::Categories && self.browse.is_empty() {
            &[
                ("↑↓", "category"),
                ("⏎", "browse"),
                ("tab", "next"),
                ("f", "filter"),
                ("r", "rescan"),
                ("?", "help"),
                ("q", "quit"),
            ]
        } else {
            &[
                ("↑↓", "move"),
                ("⏎", "open"),
                ("esc", "back"),
                ("␣", "mark"),
                ("a", "mark cleanable"),
                ("d", "trash"),
                ("s", "sort"),
                ("?", "help"),
            ]
        };
        let mut left = Vec::new();
        for (key, label) in hints {
            left.push(Span::styled(*key, bold));
            let label = if self.quarantine && *key == "d" {
                "quarantine"
            } else {
                label
            };
            left.push(Span::styled(format!(" {label}   "), pal.dim()));
        }
        let mut right = Vec::new();
        if !self.marks.is_empty() {
            let targets = self.marked_targets();
            let size: u64 = targets.iter().map(|target| target.size).sum();
            right.extend([
                Span::styled("◉ ", pal.fg(ui().accent)),
                Span::styled(
                    format!("{} marked · {}", targets.len(), format::size(size)),
                    pal.fg(ui().accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled("  d", bold),
                Span::styled(" clean", pal.dim()),
            ]);
        }
        // Drop hints that do not fit rather than wrapping.
        let right_width: usize = right.iter().map(|span| format::width(&span.content)).sum();
        let mut used = 0;
        let mut kept = Vec::new();
        for pair in left.chunks(2) {
            let width: usize = pair.iter().map(|span| format::width(&span.content)).sum();
            if used + width + right_width + 2 > area.width as usize {
                break;
            }
            used += width;
            kept.extend(pair.iter().cloned());
        }
        frame.render_widget(Paragraph::new(self.spread(kept, right, area.width)), area);
    }

    fn draw_confirm(&self, frame: &mut Frame, area: Rect, method: Method, targets: &[Target]) {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let permanent = method == Method::Delete || targets.iter().all(|target| target.permanent);
        let some_permanent = targets.iter().any(|target| target.permanent);
        let total: u64 = targets.iter().map(|target| target.size).sum();
        // Reserve the warning, total, overflow count and actions before listing paths.
        let max_height = area.height.saturating_sub(2) as usize;
        let shown = targets.len().min(8).min(max_height.saturating_sub(9));
        let width = area.width.saturating_sub(4).min(76);
        let height = (shown as u16 + 9).min(area.height.saturating_sub(2));
        let rect = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        let title = if method == Method::Quarantine {
            format!(" Quarantine {}? ", plural(targets.len(), "item"))
        } else if permanent {
            format!(" Delete {} for good? ", plural(targets.len(), "item"))
        } else {
            let place = if cfg!(target_os = "macos") {
                "the Trash"
            } else {
                "the trash"
            };
            format!(" Move {} to {place}? ", plural(targets.len(), "item"))
        };
        let border = if permanent { ui().danger } else { ui().accent };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(pal.fg(border))
            .title(Span::styled(title, bold));
        let inner_width = width.saturating_sub(4) as usize;
        let mut lines = vec![Line::from("")];
        let offset = self.confirm_y.min(targets.len().saturating_sub(shown));
        for target in targets.iter().skip(offset).take(shown) {
            let (label, tone) = if method == Method::Delete || target.permanent {
                ("DELETE", ui().danger)
            } else if method == Method::Quarantine {
                ("HOLD", ui().accent)
            } else {
                ("TRASH", ui().accent)
            };
            let path = format::visible(&target.path);
            let view = path
                .chars()
                .skip(self.confirm_x.min(path.chars().count().saturating_sub(1)))
                .collect::<String>();
            lines.push(Line::from(vec![
                Span::styled(format!("{label:6} "), pal.fg(tone)),
                Span::styled(format!("{:>9}  ", format::size(target.size)), bold),
                Span::raw(format::fit(&view, inner_width.saturating_sub(18))),
            ]));
        }
        let hint = if targets.len() > shown {
            format!(
                " ↑↓ {}–{} and {} more · ←→ path",
                offset + 1,
                offset + shown,
                targets.len() - shown
            )
        } else {
            " ←→ scroll paths".to_string()
        };
        lines.push(Line::from(Span::styled(hint, pal.dim())));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(
                format!(" {:>9}  ", format::size(total)),
                pal.fg(border).add_modifier(Modifier::BOLD),
            ),
            Span::styled("in total", pal.dim()),
        ]));
        let note = if method == Method::Quarantine {
            Span::styled(" Restore with lla scan --restore ID", pal.dim())
        } else if permanent {
            Span::styled(" This cannot be undone.", pal.fg(ui().danger))
        } else if some_permanent {
            Span::styled(
                if inner_width < 73 {
                    " Trashed items are deleted for good."
                } else {
                    " Items already in the trash are deleted for good; the rest can be restored."
                },
                pal.fg(ui().warning),
            )
        } else {
            Span::styled(
                if inner_width < 56 {
                    " Restorable until trash is emptied."
                } else {
                    " You can put them back from the trash until you empty it."
                },
                pal.dim(),
            )
        };
        lines.push(Line::from(note));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(" y ", pal.fg(border).add_modifier(Modifier::BOLD)),
            Span::styled(
                if method == Method::Quarantine {
                    "quarantine    "
                } else if permanent {
                    "delete    "
                } else {
                    "move to trash    "
                },
                pal.dim(),
            ),
            Span::styled("n ", bold),
            Span::styled("cancel", pal.dim()),
        ]));
        frame.render_widget(Clear, rect);
        frame.render_widget(Paragraph::new(lines).block(block), rect);
    }

    fn draw_help(&self, frame: &mut Frame, area: Rect) {
        let pal = self.pal;
        let bold = Style::default().add_modifier(Modifier::BOLD);
        let keys: &[(&str, &str)] = &[
            ("↑ ↓  j k", "move"),
            ("⏎  →  l", "open a category or folder"),
            ("esc  ←  h", "go back"),
            ("tab", "next category"),
            ("space", "mark or unmark"),
            ("a", "mark everything cleanable here"),
            ("", "in Duplicates, every copy but one"),
            ("u", "clear marks"),
            (
                "d",
                if self.quarantine {
                    "managed quarantine"
                } else {
                    "move marked items to the trash"
                },
            ),
            ("Q", "quarantine (lla scan --history)"),
            ("D", "delete marked items for good"),
            ("g", "jump to the biggest part of a folder"),
            ("o", "reveal in the file manager"),
            ("f", "show only safe items"),
            ("s", "sort by size, age or name"),
            ("r", "scan again"),
            ("q", "quit"),
        ];
        let width = area.width.saturating_sub(4).min(64);
        let height = (keys.len() as u16 + 9).min(area.height.saturating_sub(2));
        let rect = Rect {
            x: area.x + (area.width.saturating_sub(width)) / 2,
            y: area.y + (area.height.saturating_sub(height)) / 2,
            width,
            height,
        };
        let mut lines = vec![Line::from("")];
        for (key, label) in keys {
            lines.push(Line::from(vec![
                Span::styled(format!("  {key:<12}"), bold),
                Span::styled(*label, pal.dim()),
            ]));
        }
        lines.push(Line::from(""));
        for safety in [Safety::Safe, Safety::Review, Safety::Keep] {
            let about = match safety {
                Safety::Safe => "rebuilt or downloaded again on its own",
                Safety::Review => "probably fine to remove, take a look first",
                Safety::Keep => "personal files, never suggested",
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {:<14}", safety.label()),
                    pal.fg(safety_tone(safety)),
                ),
                Span::styled(about, pal.dim()),
            ]));
        }
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(pal.fg(ui().accent))
            .title(Span::styled(" keys ", bold));
        frame.render_widget(Clear, rect);
        frame.render_widget(Paragraph::new(lines).block(block), rect);
    }
}

fn node_is_dir(node: &Node, rel: &Path) -> bool {
    node.find(rel).is_some_and(|found| found.dir)
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use std::fs;

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..height {
            for x in 0..width {
                out.push_str(buffer[(x, y)].symbol());
            }
            out.push('\n');
        }
        out
    }

    fn press(app: &mut App, code: KeyCode) {
        app.key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn fixture_app() -> (tempfile::TempDir, App) {
        let root = tempfile::TempDir::new().unwrap();
        let path = root.path().canonicalize().unwrap();
        let app_dir = path.join("site");
        fs::create_dir_all(app_dir.join("node_modules/react/dist")).unwrap();
        fs::write(app_dir.join("package.json"), "{}").unwrap();
        fs::write(
            app_dir.join("node_modules/react/dist/react.js"),
            vec![0u8; 3 << 20],
        )
        .unwrap();
        fs::write(path.join("movie.mp4"), vec![0u8; 2 << 20]).unwrap();
        let rules = Rules::new(None, Vec::new());
        let job = Job::start(vec![path.clone()], true, None);
        let scan = loop {
            if let Some(scan) = job.try_finish() {
                break scan;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let mut app = App::new(
            rules,
            vec![path],
            true,
            None,
            Palette {
                truecolor: true,
                mono: false,
            },
        );
        app.history = Some(root.path().join("history"));
        app.finish(scan);
        (root, app)
    }

    #[test]
    fn nine_confirmation_items_scroll_and_nested_bulk_excludes_reviews() {
        let (_root, mut app) = fixture_app();
        app.modal = Some(Modal::Confirm {
            method: Method::Trash,
            targets: (0..9)
                .map(|idx| Target {
                    path: PathBuf::from(format!(
                        "item-{idx}/a-very-long-directory-name/here-{idx}"
                    )),
                    size: 100,
                    permanent: idx == 8,
                })
                .collect(),
        });
        for i in 0..9 {
            let text = screen(&mut app, 44, 13);
            assert!(text.contains(&format!("item-{i}")), "{text}");
            press(&mut app, KeyCode::Down);
        }
        for _ in 0..3 {
            press(&mut app, KeyCode::Right);
        }
        let text = screen(&mut app, 44, 13);
        assert!(text.contains("DELETE") && text.contains("here-8"), "{text}");
        press(&mut app, KeyCode::Esc);
        let path = app.targets[0].clone();
        app.browse.push(Browse {
            base: path.clone(),
            path,
            safety: Safety::Review,
            reason: "inspect",
            permanent: false,
            sel: 0,
            offset: 0,
        });
        app.refresh_rows();
        app.mark_all();
        assert!(app.marks.is_empty());
    }

    #[test]
    fn compact_scan_keeps_paths_and_confirmation_actions_visible() {
        let (_root, mut app) = fixture_app();
        app.targets[0] = PathBuf::from("projects/".repeat(12)).join("latest");
        let text = screen(&mut app, 44, 13);
        assert!(text.lines().nth(1).unwrap().contains("latest"), "{text}");
        assert!(
            text.lines().nth(2).unwrap().contains("safe to clean"),
            "{text}"
        );

        app.modal = Some(Modal::Confirm {
            method: Method::Delete,
            targets: (0..8)
                .map(|n| Target {
                    path: PathBuf::from(format!("file-{n}")),
                    size: 100,
                    permanent: false,
                })
                .collect(),
        });
        let text = screen(&mut app, 44, 13);
        for label in [
            "and 6 more",
            "800 B",
            "This cannot be undone.",
            "y delete",
            "n cancel",
        ] {
            assert!(text.contains(label), "missing {label} in {text}");
        }
    }

    #[test]
    fn every_screen_draws_at_common_sizes() {
        let (_root, mut app) = fixture_app();
        for (width, height) in [(150, 44), (100, 30), (80, 24), (60, 16), (30, 8)] {
            screen(&mut app, width, height);
        }
        let text = screen(&mut app, 120, 36);
        assert!(text.contains("Developer"), "{text}");
        assert!(
            text.contains("Rest of the disk") || app.volume.is_none(),
            "{text}"
        );

        // Into the developer list, open node_modules, and back out.
        let developer = app
            .order
            .iter()
            .position(|category| *category == Category::Developer)
            .unwrap();
        app.cat = developer;
        app.refresh_rows();
        press(&mut app, KeyCode::Enter);
        let text = screen(&mut app, 120, 36);
        assert!(text.contains("node_modules/"), "{text}");
        assert!(
            text.contains("reinstalled by your package manager"),
            "{text}"
        );
        press(&mut app, KeyCode::Char('g'));
        let text = screen(&mut app, 120, 36);
        assert!(text.contains("react.js"), "{text}");
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Esc);
        assert!(app.browse.is_empty());

        // Marking opens a confirmation that names the folder.
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Char(' '));
        press(&mut app, KeyCode::Char('D'));
        let text = screen(&mut app, 120, 36);
        assert!(text.contains("for good"), "{text}");
        assert!(text.contains("node_modules"), "{text}");
        press(&mut app, KeyCode::Char('n'));
        assert!(app.modal.is_none());

        press(&mut app, KeyCode::Char('?'));
        let text = screen(&mut app, 120, 36);
        assert!(text.contains("keys"), "{text}");
        if std::env::var_os("LLA_SCAN_SHOW").is_some() {
            press(&mut app, KeyCode::Esc);
            println!("{}", screen(&mut app, 150, 44));
        }
    }

    /// `LLA_SCAN_PATH=~ cargo test real_scan_preview -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_scan_preview() {
        let path = PathBuf::from(std::env::var("LLA_SCAN_PATH").unwrap());
        let rules = Rules::detect();
        let mut targets = vec![path.clone()];
        let custom = rules.home.as_deref() != Some(path.as_path());
        if !custom {
            targets.extend(rules.system_roots());
        }
        let job = Job::start(targets.clone(), custom, None);
        let scan = loop {
            if let Some(scan) = job.try_finish() {
                break scan;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let mut app = App::new(
            rules,
            targets,
            custom,
            None,
            Palette {
                truecolor: true,
                mono: false,
            },
        );
        app.finish(scan);
        app.tick = 100;
        println!("{}", screen(&mut app, 150, 44));
        app.cat = 1;
        app.refresh_rows();
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Down);
        println!("{}", screen(&mut app, 150, 44));
        press(&mut app, KeyCode::Char('g'));
        println!("{}", screen(&mut app, 150, 44));
    }

    #[test]
    fn deleting_updates_the_tree_and_totals() {
        let (root, mut app) = fixture_app();
        let target = root
            .path()
            .canonicalize()
            .unwrap()
            .join("site/node_modules");
        let before = app.scan.as_ref().unwrap().scanned_bytes();
        app.clean(
            Method::Delete,
            vec![Target {
                path: target.clone(),
                size: 3 << 20,
                permanent: false,
            }],
        );
        assert!(!target.exists());
        let after = app.scan.as_ref().unwrap().scanned_bytes();
        assert!(after + (3 << 20) <= before, "{before} -> {after}");
        let report = app.report.as_ref().unwrap();
        assert!(report.group(Category::Developer).items.is_empty());
    }

    #[test]
    fn duplicates_view_draws_and_keeps_one_copy() {
        let root = tempfile::TempDir::new().unwrap();
        let path = root.path().canonicalize().unwrap();
        let movie: Vec<u8> = (0..(2u32 << 20)).map(|i| (i % 251) as u8).collect();
        for copy in ["movie.mp4", "backup/movie.mp4", "old/movie (1).mp4"] {
            let file = path.join(copy);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, &movie).unwrap();
        }
        fs::write(path.join("other.bin"), vec![7u8; 2 << 20]).unwrap();
        let rules = Rules::new(None, Vec::new());
        let mut job = Job::start(vec![path.clone()], true, Some(rules.clone()));
        let scan = loop {
            if let Some(scan) = job.try_finish() {
                break scan;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let dupes = job.take_dupes().unwrap();
        let mut app = App::new(
            rules,
            vec![path.clone()],
            true,
            None,
            Palette {
                truecolor: true,
                mono: false,
            },
        );
        app.history = Some(root.path().join("history"));
        app.duplicates = true;
        app.dupe_job = Some(dupes);
        app.finish(scan);
        // Still searching: the entry is there and drawing it is fine.
        app.cat = app.order.len();
        app.refresh_rows();
        screen(&mut app, 120, 36);
        while app.dupe_job.is_some() {
            app.poll_job();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(app.dupes.as_ref().unwrap().groups.len(), 1);

        let text = screen(&mut app, 120, 36);
        assert!(text.contains("Duplicates"), "{text}");
        assert!(text.contains("movie.mp4"), "{text}");
        assert!(text.contains("3 copies"), "{text}");
        let compact = screen(&mut app, 94, 14);
        assert!(compact.contains("One copy always stays."), "{compact}");
        assert!(compact.contains("wasted  copies"), "{compact}");

        // Into the list, open the set and mark every copy one by one.
        press(&mut app, KeyCode::Enter);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.rows.len(), 4);
        for _ in 0..3 {
            press(&mut app, KeyCode::Down);
            let row = app.current_row().cloned().unwrap();
            app.toggle_mark();
            app.set_selected(app.rows.iter().position(|r| r.path == row.path).unwrap());
        }
        assert_eq!(app.marks.len(), 2, "the last copy cannot be marked");
        for (width, height) in [(150, 44), (100, 30), (80, 24), (60, 16), (30, 8)] {
            screen(&mut app, width, height);
        }
        if std::env::var_os("LLA_SCAN_SHOW").is_some() {
            println!("{}", screen(&mut app, 120, 30));
        }

        // Even when every copy gets marked some other way, cleaning keeps one.
        app.marks.clear();
        for copy in &app.dupes.as_ref().unwrap().groups[0].paths.clone() {
            app.marks.insert(
                copy.clone(),
                Mark {
                    size: 2 << 20,
                    permanent: false,
                },
            );
        }
        app.ask_clean(Method::Delete);
        let Some(Modal::Confirm { targets, .. }) = &app.modal else {
            panic!("no confirmation");
        };
        assert_eq!(targets.len(), 2);
        let targets: Vec<Target> = targets
            .iter()
            .map(|target| Target {
                path: target.path.clone(),
                size: target.size,
                permanent: target.permanent,
            })
            .collect();
        app.modal = None;
        app.clean(Method::Delete, targets);
        assert!(path.join("backup/movie.mp4").exists());
        assert!(app.dupes.as_ref().unwrap().groups.is_empty());
        screen(&mut app, 120, 36);

        // 'a' marks all but the first copy.
        app.dupes = Some(Duplicates {
            incomplete: false,
            groups: vec![super::super::dupes::Group {
                digest: [0; 32],
                size: 10,
                paths: vec![path.join("a"), path.join("b"), path.join("c")],
            }],
        });
        app.marks.clear();
        app.refresh_rows();
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(
            app.marks.keys().cloned().collect::<Vec<_>>(),
            vec![path.join("b"), path.join("c")]
        );
    }

    #[test]
    fn rgb_falls_back_to_256_colours() {
        assert_eq!(ansi256((0, 0, 0)), 16);
        assert_eq!(ansi256((255, 255, 255)), 231);
        assert_eq!(ansi256((255, 0, 0)), 196);
        assert!((232..=255).contains(&ansi256((128, 128, 128))));
    }
}
