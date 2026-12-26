//! Filesystem events are hints. Re-select a bounded view after each burst.
use super::{
    args::{Args, OutputMode},
    file_utils::{self, Listing},
};
use crate::{
    config::Config,
    error::{LlaError, Result},
    formatter::serializable::to_serializable,
    plugin::PluginManager,
};
use crossterm::{
    cursor,
    event::{self, Event, KeyCode, KeyModifiers},
    execute, terminal,
};
use notify::{RecursiveMode, Watcher};
use serde_json::json;
use std::{
    collections::BTreeMap,
    io::{self, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant, SystemTime},
};

#[derive(PartialEq)]
struct Stamp {
    time: Option<SystemTime>,
    size: u64,
    inode: u64,
    git: Option<String>,
    fields: BTreeMap<String, String>,
}
type Frame = BTreeMap<String, Stamp>;
fn frame(list: &Listing) -> Frame {
    list.entries
        .iter()
        .map(|e| {
            let path = Path::new(&e.path);
            let meta = e.metadata.as_ref();
            let git = list
                .changes
                .files
                .get(path)
                .map(|c| format!("{} {}", c.xy, c.label()))
                .or_else(|| list.changes.status(path));
            (
                e.path.clone(),
                Stamp {
                    time: path.symlink_metadata().and_then(|m| m.modified()).ok(),
                    size: meta.map_or(0, |m| m.size),
                    inode: meta.map_or(0, |m| m.inode),
                    git,
                    fields: e
                        .custom_fields
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                },
            )
        })
        .collect()
}

struct Screen;
impl Screen {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(io::stdout(), terminal::EnterAlternateScreen, cursor::Hide)?;
        Ok(guard)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(io::stdout(), cursor::Show, terminal::LeaveAlternateScreen);
        let _ = terminal::disable_raw_mode();
    }
}
fn draw(text: &str, status: &str, scroll: &mut usize) -> Result<()> {
    let (_, height) = terminal::size()?;
    let lines = height.saturating_sub(2) as usize;
    *scroll = (*scroll).min(text.lines().count().saturating_sub(lines));
    let mut out = io::stdout().lock();
    execute!(
        out,
        cursor::MoveTo(0, 0),
        terminal::Clear(terminal::ClearType::All)
    )?;
    write!(out, "watch · ↑/↓ scroll · q quit\r\n{status}\r\n")?;
    for row in text.lines().skip(*scroll).take(lines) {
        write!(out, "{row}\r\n")?
    }
    out.flush()?;
    Ok(())
}

fn diff(old: &Frame, new: &Frame, first: bool) -> Vec<(&'static str, String, Option<String>)> {
    let mut removed: BTreeMap<_, _> = old.iter().filter(|(p, _)| !new.contains_key(*p)).collect();
    let mut ids: BTreeMap<u64, _> = removed
        .iter()
        .filter(|(_, v)| v.inode != 0)
        .map(|(p, v)| (v.inode, *p))
        .collect();
    let mut result = Vec::new();
    for (path, value) in new {
        let mut from = None;
        let what = match old.get(path) {
            Some(v) if v == value => continue,
            Some(_) => "change",
            None if first => "initial",
            None => {
                if let Some(prev) = ids.remove(&value.inode) {
                    removed.remove(prev);
                    from = Some(prev.clone());
                    "rename"
                } else {
                    "add"
                }
            }
        };
        result.push((what, path.clone(), from));
    }
    for p in removed.keys() {
        result.push(("remove", (*p).clone(), None))
    }
    result
}

#[cfg(unix)]
fn pipe_closed() -> bool {
    let mut fd = libc::pollfd {
        fd: libc::STDOUT_FILENO,
        events: libc::POLLOUT,
        revents: 0,
    };
    // SAFETY: one valid descriptor in a live pollfd, no blocking or retained pointers.
    unsafe {
        libc::poll(&mut fd, 1, 0) > 0
            && fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
    }
}
#[cfg(not(unix))]
fn pipe_closed() -> bool {
    false
}

pub fn run(a: &Args, c: &Config, plugins: &mut PluginManager) -> Result<()> {
    let stream = a.output_mode == OutputMode::Ndjson;
    let watched_path = std::path::absolute(&a.directory)?;
    let root = watched_path.as_path();
    let (tx, rx) = mpsc::sync_channel(1);
    let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        if e.as_ref()
            .is_ok_and(|e| matches!(e.kind, notify::EventKind::Access(_)))
        {
            return;
        }
        let _ = tx.try_send(());
    })
    .ok();
    let recursive = a.tree_format || a.recursive_format || a.changed;
    let polling = std::env::var_os("LLA_WATCH_POLL").is_some()
        || !watcher.as_mut().is_some_and(|w| {
            w.watch(
                root,
                if recursive {
                    RecursiveMode::Recursive
                } else {
                    RecursiveMode::NonRecursive
                },
            )
            .is_ok()
        });
    if polling {
        watcher = None;
        eprintln!("watch: polling for changes")
    }
    let _screen = if stream { None } else { Some(Screen::enter()?) };
    let mut initial = true;
    let mut old = Frame::new();
    let mut scroll = 0;
    let mut previous_text = String::new();
    loop {
        plugins.reset_listing_cache();
        let listing = match file_utils::collect(a, c, plugins, &mut Default::default()) {
            Ok(data) if !a.strict || !data.incomplete => data,
            outcome => {
                let err = outcome
                    .err()
                    .unwrap_or_else(|| LlaError::Other("Incomplete listing".into()));
                if stream {
                    println!("{}", json!({"event":"error","message":err.to_string()}))
                }
                return Err(err);
            }
        };
        let current = frame(&listing);
        let events = diff(&old, &current, initial);
        let status = events
            .iter()
            .take(3)
            .map(|(event, path, from)| {
                format!(
                    "{event} {}{path}",
                    from.as_ref().map(|p| format!("{p} → ")).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join(" · ");
        if stream {
            let by_path: BTreeMap<_, _> = listing.entries.iter().map(|e| (&e.path, e)).collect();
            for (event, path, from) in &events {
                let entry = by_path.get(path).map(|e| {
                    if let Some(change) = listing
                        .changes
                        .files
                        .get(Path::new(path))
                        .filter(|_| a.changed)
                    {
                        json!(crate::formatter::json::change(e, change))
                    } else {
                        json!(to_serializable(e, listing.changes.status(Path::new(path))))
                    }
                });
                println!(
                    "{}",
                    json!({"event":event,"path":path,"previous_path":from,"entry":entry})
                );
            }
            if initial || !events.is_empty() || listing.incomplete {
                println!(
                    "{}",
                    json!({"event":"resync","count":current.len(),"complete":!listing.incomplete})
                )
            }
            io::stdout().flush()?;
        } else if initial || !events.is_empty() {
            previous_text = file_utils::render(a, c, plugins, &listing)?;
            draw(&previous_text, &status, &mut scroll)?;
        }
        initial = false;
        old = current;
        let interval = if polling {
            850
        } else if a.changed || a.git_format {
            1800
        } else {
            5000
        };
        let next = Instant::now() + Duration::from_millis(interval);
        loop {
            let wait = next.saturating_duration_since(Instant::now());
            if wait.is_zero() {
                break;
            }
            if stream && pipe_closed() {
                return Ok(());
            }
            if !stream {
                if event::poll(wait.min(Duration::from_millis(100)))? {
                    match event::read()? {
                        Event::Key(k) => match k.code {
                            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                                return Ok(())
                            }
                            KeyCode::Up => scroll = scroll.saturating_sub(1),
                            KeyCode::Down => scroll += 1,
                            _ => continue,
                        },
                        Event::Resize(_, _) => {}
                        _ => continue,
                    }
                    draw(&previous_text, &status, &mut scroll)?;
                }
            } else if watcher.is_none() {
                std::thread::sleep(wait.min(Duration::from_millis(400)));
                continue;
            }
            let signal = if stream {
                rx.recv_timeout(wait.min(Duration::from_millis(400)))
                    .is_ok()
            } else {
                rx.try_recv().is_ok()
            };
            if signal {
                std::thread::sleep(Duration::from_millis(100));
                let _ = rx.try_recv();
                break;
            }
        }
        if !root.exists() {
            if stream {
                println!(
                    "{}",
                    json!({"event":"error","message":"Watch root disappeared"})
                )
            }
            return Err(LlaError::Other("Watch root disappeared".into()));
        }
    }
}
