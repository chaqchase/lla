//! `lla scan`: find out what is filling the disk and clean it up.

mod baseline;
mod clean;
mod history;
mod options;
mod safety;
pub(crate) use options::{command, ScanOptions};
pub(crate) use safety::{protect_for_removal, remove_for_explorer};
mod disk;
mod dupes;
pub(crate) mod format;
mod model;
mod rules;
mod tui;
mod walk;

use crate::error::{LlaError, Result};
use crate::theme::palette::{self, Tone};
use crate::theme::report as ui;
use colored::Colorize;
use dupes::Duplicates;
use model::{Report, Scan};
use parking_lot::Mutex;
use rules::{Category, Rules, Safety};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use walk::Progress;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RootPhase {
    Waiting,
    Scanning,
    Done(u64),
}

/// A scan running on a background thread.
pub(crate) struct Job {
    pub progress: Arc<Progress>,
    pub roots: Arc<Mutex<Vec<(PathBuf, RootPhase)>>>,
    pub started: Instant,
    rx: crossbeam_channel::Receiver<Scan>,
    dupes: Option<DupeJob>,
}

/// The duplicate search that runs on the same thread once the scan is done.
pub(crate) struct DupeJob {
    pub progress: Arc<dupes::Progress>,
    rx: crossbeam_channel::Receiver<Duplicates>,
}

impl DupeJob {
    /// The result once it is ready. A search that stopped without one, because
    /// it was cancelled or failed, counts as finding nothing.
    pub fn try_finish(&self) -> Option<Duplicates> {
        match self.rx.try_recv() {
            Ok(found) => Some(found),
            Err(crossbeam_channel::TryRecvError::Disconnected) => Some(Duplicates {
                groups: Vec::new(),
                incomplete: true,
            }),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
        }
    }

    pub fn cancel(&self) {
        self.progress.cancel();
    }
}

impl Job {
    /// With `duplicates`, the rules decide which files are worth comparing.
    pub fn start(targets: Vec<PathBuf>, custom: bool, duplicates: Option<Rules>) -> Self {
        let progress = Arc::new(Progress::default());
        let roots = Arc::new(Mutex::new(
            targets
                .iter()
                .map(|path| (path.clone(), RootPhase::Waiting))
                .collect::<Vec<_>>(),
        ));
        let (tx, rx) = crossbeam_channel::bounded(1);
        let (dupe_tx, dupe_rx) = crossbeam_channel::bounded(1);
        let dupe_progress = Arc::new(dupes::Progress::default());
        let started = Instant::now();
        let dupes = duplicates.is_some().then(|| DupeJob {
            progress: Arc::clone(&dupe_progress),
            rx: dupe_rx,
        });
        {
            let progress = Arc::clone(&progress);
            let roots = Arc::clone(&roots);
            std::thread::spawn(move || {
                let mut scanned = Vec::new();
                for (index, path) in targets.iter().enumerate() {
                    roots.lock()[index].1 = RootPhase::Scanning;
                    let node = walk::scan(path, &progress);
                    roots.lock()[index].1 = RootPhase::Done(node.size);
                    scanned.push((path.clone(), node));
                }
                let volume = targets.first().and_then(|path| disk::volume(path));
                let scan = Scan {
                    roots: scanned,
                    volume,
                    elapsed: started.elapsed(),
                    custom,
                };
                let candidates = duplicates
                    .filter(|_| !progress.cancelled())
                    .map(|rules| dupes::candidates(&scan, &rules));
                let _ = tx.send(scan);
                if let Some(candidates) = candidates {
                    let groups = dupes::find(candidates, &dupe_progress);
                    if !dupe_progress.cancelled() {
                        let _ = dupe_tx.send(Duplicates {
                            groups,
                            incomplete: dupe_progress
                                .incomplete
                                .load(std::sync::atomic::Ordering::Relaxed),
                        });
                    }
                }
            });
        }
        Self {
            progress,
            roots,
            started,
            rx,
            dupes,
        }
    }

    pub fn try_finish(&self) -> Option<Scan> {
        self.rx.try_recv().ok()
    }

    /// The duplicate search, which keeps running after the scan is handed over.
    pub fn take_dupes(&mut self) -> Option<DupeJob> {
        self.dupes.take()
    }

    pub fn cancel(&self) {
        self.progress.cancel();
        if let Some(dupes) = &self.dupes {
            dupes.cancel();
        }
    }
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

pub(crate) fn unreadable_hint() -> &'static str {
    if cfg!(target_os = "macos") {
        "grant your terminal Full Disk Access"
    } else if cfg!(windows) {
        "run as administrator"
    } else {
        "run with sudo"
    }
}

/// Same measurement and non-overlapping build roots as `lla scan`.
pub(crate) fn project_sizes(path: &Path) -> (u64, Vec<(PathBuf, u64)>, u64) {
    fn collect(path: &Path, node: &walk::Node, artifacts: &mut Vec<(PathBuf, u64)>) {
        if node.tag != 0 {
            artifacts.push((path.to_owned(), node.size));
            return;
        }
        for child in node.children.iter().filter(|child| child.dir) {
            collect(&path.join(&*child.name), child, artifacts);
        }
    }
    let tree = walk::scan(path, &Progress::default());
    let mut artifacts = Vec::new();
    collect(path, &tree, &mut artifacts);
    artifacts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    (tree.size, artifacts, tree.unreadable)
}

pub fn run(options: ScanOptions) -> Result<()> {
    if let Some(operation) = &options.operation {
        return history::manage(operation, options.json);
    }
    let mut rules = Rules::detect();
    safety::configure(&mut rules)?;
    for path in &options.pins {
        rules.pins.push(history::absolute(path)?);
    }
    let previous = options
        .compare
        .as_deref()
        .map(baseline::Baseline::load)
        .transpose()?;
    let (targets, custom) = match &options.path {
        Some(path) => {
            let path = Path::new(path);
            let resolved = path
                .canonicalize()
                .map_err(|error| LlaError::Other(format!("{}: {error}", path.display())))?;
            (vec![simplify(resolved)], true)
        }
        None => {
            let home = rules.home.clone().ok_or_else(|| {
                LlaError::Other("could not find your home folder; pass a path to scan".into())
            })?;
            let mut targets = vec![home];
            targets.extend(rules.system_roots());
            (targets, false)
        }
    };

    let interactive = !options.json
        && !options.report
        && options.save.is_none()
        && !options.remember
        && previous.is_none()
        && std::io::stdout().is_terminal()
        && std::io::stdin().is_terminal();
    if interactive {
        return tui::run(
            rules,
            targets,
            custom,
            options.duplicates,
            options.quarantine,
        );
    }

    let mut job = Job::start(targets, custom, options.duplicates.then(|| rules.clone()));
    let progress = !options.json && std::io::stderr().is_terminal();
    let scan = wait_with_spinner(&job, progress);
    let duplicates = job
        .take_dupes()
        .map(|dupes| wait_for_dupes(&dupes, progress));
    let report = model::build(&scan, &rules, now());
    let top = options.top;
    let usage = baseline::process(&scan, &report, &options, previous.as_ref())?;
    if options.json {
        print_json(&scan, &report, duplicates.as_ref(), top, &usage)
    } else {
        print_report(&scan, &report, &rules, duplicates.as_ref(), top);
        usage.print(top);
        Ok(())
    }
}

/// "1.2 GB of 4.0 GB" while comparing, or nothing during the quick first pass.
pub(crate) fn dupe_progress(progress: &dupes::Progress) -> Option<String> {
    use std::sync::atomic::Ordering::Relaxed;
    let total = progress.total.load(Relaxed);
    (total > 0).then(|| {
        format!(
            "{} of {}",
            format::size(progress.hashed.load(Relaxed).min(total)),
            format::size(total)
        )
    })
}

fn wait_for_dupes(job: &DupeJob, progress: bool) -> Duplicates {
    let spinner = progress.then(|| {
        let bar = indicatif::ProgressBar::new_spinner();
        bar.set_draw_target(indicatif::ProgressDrawTarget::stderr());
        bar.enable_steady_tick(Duration::from_millis(80));
        bar
    });
    loop {
        if let Some(found) = job.try_finish() {
            if let Some(bar) = spinner {
                bar.finish_and_clear();
            }
            return found;
        }
        if let Some(bar) = &spinner {
            let label = ui::label("Checking duplicates");
            bar.set_message(match dupe_progress(&job.progress) {
                Some(done) => format!("{label} · {}", ui::text(done)),
                None => label.to_string(),
            });
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `canonicalize` on Windows returns `\\?\C:\...`, which reads badly and trips up some tools.
fn simplify(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            if rest.as_bytes().get(1) == Some(&b':') {
                return PathBuf::from(rest);
            }
        }
    }
    path
}

fn wait_with_spinner(job: &Job, progress: bool) -> Scan {
    let spinner = progress.then(|| {
        let bar = indicatif::ProgressBar::new_spinner();
        bar.set_draw_target(indicatif::ProgressDrawTarget::stderr());
        bar.enable_steady_tick(Duration::from_millis(80));
        bar
    });
    loop {
        if let Some(scan) = job.try_finish() {
            if let Some(bar) = spinner {
                bar.finish_and_clear();
            }
            return scan;
        }
        if let Some(bar) = &spinner {
            let files = job
                .progress
                .files
                .load(std::sync::atomic::Ordering::Relaxed);
            let bytes = job
                .progress
                .bytes
                .load(std::sync::atomic::Ordering::Relaxed);
            bar.set_message(format!(
                "{} · {} files · {}",
                ui::label("Scanning"),
                ui::text(format::count(files)),
                ui::highlight(format::size(bytes))
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Category colors from the active theme, kept apart from each other when the
/// theme has enough hues.
pub(crate) fn category_tone(category: Category) -> Tone {
    static TONES: std::sync::OnceLock<Vec<Tone>> = std::sync::OnceLock::new();
    let tones = TONES.get_or_init(|| {
        let ui = palette::current();
        let mut tones = ui.distinct(&[
            (215.0, Tone::rgb(94, 145, 255)),
            (125.0, Tone::rgb(104, 211, 124)),
            (28.0, Tone::rgb(255, 153, 72)),
            (45.0, Tone::rgb(186, 168, 124)),
            (175.0, Tone::rgb(64, 201, 183)),
            (195.0, Tone::rgb(88, 196, 240)),
            (330.0, Tone::rgb(244, 114, 182)),
            (270.0, Tone::rgb(167, 124, 250)),
            (55.0, Tone::rgb(250, 204, 82)),
            (355.0, Tone::rgb(248, 93, 93)),
        ]);
        tones.push(ui.text.mix(ui.muted, 0.4));
        tones.push(ui.muted);
        tones
    });
    tones[category.index()]
}

fn scope_label(scan: &Scan, home: Option<&Path>) -> String {
    scan.roots
        .iter()
        .map(|(path, _)| format::tilde(path, home))
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_report(
    scan: &Scan,
    report: &Report,
    rules: &Rules,
    duplicates: Option<&Duplicates>,
    top: usize,
) {
    let home = rules.home.as_deref();
    let mut title = vec![ui::heading("lla scan"), ui::path(scope_label(scan, home))];
    if let Some(volume) = &scan.volume {
        if !volume.label.is_empty() {
            title.push(ui::muted(format::visible_text(&volume.label)));
        }
    }
    let mut lines = vec![ui::row(0, &title)];
    let total = scan
        .volume
        .as_ref()
        .map_or(scan.scanned_bytes(), |volume| volume.total);
    if let Some(volume) = &scan.volume {
        lines.push(ui::row(
            2,
            &[
                ui::text(format!(
                    "{} used of {}",
                    format::size(volume.used()),
                    format::size(volume.total)
                )),
                ui::highlight(format!("{} free", format::size(volume.free))),
                ui::muted(format!(
                    "{} full",
                    format::percent(volume.used(), volume.total)
                )),
            ],
        ));
    }

    // Keep the bar and its legend inside the terminal, even with wide paths above.
    let order = report.ordered();
    let width = ui::width();
    let cells = width.saturating_sub(2).min(64);
    let mut bar = String::from("  ");
    let mut filled = 0usize;
    let mut running = 0u64;
    for category in &order {
        running += report.group(*category).size;
        let end = if total == 0 {
            0
        } else {
            ((running as f64 / total as f64) * cells as f64).round() as usize
        }
        .min(cells);
        if end > filled {
            bar.push_str(
                &"█"
                    .repeat(end - filled)
                    .color(category_tone(*category).colored())
                    .to_string(),
            );
            filled = end;
        }
    }
    bar.push_str(&ui::muted("·".repeat(cells - filled)).to_string());
    lines.push(bar);
    if !order.is_empty() {
        lines.push(String::new());
    }

    for category in &order {
        let group = report.group(*category);
        let mut fields = vec![
            "■".color(category_tone(*category).colored()),
            ui::label(format!("{:<16}", scan.label(*category))),
            ui::text(format!("{:>9}", format::size(group.size))),
            ui::muted(format!("{:>4}", format::percent(group.size, total))),
        ];
        if group.safe > 0 {
            fields.push(ui::success(format!(
                "{} safe to clean",
                format::size(group.safe)
            )));
        }
        lines.push(ui::row(2, &fields));
    }

    let item_row = |bytes, path: &Path, detail: String| {
        let mut fields = vec![
            ui::highlight(format!("{:>9}", format::size(bytes))),
            ui::path(format::tilde(path, home)),
        ];
        // Wrap long explanations while keeping paths copyable.
        let room = width.saturating_sub(4);
        if format::width(&detail) <= room {
            fields.push(ui::muted(detail));
            ui::row(2, &fields)
        } else {
            let mut line = ui::row(2, &fields);
            for part in ui::wrap(&detail, room) {
                line.push_str(&format!("\n    {}", ui::muted(part)));
            }
            line
        }
    };
    let mut safe: Vec<(&rules::Category, &model::Item)> = Vec::new();
    let mut stale: Vec<(&rules::Category, &model::Item)> = Vec::new();
    for category in &Category::ALL {
        for item in &report.group(*category).items {
            if item.loose || item.protected {
                continue;
            }
            if item.safety == Safety::Safe {
                safe.push((category, item));
            } else if item.safety == Safety::Review && item.stale(report.now) {
                stale.push((category, item));
            }
        }
    }
    for (title, list, is_safe) in [
        ("Safe to clean", &mut safe, true),
        ("Untouched for 3+ months", &mut stale, false),
    ] {
        if list.is_empty() {
            continue;
        }
        list.sort_by_key(|(_, item)| std::cmp::Reverse(item.size));
        let amount = format::size(list.iter().map(|(_, item)| item.size).sum());
        let amount = if is_safe {
            ui::success(amount)
        } else {
            ui::warning(amount)
        };
        lines.push(String::new());
        lines.push(ui::row(0, &[ui::heading(title), amount]));
        for (category, item) in list.iter().take(top) {
            lines.push(item_row(
                item.size,
                &item.path,
                format!("{} · {}", scan.label(**category), item.reason),
            ));
        }
    }

    let inactive = report
        .group(Category::Developer)
        .items
        .iter()
        .filter_map(|item| {
            if item.protected || !item.stale(report.now) {
                return None;
            }
            scan.inactivity(&item.path, report.now)
                .map(|reason| (item, reason))
        })
        .take(top)
        .collect::<Vec<_>>();
    if !inactive.is_empty() {
        lines.push(String::new());
        for part in ui::wrap("Possibly inactive development environments", width) {
            lines.push(ui::heading(part).to_string());
        }
        for (item, why) in inactive {
            lines.push(item_row(
                item.size,
                &item.path,
                format!("{} · {} · {}", item.safety.label(), why, item.reason),
            ));
        }
    }
    let protected: Vec<_> = report
        .groups
        .iter()
        .flat_map(|group| &group.items)
        .filter(|item| item.protected && !item.loose)
        .collect();
    if !protected.is_empty() {
        lines.push(String::new());
        lines.push(ui::heading("Protected").to_string());
        for item in protected.iter().take(top) {
            let detail = scan.rebuild_hint(&item.path).map_or_else(
                || item.reason.to_string(),
                |hint| format!("{} · {hint}", item.reason),
            );
            lines.push(item_row(item.size, &item.path, detail));
        }
    }

    match duplicates {
        None => lines.push(ui::muted("Duplicate verification disabled.").to_string()),
        Some(d) if d.incomplete => {
            lines.push(ui::warning("Duplicate verification incomplete.").to_string())
        }
        _ => {}
    }
    if let Some(duplicates) = duplicates.filter(|found| !found.groups.is_empty()) {
        lines.push(String::new());
        lines.push(ui::row(
            0,
            &[
                ui::heading("Duplicates"),
                ui::warning(format!(
                    "{} in extra copies",
                    format::size(duplicates.wasted())
                )),
            ],
        ));
        for group in duplicates.groups.iter().take(top) {
            lines.push(item_row(
                group.wasted(),
                &group.paths[0],
                format!(
                    "{} copies of {}",
                    group.paths.len(),
                    format::size(group.size)
                ),
            ));
            const SHOWN: usize = 4;
            for copy in group.paths.iter().skip(1).take(SHOWN) {
                lines.push(format!("    {}", ui::path(format::tilde(copy, home))));
            }
            if group.paths.len() > SHOWN + 1 {
                lines.push(format!(
                    "    {}",
                    ui::muted(format!("and {} more", group.paths.len() - SHOWN - 1))
                ));
            }
        }
    }

    lines.push(String::new());
    let unreadable = scan.unreadable();
    if unreadable > 0 {
        let message = format!(
            "{} folders could not be read. To include them, {}.",
            format::count(unreadable),
            unreadable_hint()
        );
        for line in ui::wrap(&message, width) {
            lines.push(ui::warning(line).to_string());
        }
    }
    let summary = format!(
        "Scanned {} files ({}) in {:.1}s.",
        format::count(scan.files()),
        format::size(scan.scanned_bytes()),
        scan.elapsed.as_secs_f64()
    );
    for line in ui::wrap(&summary, width) {
        lines.push(ui::label(line).to_string());
    }
    for line in ui::wrap(
        "Run lla scan in a terminal to clean up interactively.",
        width,
    ) {
        lines.push(ui::muted(line).to_string());
    }
    println!("{}", lines.join("\n"));
}

fn print_json(
    scan: &Scan,
    report: &Report,
    duplicates: Option<&Duplicates>,
    top: usize,
    usage: &baseline::Results,
) -> Result<()> {
    use serde_json::json;
    let categories: Vec<_> = report
        .ordered()
        .into_iter()
        .map(|category| {
            let group = report.group(category);
            let items: Vec<_> = group
                .items
                .iter()
                .take(top)
                .map(|item| {
                    let inactivity = if !item.protected
                        && category == Category::Developer
                        && item.stale(report.now)
                    {
                        scan.inactivity(&item.path, report.now)
                    } else {
                        None
                    };
                    json!({
                        "path": item.path.to_string_lossy(),
                        "bytes": item.size,
                        "files": item.files,
                        "modified": item.newest,
                        "safety": item.safety.key(),
                        "reason": item.reason,
                        "rebuild":scan.rebuild_hint(&item.path),
                        "stale": item.stale(report.now),
                        "possibly_inactive": inactivity.is_some(),
                        "inactivity_reason": inactivity,
                        "protected": item.protected,
                        "loose_files": item.loose,
                        "label": item.label,
                    })
                })
                .collect();
            json!({
                "key": category.key(),
                "label": scan.label(category),
                "bytes": group.size,
                "safe_bytes": group.safe,
                "stale_bytes": group.stale,
                "item_count": group.items.len(),
                "items": items,
            })
        })
        .collect();
    let mut value = json!({
        "volume": scan.volume.as_ref().map(|volume| json!({
            "label": volume.label,
            "total": volume.total,
            "used": volume.used(),
            "free": volume.free,
        })),
        "roots": scan.roots.iter().map(|(path, _)| path.to_string_lossy()).collect::<Vec<_>>(),
        "scanned_bytes": scan.scanned_bytes(),
        "files": scan.files(),
        "unreadable_folders": scan.unreadable(),
        "elapsed_ms": scan.elapsed.as_millis() as u64,
        "safe_bytes": report.safe_total(),
        "duplicate_verification": match duplicates {None=>"disabled",Some(d) if d.incomplete=>"incomplete",Some(_)=>"complete"},
        "categories": categories,
    });
    if let Some(duplicates) = duplicates {
        value["duplicates"] = duplicates
            .groups
            .iter()
            .take(top)
            .map(|group| {
                json!({
                    "bytes": group.size,
                    "wasted_bytes": group.wasted(),
                    "paths": group.paths.iter().map(|p|p.to_string_lossy()).collect::<Vec<_>>(),
                })
            })
            .collect();
    }
    if let (Some(out), serde_json::Value::Object(extra)) =
        (value.as_object_mut(), serde_json::to_value(usage)?)
    {
        out.extend(extra);
    }
    let text =
        serde_json::to_string_pretty(&value).map_err(|error| LlaError::Other(error.to_string()))?;
    println!("{text}");
    Ok(())
}
