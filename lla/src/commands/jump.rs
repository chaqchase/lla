use crate::config::Config;
use crate::error::{LlaError, Result};
use crate::theme::report;
use dialoguer::Select;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, Deserialize, Clone)]
struct JumpStore {
    #[serde(default)]
    bookmarks: Vec<PathBuf>,
    #[serde(default)]
    history: Vec<PathBuf>,
    #[serde(default)]
    visits: std::collections::HashMap<PathBuf, u64>,
}

impl JumpStore {
    fn path() -> PathBuf {
        if let Some(dir) = std::env::var_os("LLA_JUMP_DIR").filter(|dir| !dir.is_empty()) {
            return PathBuf::from(dir).join("jump.json");
        }
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lla")
            .join("jump.json")
    }

    fn load() -> Self {
        let p = Self::path();
        if let Ok(s) = fs::read_to_string(&p) {
            if let Ok(store) = serde_json::from_str::<JumpStore>(&s) {
                return store;
            }
        }
        JumpStore::default()
    }

    fn save(&self) -> std::result::Result<(), String> {
        let p = Self::path();
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create dir: {}", e))?;
        }
        let s = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize store: {}", e))?;
        let mut tmp =
            tempfile::NamedTempFile::new_in(p.parent().unwrap()).map_err(|e| e.to_string())?;
        tmp.write_all(s.as_bytes()).map_err(|e| e.to_string())?;
        tmp.persist(&p).map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn canonicalize_best_effort(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

fn is_excluded(path: &Path, config: &Config) -> bool {
    let abs = canonicalize_best_effort(path);
    config.exclude_paths.iter().any(|ex| abs.starts_with(ex))
}

fn sanitize_list<'a>(list: impl IntoIterator<Item = &'a PathBuf>, config: &Config) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for p in list {
        if p.is_dir() && !is_excluded(p, config) {
            let abs = canonicalize_best_effort(p);
            if !out.iter().any(|q| q == &abs) {
                out.push(abs);
            }
        }
    }
    out
}

pub fn record_visit(dir: &str, config: &Config) {
    // Only interactive listings count as visits; scripts and pipes shouldn't
    // rewrite the history file on every run.
    if !std::io::stdout().is_terminal() {
        return;
    }
    let path = Path::new(dir);
    if !path.is_dir() {
        return;
    }
    if is_excluded(path, config) {
        return;
    }

    let mut store = JumpStore::load();
    let abs = canonicalize_best_effort(path);
    if store.history.first() == Some(&abs) {
        return;
    }
    // Remove existing entry if present and push front
    store.history.retain(|p| p != &abs);
    *store.visits.entry(abs.clone()).or_default() += 1;
    store.history.insert(0, abs);
    // Cap history length
    if store.history.len() > 500 {
        store.history.truncate(500);
        store
            .visits
            .retain(|p, _| store.history.contains(p) || store.bookmarks.contains(p));
    }
    let _ = store.save();
}

pub fn handle_jump(action: &crate::commands::args::JumpAction, config: &Config) -> Result<()> {
    match action {
        crate::commands::args::JumpAction::Prompt => prompt_and_print(config, None),
        crate::commands::args::JumpAction::Query(q) => prompt_and_print(config, Some(q)),
        crate::commands::args::JumpAction::Add(path) => add_bookmark(path, config),
        crate::commands::args::JumpAction::Remove(path) => remove_bookmark(path),
        crate::commands::args::JumpAction::List => list_entries(config),
        crate::commands::args::JumpAction::ClearHistory => clear_history(),
        crate::commands::args::JumpAction::Setup(shell) => {
            setup_shell_integration(shell.as_deref())
        }
    }
}

fn add_bookmark(path: &str, config: &Config) -> Result<()> {
    let p = Path::new(path);
    if !p.is_dir() {
        return Err(LlaError::Other(format!("Path does not exist: {}", path)));
    }
    if is_excluded(p, config) {
        return Err(LlaError::Other(format!(
            "Path is excluded by exclude_paths: {}",
            path
        )));
    }
    let mut store = JumpStore::load();
    let abs = canonicalize_best_effort(p);
    if !store.bookmarks.iter().any(|q| q == &abs) {
        store.bookmarks.push(abs);
    }
    store.save().map_err(|e| LlaError::Other(e.to_string()))?;
    Ok(())
}

fn remove_bookmark(path: &str) -> Result<()> {
    let p = Path::new(path);
    let abs = canonicalize_best_effort(p);
    let mut store = JumpStore::load();
    store.bookmarks.retain(|q| q != &abs);
    store.save().map_err(|e| LlaError::Other(e.to_string()))?;
    Ok(())
}

fn list_entries(config: &Config) -> Result<()> {
    let store = JumpStore::load();
    let bookmarks = sanitize_list(&store.bookmarks, config);
    let mut history = sanitize_list(&store.history, config);
    history.retain(|h| !bookmarks.contains(h));

    if bookmarks.is_empty() && history.is_empty() {
        println!("{}", report::heading("Jump"));
        println!(
            "  {}",
            report::muted("Add a bookmark with lla jump --add <path>.")
        );
    }
    if !bookmarks.is_empty() {
        println!("{}", report::heading("Bookmarks"));
        for path in &bookmarks {
            println!(
                "  {} {}",
                report::highlight("★"),
                report::path(report::plain(&path.to_string_lossy()))
            );
        }
    }
    if !history.is_empty() {
        if !bookmarks.is_empty() {
            println!();
        }
        println!("{}", report::heading("Recent directories"));
        for path in history {
            println!("  {}", report::path(report::plain(&path.to_string_lossy())));
        }
    }
    Ok(())
}

fn clear_history() -> Result<()> {
    let mut store = JumpStore::load();
    store.history.clear();
    store.visits.clear();
    store.save().map_err(|e| LlaError::Other(e.to_string()))?;
    Ok(())
}

fn prompt_and_print(config: &Config, query: Option<&str>) -> Result<()> {
    let store = JumpStore::load();
    let bookmarks = sanitize_list(&store.bookmarks, config);
    let mut history = sanitize_list(&store.history, config);
    history.retain(|h| !bookmarks.iter().any(|b| b == h));

    // Keep the strings returned to the shell free of styling and display escapes.
    let mut items: Vec<_> = bookmarks.iter().chain(&history).collect();

    if items.is_empty() {
        return Err(LlaError::Other(
            "No bookmarks or history yet. Add one with: lla jump --add <PATH>".to_string(),
        ));
    }

    if let Some(query) = query {
        let query = query.to_lowercase();
        items.retain(|p| p.to_string_lossy().to_lowercase().contains(&query));
        items.sort_by_key(|&p| {
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            (
                name != query,
                !bookmarks.contains(p),
                !name.starts_with(&query),
                std::cmp::Reverse(store.visits.get(p).copied().unwrap_or(0)),
                store
                    .history
                    .iter()
                    .position(|h| h == p)
                    .unwrap_or(usize::MAX),
            )
        });
        if items.is_empty() {
            return Err(LlaError::Other(
                "No matching bookmark or recent directory".into(),
            ));
        }
        if items.len() == 1 {
            println!("{}", items[0].display());
            return Ok(());
        }
    }
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(LlaError::Other("A terminal is required to choose among directories. Use a unique query or lla jump --list".into()));
    }
    // Interactive selection
    let _colors = report::picker_colors();
    let theme = report::dialog();
    let width = terminal_size::terminal_size_of(std::io::stderr())
        .map_or_else(report::width, |(w, _)| usize::from(w.0))
        .saturating_sub(8);
    let labels: Vec<_> = items
        .iter()
        .map(|p| {
            let marker = if bookmarks.contains(p) { "★ " } else { "  " };
            let path = report::plain(&p.to_string_lossy());
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            let full = format!("{} — {path}", report::plain(&name));
            if unicode_width::UnicodeWidthStr::width(full.as_str()) <= width && !name.is_empty() {
                format!("{marker}{full}")
            } else {
                format!("{marker}{}", crate::scan::format::fit_start(&path, width))
            }
        })
        .collect();
    let idx = Select::with_theme(&theme)
        .with_prompt("Jump to directory")
        .items(&labels)
        .default(0)
        .interact_opt()?;

    if let Some(i) = idx {
        println!("{}", items[i].display());
    }
    Ok(())
}

fn setup_shell_integration(shell_override: Option<&str>) -> Result<()> {
    use std::env;

    println!("{}", report::heading("Jump shell integration"));

    // Detect shell (override > env variables > SHELL)
    let shell = if let Some(s) = shell_override {
        s.to_string()
    } else if env::var("FISH_VERSION").is_ok() {
        "fish".to_string()
    } else if env::var("ZSH_VERSION").is_ok() {
        "zsh".to_string()
    } else if env::var("BASH_VERSION").is_ok() {
        "bash".to_string()
    } else {
        env::var("SHELL")
            .unwrap_or_default()
            .split('/')
            .next_back()
            .unwrap_or("unknown")
            .to_string()
    };

    match shell.as_str() {
        "bash" => setup_bash(),
        "zsh" => setup_zsh(),
        "fish" => setup_fish(),
        _ => {
            println!(
                "{}",
                report::field_with("Unsupported", shell, |s| report::warning(s))
            );
            println!("{}", report::field("Automatic", "Bash, Zsh and Fish"));
            println!(
                "{}",
                report::field("PowerShell", "Add this command to $PROFILE")
            );
            println!(
                "    {}",
                report::highlight("Invoke-Expression (& lla shell-init powershell | Out-String)")
            );
            Ok(())
        }
    }
}

fn setup_message(path: &str, installed: bool) {
    let status = if installed {
        "Installed"
    } else {
        "Already installed"
    };
    println!(
        "{}",
        report::field_with("Status", status, |s| report::success(s))
    );
    println!("{}", report::path_field("Shell profile", path));
    if installed {
        println!(
            "{}",
            report::field_with("Reload", format!("source {path}"), |s| report::highlight(s))
        );
    }
    println!(
        "{}",
        report::field("Jump", "Use j for the picker or j <name> for a directory.")
    );
}

fn setup_bash() -> Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write;

    let home = dirs::home_dir()
        .ok_or_else(|| LlaError::Other("Could not determine home directory".to_string()))?;

    let bashrc_path = home.join(".bashrc");
    let function_content = r#"
# lla jump function - added by lla jump --setup
j() {
    local dir
    dir="$(lla jump "$@")" || return
    if [ -n "$dir" ] && [ -d "$dir" ]; then
        cd "$dir"
    fi
}
"#;

    // Check if function already exists
    if bashrc_path.exists() {
        let content = fs::read_to_string(&bashrc_path)?;
        if content.contains("lla jump function") {
            setup_message("~/.bashrc", false);
            return Ok(());
        }
    }

    // Append function to .bashrc
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&bashrc_path)?;

    file.write_all(function_content.as_bytes())?;

    setup_message("~/.bashrc", true);

    Ok(())
}

fn setup_zsh() -> Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write;

    let home = dirs::home_dir()
        .ok_or_else(|| LlaError::Other("Could not determine home directory".to_string()))?;

    let zshrc_path = home.join(".zshrc");
    let function_content = r#"
# lla jump function - added by lla jump --setup
j() {
    local dir
    dir="$(lla jump "$@")" || return
    if [ -n "$dir" ] && [ -d "$dir" ]; then
        cd "$dir"
    fi
}
"#;

    // Check if function already exists
    if zshrc_path.exists() {
        let content = fs::read_to_string(&zshrc_path)?;
        if content.contains("lla jump function") {
            setup_message("~/.zshrc", false);
            return Ok(());
        }
    }

    // Append function to .zshrc
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&zshrc_path)?;

    file.write_all(function_content.as_bytes())?;

    setup_message("~/.zshrc", true);

    Ok(())
}

fn setup_fish() -> Result<()> {
    use std::fs::OpenOptions;
    use std::io::Write;

    let home = dirs::home_dir()
        .ok_or_else(|| LlaError::Other("Could not determine home directory".to_string()))?;

    let config_dir = home.join(".config").join("fish");
    let config_path = config_dir.join("config.fish");

    let function_content = r#"
# lla jump function - added by lla jump --setup
function j
    set dir (lla jump $argv)
    if test -n "$dir" -a -d "$dir"
        cd "$dir"
    end
end
"#;

    // Ensure config directory exists
    fs::create_dir_all(&config_dir)?;

    // Check if function already exists
    if config_path.exists() {
        let content = fs::read_to_string(&config_path)?;
        if content.contains("lla jump function") {
            setup_message("~/.config/fish/config.fish", false);
            return Ok(());
        }
    }

    // Append function to config.fish
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&config_path)?;

    file.write_all(function_content.as_bytes())?;

    setup_message("~/.config/fish/config.fish", true);

    Ok(())
}
