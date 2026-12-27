use super::available;
use crate::theme::report;
use crate::{
    config::{find_profile_file, Config},
    error::{LlaError, Result},
    plugin,
};
use serde::Serialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum State {
    Pass,
    Warning,
    Failure,
}
use State::{Failure, Pass, Warning};

#[derive(Debug, Serialize)]
struct Check {
    id: &'static str,
    state: State,
    feature: &'static str,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    repair: Option<&'static str>,
}

fn check(
    id: &'static str,
    feature: &'static str,
    state: State,
    detail: impl Into<String>,
    repair: &'static str,
) -> Check {
    Check {
        id,
        state,
        feature,
        detail: report::plain(&detail.into()),
        repair: (state != Pass).then_some(repair),
    }
}

// Only show known identifiers. TOML diagnostics, plugin loader errors and editor
// arguments can contain credentials, source lines or arbitrary terminal escapes.
fn identifier(name: &str) -> String {
    if name.len() <= 80
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    {
        name.into()
    } else {
        "[redacted]".into()
    }
}

fn source(path: &Path, valid: bool) -> String {
    if valid {
        return path.display().to_string();
    }
    let line = fs::read_to_string(path).ok().and_then(|text| {
        let invalid = toml::from_str::<toml::Value>(&text).err()?;
        let offset = invalid.span()?.start;
        Some(text.get(..offset)?.lines().count().max(1))
    });
    match line {
        Some(n) => format!("{} has invalid TOML near line {n}", path.display()),
        None => format!(
            "{} could not be read or contains invalid settings",
            path.display()
        ),
    }
}

fn configuration(
    config: &Config,
    global: &Path,
    profile: Option<&Path>,
    load_failed: bool,
) -> Vec<Check> {
    let mut loaded = Config::load(global);
    let valid = loaded.is_ok();
    let profile_valid = profile.is_none_or(|file| {
        loaded.as_mut().map_or_else(
            |_| Config::default().apply_profile_file(file).is_ok(),
            |settings| settings.apply_profile_file(file).is_ok(),
        )
    });
    let mut checks = vec![
        check(
            "config.global",
            "Global settings",
            if valid { Pass } else { Failure },
            if !global.exists() && valid {
                format!("Built-in defaults · {} absent", global.display())
            } else {
                source(global, valid)
            },
            "Fix the TOML or invalid setting in config.toml, then run lla doctor again.",
        ),
        check(
            "config.profile",
            "Project settings",
            if profile_valid { Pass } else { Failure },
            profile.map_or_else(
                || "No project override".to_owned(),
                |path| source(path, profile_valid),
            ),
            "Correct the nearest .lla.toml. Until then the global settings apply.",
        ),
    ];
    if load_failed && valid && profile_valid {
        checks.push(check(
            "config.load",
            "Effective settings",
            Failure,
            "Configuration could not be applied",
            "Review config.toml and the nearest .lla.toml with lla config show-effective.",
        ))
    }
    let limit = |v: Option<usize>| v.map_or_else(|| "unlimited".into(), |n| n.to_string());
    let limits = format!(
        "{} excluded paths · {} finder exclusions · gitignore {} · hide dotfiles {} · max depth {} · recursive limit {}",
        config.exclude_paths.len(),
        config.listers.fuzzy.ignore_patterns.len(),
        config.filter.respect_gitignore,
        config.filter.no_dotfiles,
        limit(config.default_depth),
        limit(config.listers.recursive.max_entries),
    );
    checks.push(check(
        "config.limits",
        "Listing and finder",
        Pass,
        limits,
        "",
    ));
    checks
}

fn shell_checks(home: &Path, shell: &str) -> Vec<Check> {
    let (rc, locations): (&str, &[&str]) = match shell {
        "zsh" => (
            ".zshrc",
            &[
                ".zfunc/_lla",
                ".zsh/completions/_lla",
                "/opt/homebrew/share/zsh/site-functions/_lla",
                "/usr/local/share/zsh/site-functions/_lla",
                "/usr/share/zsh/site-functions/_lla",
            ],
        ),
        "bash" => (
            ".bashrc",
            &[
                ".local/share/bash-completion/completions/lla",
                "/usr/share/bash-completion/completions/lla",
                "/etc/bash_completion.d/lla",
            ],
        ),
        "fish" => (
            ".config/fish/config.fish",
            &[
                ".config/fish/completions/lla.fish",
                "/usr/share/fish/vendor_completions.d/lla.fish",
            ],
        ),
        "pwsh" | "powershell" => (
            "Documents/PowerShell/Microsoft.PowerShell_profile.ps1",
            &["Documents/PowerShell/lla.ps1"],
        ),
        _ => {
            return vec![
            check(
                "shell.init",
                "Shell navigation",
                Warning,
                "Shell could not be identified",
                "Run lla shell-init for bash, zsh, fish or powershell and follow its instructions.",
            ),
            check(
                "shell.completion",
                "Shell completion",
                Warning,
                "Cannot determine standard locations",
                "Use lla completion <shell> --output <path> for your shell.",
            ),
        ]
        }
    };
    let rc = home.join(rc);
    let contents = fs::read_to_string(&rc).unwrap_or_default();
    let enabled = |needle: &str| {
        contents
            .lines()
            .map(str::trim_start)
            .any(|line| !line.starts_with('#') && line.contains(needle))
    };
    let candidates: Vec<PathBuf> = locations.iter().map(|name| home.join(name)).collect();
    let installed = candidates.iter().find(|path| path.is_file());
    let completion = installed.is_some() || enabled("lla completion");
    let completion_location = if let Some(path) = installed {
        path.display().to_string()
    } else if completion {
        format!("Loaded by {}", rc.display())
    } else {
        format!("No script at {}", candidates[0].display())
    };
    vec![
        check(
            "shell.init",
            "Directory jumps",
            if enabled("lla shell-init"){Pass}else{Warning},
            format!("Checked {}",rc.display()),
            "Add the initialization line printed by lla shell-init <shell> to your shell startup file.",
        ),
        check(
            "shell.completion",
            "Shell completion",
            if completion{Pass}else{Warning},
            completion_location,
            "Generate the script with lla completion <shell> --output <path> in a completion directory used by your shell.",
        ),
    ]
}

fn plugins(config: &Config) -> Vec<Check> {
    let mut checks = Vec::new();
    let dirs = config.plugin_search_paths(None);
    let packages = plugin::diagnose_packages(&dirs);
    let dynamic = plugin::DYNAMIC_PLUGINS_AVAILABLE;
    let native = dynamic && !plugin::catalog::STATIC_MUSL;
    checks.push(check(
        "platform.plugins",
        "Plugin execution",
        if native { Pass } else { Warning },
        format!(
            "{} {} · native {} · WASM {}",
            env::consts::OS,
            env::consts::ARCH,
            native,
            cfg!(all(
                feature = "wasm-plugins",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))
        ),
        if plugin::catalog::STATIC_MUSL {
            plugin::catalog::NATIVE_UNAVAILABLE
        } else {
            "Install a build with dynamic plugins to use external plugins."
        },
    ));
    let mut errors = vec![];
    for (name, ok, message) in &packages {
        if !ok {
            let reason = if message.contains("permissions need approval") {
                "permissions require review"
            } else if message.contains(plugin::catalog::NATIVE_UNAVAILABLE) {
                "native plugins unavailable on static musl"
            } else if message.contains("WASM") {
                "WASM runtime unavailable"
            } else if message.contains("Incompatible") {
                "incompatible API"
            } else if message.contains("entrypoint") {
                "missing entrypoint"
            } else {
                "invalid metadata or checksums"
            };
            errors.push(format!("{} ({reason})", identifier(name)))
        }
    }
    if dynamic {
        for name in &config.enabled_plugins {
            if !packages.iter().any(|(p, _, _)| p == name) {
                errors.push(format!("{} (enabled but missing)", identifier(name)))
            }
        }
    }
    let (state, summary) = if !dynamic {
        (
            Warning,
            "Package inspection unavailable in this build".into(),
        )
    } else if errors.is_empty() {
        (
            Pass,
            format!(
                "{} verified packages across {} search directories",
                packages.len(),
                dirs.len()
            ),
        )
    } else {
        (Failure, errors.join(", "))
    };
    checks.push(check(
        "plugins.metadata",
        "Installed plugins",
        state,
        summary,
        "Use lla plugin doctor to inspect packages and permissions. Reinstall missing packages or remove stale enabled_plugins entries.",
    ));
    let mut stale: Vec<_> = config
        .shortcuts
        .iter()
        .filter_map(|(name, shortcut)| {
            #[cfg(feature = "dynamic-plugins")]
            let found = plugin::catalog::inspect(
                &dirs,
                &config.resolve_plugin_alias(&shortcut.plugin_name),
            )
            .is_ok_and(|m| m.actions.iter().any(|a| a.id == shortcut.action));
            #[cfg(not(feature = "dynamic-plugins"))]
            let found = {
                let _ = shortcut;
                false
            };
            (!found).then(|| identifier(name))
        })
        .collect();
    stale.sort();
    let (state, summary) = if stale.is_empty() {
        (
            Pass,
            format!("{} shortcuts resolved", config.shortcuts.len()),
        )
    } else {
        (
            if dynamic { Failure } else { Warning },
            format!("Unresolved shortcuts · {}", stale.join(", ")),
        )
    };
    checks.push(check(
        "plugins.shortcuts",
        "Shortcut actions",
        state,
        summary,
        "Check plugin and action IDs in [shortcuts] with lla plugin info <name>. Remove stale shortcuts or use a plugin-enabled build.",
    ));
    checks
}

fn tools(config: &Config) -> Vec<Check> {
    let editor = config
        .listers
        .fuzzy
        .editor
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| env::var("EDITOR").ok())
        .or_else(|| env::var("VISUAL").ok())
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "notepad".into()
            } else {
                "nano".into()
            }
        });
    let mut checks = vec![];
    for (id, feature, name, repair) in [
        (
            "tools.git",
            "Git changes",
            "git",
            "Install Git or add git to PATH.",
        ),
        (
            "tools.rg",
            "Content search",
            "rg",
            "Install ripgrep or add rg to PATH.",
        ),
        (
            "tools.editor",
            "Open in editor",
            editor.split_whitespace().next().unwrap_or(""),
            "Set EDITOR or listers.fuzzy.editor to an executable on PATH.",
        ),
    ] {
        let found = available(name).is_some();
        let state = if found {
            Pass
        } else if id == "tools.editor" && config.listers.fuzzy.editor.is_some() {
            Failure
        } else {
            Warning
        };
        checks.push(check(
            id,
            feature,
            state,
            if found {
                "Executable available"
            } else {
                "Executable unavailable"
            },
            repair,
        ))
    }
    let valid = matches!(config.theme.as_str(), "default" | "none")
        || (Path::new(&config.theme).components().count() == 1
            && crate::theme::load_theme(&config.theme).is_some());
    checks.push(check(
        "theme.selected",
        "Theme colors",
        if valid { Pass } else { Failure },
        if valid {
            identifier(&config.theme)
        } else {
            "Selected theme is missing or invalid".into()
        },
        "Set theme to \"default\" in config.toml or repair the custom theme TOML file.",
    ));
    checks
}

pub fn doctor(config: &Config, json: bool, error: Option<&LlaError>) -> Result<()> {
    let profile = find_profile_file(None)?;
    let mut checks = configuration(
        config,
        &Config::get_config_path(),
        profile.as_deref(),
        error.is_some(),
    );
    checks.extend(tools(config));
    let shell = env::var("SHELL").unwrap_or_else(|_| {
        if cfg!(windows) {
            "powershell".into()
        } else {
            String::new()
        }
    });
    let name = Path::new(&shell)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    checks.extend(shell_checks(&dirs::home_dir().unwrap_or_default(), name));
    checks.extend(plugins(config));
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({"checks":checks}))?
        );
    } else {
        print_checks(&checks);
    }
    Ok(())
}

fn print_checks(checks: &[Check]) {
    let count = |state| checks.iter().filter(|item| item.state == state).count();
    let totals = |state, word: &str| {
        let n = count(state);
        format!("{n} {word}{}", if n == 1 { "" } else { "s" })
    };
    println!("{}", report::heading("Diagnostics"));
    let mut summary = vec![report::success(format!("{} passed", count(Pass)))];
    if count(Warning) > 0 {
        summary.push(report::warning(totals(Warning, "warning")));
    }
    if count(Failure) > 0 {
        summary.push(report::danger(totals(Failure, "failure")));
    }
    println!("{}", report::row(2, &summary));

    let width = report::width();
    let home =
        dirs::home_dir().map(|dir| format!("{}{}", dir.display(), std::path::MAIN_SEPARATOR));
    for state in [Failure, Warning, Pass] {
        let mut group = checks.iter().filter(|item| item.state == state).peekable();
        if group.peek().is_none() {
            continue;
        }
        let title = match state {
            Failure => report::danger("Failed checks"),
            Warning => report::warning("Warnings"),
            Pass => report::heading("Passed checks"),
        };
        println!("\n{title}");
        for item in group {
            let marker = match state {
                Pass => report::success("✓"),
                Warning => report::warning("!"),
                Failure => report::danger("✗"),
            };
            let compact = width < 64;
            let indent = if compact { 5 } else { 26 };
            let mut detail = item.detail.clone();
            if let Some(home) = &home {
                detail = detail.replace(home, "~/");
            }
            if matches!(item.id, "config.limits" | "platform.plugins") {
                detail = detail.replace(" true", " on").replace(" false", " off");
            }
            let detail = report::wrap(&detail, width.saturating_sub(indent));
            let pad = " ".repeat(indent);
            let name = report::label(item.feature);
            if compact {
                println!("  {marker}  {name}");
            } else {
                print!("  {marker}  {name:<19}  ");
            }
            for (i, line) in detail.iter().enumerate() {
                let space = if compact || i > 0 { &pad } else { "" };
                println!("{space}{}", report::text(line));
            }
            if let Some(repair) = item.repair {
                for (i, line) in report::wrap(repair, width.saturating_sub(8))
                    .iter()
                    .enumerate()
                {
                    let prefix = if i == 0 { "›" } else { " " };
                    println!(
                        "     {}  {}",
                        report::muted(prefix),
                        report::highlight(line)
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_home_and_broken_profile_are_read_only_and_redacted() {
        let home = tempfile::tempdir().unwrap();
        let global = home.path().join("config.toml");
        let profile = home.path().join(".lla.toml");
        let config = Config::default();
        let checks = configuration(&config, &global, None, false);
        assert!(checks.iter().all(|c| c.state == Pass));
        let shell = shell_checks(home.path(), "zsh");
        assert!(shell
            .iter()
            .any(|c| c.id == "shell.init" && c.state == Warning && c.repair.is_some()));
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
        let broken = "theme = 'secret-token";
        fs::write(&profile, broken).unwrap();
        let checks = configuration(&config, &global, Some(&profile), true);
        assert!(checks
            .iter()
            .any(|c| c.id == "config.profile" && c.state == Failure && c.repair.is_some()));
        assert!(!serde_json::to_string(&checks)
            .unwrap()
            .contains("secret-token"));
        assert_eq!(fs::read_to_string(&profile).unwrap(), broken);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 1);
    }
    #[test]
    fn stale_shortcut_and_missing_editor_have_actionable_repairs() {
        let home = tempfile::tempdir().unwrap();
        let mut cfg = Config {
            plugins_dir: home.path().to_owned(),
            ..Config::default()
        };
        cfg.shortcuts.insert(
            "foo".into(),
            crate::config::ShortcutCommand {
                plugin_name: "nonexistent-plugin-5555".into(),
                action: "missing".into(),
                description: None,
            },
        );
        cfg.listers.fuzzy.editor = Some("missing-editor-5555 --token secret-token".into());
        let mut checks = tools(&cfg);
        checks.extend(plugins(&cfg));
        for id in ["tools.editor", "plugins.shortcuts"] {
            assert!(checks
                .iter()
                .any(|c| c.id == id && c.state != Pass && c.repair.is_some()));
        }
        assert!(!serde_json::to_string(&checks)
            .unwrap()
            .contains("secret-token"));
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    }
}
