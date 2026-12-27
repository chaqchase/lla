//! A one-directory view over the finder's selection, preview and key handling.
//! Only real directory entries are actionable. Archive previews never produce
//! paths for the file-operation menu.
use super::*;
use dialoguer::{Confirm, Input, Select};
use lla_plugin_utils::transfer::{self, Identity, Mode};

pub(super) fn help(
    out: &mut impl Write,
    explorer: bool,
    width: usize,
    height: usize,
) -> io::Result<()> {
    let mut lines = vec![
        "Keyboard help · any key to return",
        "↑ ↓ / PgUp PgDn    Navigate",
        "Tab / Shift-Tab    Mark and step",
        "Ctrl-T             Toggle preview (120 columns)",
        "Ctrl-O / Ctrl-E    Open / edit",
        "Ctrl-Y             Copy selected paths",
        "F2                 Rename current entry",
        "Esc / Ctrl-C       Cancel",
    ];
    if explorer {
        lines.extend([
            "Enter / →          Enter folder",
            "← / Backspace      Parent when filter is empty",
            "Alt-← / Alt-→      Back / forward",
            "F3                 Copy, move, Trash, quarantine",
            "F4 / Shift-F4      Change sort / reverse",
            "F5                 Refresh",
            "Enter on a file    Finish with selection",
        ]);
    } else {
        lines.extend([
            "Enter              Pick selected paths",
            "Ctrl-F             Files / folders / contents",
            "F3                 Expand text search limits",
            "Ctrl-G / Alt-G     First / last",
        ]);
    }
    lines.push("Filter             'exact ^prefix suffix$ !exclude");
    queue!(out, cursor::Hide, terminal::Clear(ClearType::All))?;
    let ui = palette::current();
    for (i, line) in lines.into_iter().take(height).enumerate() {
        queue!(
            out,
            cursor::MoveTo(0, i as u16),
            Print(tint(
                fit(line, width),
                if i == 0 { ui.accent } else { ui.text }
            ))
        )?;
    }
    out.flush()
}

#[derive(Default, Clone, Copy)]
enum Sort {
    #[default]
    Name,
    Size,
    Modified,
}

struct Item {
    entry: FileEntry,
    size: u64,
    modified: Option<std::time::SystemTime>,
}

struct Browser {
    root: PathBuf,
    canonical_root: PathBuf,
    current: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    sort: Sort,
    reverse: bool,
    items: Vec<Item>,
}

enum Go {
    Back,
    Forward,
    Open(PathBuf),
}

impl Browser {
    fn new(root: PathBuf) -> io::Result<Self> {
        Ok(Self {
            canonical_root: root.canonicalize()?,
            current: root.clone(),
            root,
            back: vec![],
            forward: vec![],
            sort: Sort::default(),
            reverse: false,
            items: vec![],
        })
    }

    fn load(&self, folder: &Path, opts: &FuzzyLister) -> io::Result<Vec<Item>> {
        let path = folder;
        let rel = path.strip_prefix(&self.root).map_err(io::Error::other)?;
        if path.canonicalize()? != self.canonical_root.join(rel)
            || !path.is_dir()
            || (path != self.root && opts.navigation.as_ref().is_some_and(|allow| !allow(path)))
        {
            return Err(io::Error::other(
                "Folder changed or outside the navigation scope",
            ));
        }
        let mut out = Vec::new();
        let git = opts.respect_gitignore;
        for item in WalkBuilder::new(path)
            .hidden(false)
            .max_depth(Some(1))
            .follow_links(false)
            .git_ignore(git)
            .git_global(git)
            .git_exclude(git)
            .ignore(git)
            .parents(git)
            .require_git(false)
            .build()
        {
            let item = item.map_err(io::Error::other)?;
            if item.depth() == 0 || git && item.file_name() == ".git" {
                continue;
            }
            let path = item.path();
            let dir = item.file_type().is_some_and(|kind| kind.is_dir());
            let show = if dir {
                opts.navigation.as_ref().is_none_or(|allow| allow(path))
            } else {
                opts.selection
                    .as_ref()
                    .is_none_or(|accept| accept(path, false))
            };
            if !show {
                continue;
            }
            let meta = path.symlink_metadata()?;
            let entry = if dir {
                FileEntry::folder(path.to_owned(), folder)
            } else {
                FileEntry::new(path.to_owned(), folder)
            };
            out.push(Item {
                entry,
                size: meta.len(),
                modified: meta.modified().ok(),
            });
        }
        Ok(out)
    }

    fn go(&mut self, to: Go, opts: &FuzzyLister, app: &mut App) -> io::Result<()> {
        let next = match &to {
            Go::Back => self.back.last(),
            Go::Forward => self.forward.last(),
            Go::Open(path) => Some(path),
        }
        .ok_or_else(|| io::Error::other("No more history"))?
        .clone();
        let items = self.load(&next, opts)?;
        let old = std::mem::replace(&mut self.current, next);
        match to {
            Go::Open(_) => {
                self.back.push(old);
                self.forward.clear();
            }
            Go::Back => {
                self.back.pop();
                self.forward.push(old);
            }
            Go::Forward => {
                self.forward.pop();
                self.back.push(old);
            }
        }
        self.items = items;
        app.query = LineEditor::default();
        app.status = None;
        self.sort(app, true);
        Ok(())
    }

    fn refresh(&mut self, opts: &FuzzyLister, app: &mut App) -> io::Result<()> {
        let next = self.load(&self.current, opts);
        self.items = vec![];
        app.preview = None;
        app.preview_pending = None;
        let marks = std::mem::take(&mut app.results.marked);
        app.results.marked = marks.into_iter().filter(|p| app.actionable(p)).collect();
        match next {
            Ok(items) => self.items = items,
            Err(error) => {
                self.filter(app, true);
                return Err(error);
            }
        }
        self.sort(app, false);
        Ok(())
    }

    fn sort(&mut self, app: &mut App, reset: bool) {
        self.items.sort_by(|a, b| {
            b.entry.folder.cmp(&a.entry.folder).then_with(|| {
                let order = match self.sort {
                    Sort::Name => Ordering::Equal,
                    Sort::Size => b.size.cmp(&a.size),
                    Sort::Modified => b.modified.cmp(&a.modified),
                }
                .then_with(|| a.entry.rel_lower.cmp(&b.entry.rel_lower))
                .then_with(|| a.entry.path.cmp(&b.entry.path));
                if self.reverse {
                    order.reverse()
                } else {
                    order
                }
            })
        });
        self.filter(app, reset);
    }

    fn filter(&self, app: &mut App, reset: bool) {
        let sort = match self.sort {
            Sort::Name => "name",
            Sort::Size => "size",
            Sort::Modified => "modified",
        };
        let rel = self
            .current
            .strip_prefix(&self.root)
            .unwrap_or(&self.current);
        let crumbs = std::iter::once(display_path(&self.root))
            .chain(rel.iter().map(|seg| display_path(Path::new(seg))))
            .collect::<Vec<_>>()
            .join(" › ");
        app.explorer = Some(format!(
            " {sort}{}  ·  {crumbs}",
            if self.reverse { " (reverse)" } else { "" }
        ));
        app.total = self.items.len();
        app.parsed = Query::parse(&app.query.text);
        let mut buf = vec![];
        let mut matcher = app.matcher.borrow_mut();
        let rows: Vec<_> = self
            .items
            .iter()
            .filter(|item| {
                app.parsed
                    .score(&item.entry, &mut matcher, &mut buf, true)
                    .is_some()
            })
            .map(|item| Row {
                entry: item.entry.clone(),
                hit: None,
            })
            .collect();
        let count = rows.len();
        app.results.set(rows, count, reset);
    }
}

fn menu(app: &App, current: &Path) -> std::result::Result<String, String> {
    let paths = transfer::unique_sources(app.target_paths()).map_err(|e| e.to_string())?;
    if paths.is_empty() {
        return Err("No actionable selection. Filtered folders are navigation only.".into());
    }
    let choices = [
        "Cancel",
        "Copy…",
        "Move…",
        "Move to system Trash…",
        "Quarantine (restore with lla scan)…",
    ];
    let choice = Select::new()
        .with_prompt(format!("{} selected item(s)", paths.len()))
        .items(&choices)
        .default(0)
        .interact_opt()
        .map_err(|e| e.to_string())?
        .unwrap_or(0);
    if choice == 0 {
        return Ok("Canceled".into());
    }
    if choice != 1 {
        for path in &paths {
            crate::scan::protect_for_removal(path)?;
        }
    }
    if choice <= 2 {
        let target: String = Input::new()
            .with_prompt("Destination folder (relative to this folder, empty to cancel)")
            .allow_empty(true)
            .interact_text()
            .map_err(|e| e.to_string())?;
        if target.is_empty() {
            return Ok("Canceled".into());
        }
        let folder = current.join(target);
        let pairs = paths
            .into_iter()
            .map(|src| {
                let name = src.file_name().ok_or("Invalid source")?;
                let dest = folder.join(name);
                Ok((src, dest))
            })
            .collect::<std::result::Result<Vec<_>, String>>()?;
        let mode = if choice == 1 { Mode::Copy } else { Mode::Move };
        let count = transfer::interactive_checked(
            pairs,
            mode,
            crate::scan::protect_for_removal,
            |_, _| Ok(()),
        )?;
        return Ok(if count == 0 {
            "No items transferred".into()
        } else {
            format!("{mode:?} completed for {count} item(s)")
        });
    }
    let quarantine = choice == 4;
    let mut verified = Vec::new();
    for path in &paths {
        let id = Identity::read(path).map_err(|e| e.to_string())?;
        let resolved = transfer::resolve(path).map_err(|e| e.to_string())?;
        eprintln!(
            "{resolved:?} → {}",
            if quarantine {
                "managed quarantine"
            } else {
                "system Trash"
            }
        );
        verified.push((resolved, id));
    }
    if !Confirm::new()
        .with_prompt(format!(
            "{} {} item(s)?",
            if quarantine { "Quarantine" } else { "Trash" },
            verified.len()
        ))
        .default(false)
        .interact()
        .map_err(|e| e.to_string())?
    {
        return Ok("Canceled".into());
    }
    let mut status = String::new();
    for (i, (path, id)) in verified.into_iter().enumerate() {
        id.validate(&path)
            .map_err(|e| format!("{i} completed. {e}"))?;
        status = crate::scan::remove_for_explorer(&path, quarantine)
            .map_err(|e| format!("{i} completed. {e}"))?;
        eprintln!("{path:?} · {status}");
    }
    Ok(if paths.len() == 1 {
        status
    } else {
        format!("{} completed. See lla scan --history", paths.len())
    })
}

pub(super) fn run(options: &FuzzyLister, root: PathBuf) -> Result<Vec<PathBuf>> {
    let mut browser = Browser::new(root)?;
    let (sender, requests) = unbounded();
    let (done, previews) = unbounded();
    let mut app = App::new(
        options.show_icons,
        SearchMode::Files,
        unbounded().0,
        Arc::new(AtomicU64::new(0)),
        sender,
    );
    app.selection = options.selection.clone();
    app.indexing_done = true;
    browser.refresh(options, &mut app)?;
    preview::spawn_worker(
        requests,
        done,
        None,
        app.selection.clone(),
        options.respect_gitignore,
    );
    preview::warm_up();
    let mut session = TerminalSession::enter()?;
    let mut dirty = true;
    loop {
        while let Ok(shown) = previews.try_recv() {
            app.show_preview(shown);
            dirty = true;
        }
        if app.expire_status() {
            dirty = true;
        }
        if dirty {
            app.draw(&mut session.out)?;
            dirty = false;
        }
        if !event::poll(Duration::from_millis(POLL_INTERVAL_MS))? {
            continue;
        }
        dirty = true;
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        if !app.help && matches!(app.mode, InputMode::Normal) {
            let alt = key.modifiers.contains(KeyModifiers::ALT);
            let folder = app
                .selected_entry()
                .filter(|e| e.folder)
                .map(|e| e.path.clone());
            let nav = match key.code {
                KeyCode::Left if alt => Some(Go::Back),
                KeyCode::Right if alt => Some(Go::Forward),
                KeyCode::Enter if folder.is_some() => folder.map(Go::Open),
                KeyCode::Right if app.query.text.is_empty() && folder.is_some() => {
                    folder.map(Go::Open)
                }
                KeyCode::Left | KeyCode::Backspace if app.query.text.is_empty() => {
                    if browser.current == browser.root {
                        app.set_status("At the starting folder");
                        continue;
                    }
                    browser.current.parent().map(|p| Go::Open(p.to_owned()))
                }
                KeyCode::F(3) => {
                    app.placed = None;
                    session.suspend()?;
                    let status = menu(&app, &browser.current);
                    session.resume()?;
                    app.set_status(status.unwrap_or_else(|e| format!("Action unavailable: {e}")));
                    if let Err(e) = browser.refresh(options, &mut app) {
                        app.set_status(e.to_string());
                    }
                    continue;
                }
                KeyCode::F(4) => {
                    if key.modifiers.contains(KeyModifiers::SHIFT) {
                        browser.reverse = !browser.reverse;
                    } else {
                        browser.sort = match browser.sort {
                            Sort::Name => Sort::Size,
                            Sort::Size => Sort::Modified,
                            Sort::Modified => Sort::Name,
                        };
                    }
                    browser.sort(&mut app, false);
                    continue;
                }
                KeyCode::F(5) => {
                    if let Err(e) = browser.refresh(options, &mut app) {
                        app.set_status(e.to_string());
                    }
                    continue;
                }
                KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    app.set_status("Type to filter this folder");
                    continue;
                }
                _ => None,
            };
            if let Some(to) = nav {
                if let Err(e) = browser.go(to, options, &mut app) {
                    app.set_status(e.to_string());
                }
                continue;
            }
        }
        let mut refresh = matches!(app.mode, InputMode::Rename(_)) && key.code == KeyCode::Enter;
        match app.handle_key(key) {
            Action::None | Action::Redraw => {}
            Action::Search => browser.filter(&mut app, true),
            Action::Accept => return Ok(app.accept()),
            Action::Cancel => return Ok(vec![]),
            Action::Edit(paths, line) => {
                session.suspend()?;
                app.placed = None;
                let edited =
                    open_in_editor(&paths, line, options.config.listers.fuzzy.editor.as_deref());
                session.resume()?;
                if let Err(e) = edited {
                    app.set_status(e.to_string());
                }
                refresh = true;
            }
        }
        if refresh {
            if let Err(e) = browser.refresh(options, &mut app) {
                app.set_status(e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn setup() -> (FuzzyLister, App) {
        let opts = FuzzyLister::new(
            crate::config::Config::default(),
            false,
            false,
            SearchMode::Files,
        )
        .explore();
        let mut app = App::new(
            false,
            SearchMode::Files,
            unbounded().0,
            Arc::new(AtomicU64::new(0)),
            unbounded().0,
        );
        app.indexing_done = true;
        (opts, app)
    }

    #[test]
    fn scoped_navigation_marks_and_filters() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join("src");
        fs::create_dir(&folder).unwrap();
        fs::create_dir(root.join("excluded")).unwrap();
        fs::write(folder.join("note.md"), "").unwrap();
        fs::write(folder.join("hello.rs"), "").unwrap();
        fs::write(folder.join("foo.rs"), "abc").unwrap();
        let (opts, mut app) = setup();
        let opts = opts
            .with_selection(Arc::new(|p, _| p.extension().is_some_and(|s| s == "rs")))
            .with_navigation(Arc::new(|p| !p.ends_with("excluded")));
        app.selection = opts.selection.clone();
        let mut state = Browser::new(root.to_owned()).unwrap();
        state.refresh(&opts, &mut app).unwrap();
        assert_eq!(app.results.items.len(), 1);
        assert!(
            app.accept().is_empty(),
            "Navigation-only folder cannot be selected"
        );
        state.go(Go::Open(folder.clone()), &opts, &mut app).unwrap();
        assert_eq!(app.results.items.len(), 2);
        state.sort = Sort::Size;
        state.sort(&mut app, true);
        assert_eq!(app.selected_entry().unwrap().name(), "foo.rs");
        app.query = LineEditor::with_text("hello".into());
        state.filter(&mut app, true);
        assert_eq!(app.results.items.len(), 1);
        app.toggle_mark();
        state.go(Go::Back, &opts, &mut app).unwrap();
        assert_eq!(app.accept(), [folder.join("hello.rs")]);
        state.go(Go::Forward, &opts, &mut app).unwrap();
        assert!(app.query.text.is_empty());
        assert!(app.explorer.as_ref().unwrap().contains(" › src"));
        assert!(state
            .go(Go::Open(root.join("excluded")), &opts, &mut app)
            .is_err());
        assert!(state
            .go(Go::Open(root.parent().unwrap().to_owned()), &opts, &mut app)
            .is_err());
        assert_eq!(state.current, folder);
    }

    #[test]
    fn rename_or_cancel_keeps_descendant_selections_consistent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join("before");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("child"), "contents").unwrap();
        let (opts, mut app) = setup();
        let mut state = Browser::new(root.to_owned()).unwrap();
        state.refresh(&opts, &mut app).unwrap();
        state.go(Go::Open(folder.clone()), &opts, &mut app).unwrap();
        app.toggle_mark();
        state.go(Go::Back, &opts, &mut app).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.handle_key(key(KeyCode::F(2)));
        assert!(matches!(app.mode, InputMode::Rename(_)), "{:?}", app.status);
        app.handle_key(key(KeyCode::Esc));
        assert!(folder.exists());
        app.handle_key(key(KeyCode::F(2)));
        app.rename_selected("after");
        state.refresh(&opts, &mut app).unwrap();
        assert_eq!(app.accept(), [root.join("after/child")]);
        assert!(app.selected_entry().unwrap().folder);
    }
}
