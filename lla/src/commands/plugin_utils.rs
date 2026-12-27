use crate::config::Config;
use crate::error::Result;
use crate::plugin::PluginManager;
use crate::scan::format::{fit, width};
use crate::theme::report;
use dialoguer::MultiSelect;
use std::collections::HashSet;

fn empty_plugins() {
    println!("  {}", report::muted("No plugins installed."));
    println!(
        "  Run {} to get started.",
        report::highlight("lla install --help")
    );
}

pub fn list_plugins(plugin_manager: &mut PluginManager) -> Result<()> {
    let mut plugins = plugin_manager.list_plugins();
    println!("{}", report::heading("Installed plugins"));
    if plugins.is_empty() {
        empty_plugins();
        return Ok(());
    }
    plugins.sort();
    let (enabled, disabled): (Vec<_>, Vec<_>) = plugins
        .iter()
        .partition(|(name, _, _)| plugin_manager.enabled_plugins.contains(name));
    let available = report::width().saturating_sub(4);
    for (status, group) in [("Enabled", enabled), ("Disabled", disabled)] {
        if group.is_empty() {
            continue;
        }
        println!(
            "\n{} {}",
            report::label(status),
            report::muted(format!("({})", group.len()))
        );
        for (name, version, description) in group {
            println!(
                "  {} {}",
                report::highlight(report::plain(name)),
                report::muted(format!("v{}", report::plain(version)))
            );
            for line in report::wrap(&report::plain(description), available) {
                println!("    {}", report::text(line));
            }
        }
    }
    Ok(())
}

// A variation selector can make a sequence wider than the sum of its
// scalar widths. Verify the clipped text before letting Dialoguer draw it.
fn choice_part(text: &str, columns: usize) -> String {
    let mut clipped = fit(text, columns);
    if columns > 0 && width(&clipped) > columns {
        clipped.pop();
        while width(&clipped) >= columns {
            clipped.pop();
        }
        clipped.push('…');
    }
    clipped
}

// Dialoguer moves the cursor by one row per item. Keep each option within
// the terminal width, including for descriptions containing wide characters.
fn choice(
    name: &str,
    version: &str,
    description: &str,
    name_width: usize,
    available: usize,
) -> String {
    let name = report::plain(name);
    let version = format!("v{}", report::plain(version));
    let used = name_width + 2 + width(&version);
    if used > available {
        return report::highlight(choice_part(&name, available)).to_string();
    }
    let padding = " ".repeat(name_width.saturating_sub(width(&name)));
    let mut item = format!(
        "{}{padding}  {}",
        report::highlight(name),
        report::muted(version)
    );
    if available > used + 4 && !description.is_empty() {
        let description = choice_part(&report::plain(description), available - used - 2);
        item.push_str(&format!("  {}", report::text(description)));
    }
    item
}

pub fn use_plugins(plugin_manager: &mut PluginManager) -> Result<()> {
    let mut plugins = plugin_manager.list_plugins();
    println!("{}", report::heading("Plugin manager"));
    if plugins.is_empty() {
        empty_plugins();
        return Ok(());
    }
    plugins.sort();
    for line in report::wrap(
        "Space to toggle · Enter to confirm · Esc to cancel",
        report::width().saturating_sub(2),
    ) {
        println!("  {}", report::muted(line));
    }

    let name_width = plugins
        .iter()
        .map(|(name, _, _)| width(&report::plain(name)))
        .max()
        .unwrap_or_default();
    let available = report::width().saturating_sub(8);
    let plugin_names: Vec<String> = plugins
        .iter()
        .map(|(name, version, desc)| choice(name, version, desc, name_width, available))
        .collect();

    let old_enabled: HashSet<String> = plugin_manager.enabled_plugins.clone();

    let theme = report::dialog();
    let selections = MultiSelect::with_theme(&theme)
        .with_prompt("Select plugins to enable")
        .items(&plugin_names)
        .defaults(
            &plugins
                .iter()
                .map(|(name, _, _)| plugin_manager.enabled_plugins.contains(name))
                .collect::<Vec<_>>(),
        )
        .interact()?;

    let mut new_enabled = HashSet::new();
    for idx in selections {
        let (name, _, _) = &plugins[idx];
        new_enabled.insert(name.to_string());
    }

    for (name, _, _) in &plugins {
        if new_enabled.contains(name) {
            plugin_manager.enable_plugin(name)?;
        } else {
            plugin_manager.disable_plugin(name)?;
        }
    }

    let mut enabled: Vec<_> = new_enabled
        .difference(&old_enabled)
        .map(|s| report::plain(s))
        .collect();
    let mut disabled: Vec<_> = old_enabled
        .difference(&new_enabled)
        .map(|s| report::plain(s))
        .collect();
    if enabled.is_empty() && disabled.is_empty() {
        println!("  {}", report::muted("No changes made."));
    } else {
        println!("\n{}", report::heading("Changes"));
        for (key, names) in [("Enabled", &mut enabled), ("Disabled", &mut disabled)] {
            if !names.is_empty() {
                names.sort();
                println!("{}", report::field(key, names.join(", ")));
            }
        }
    }

    Ok(())
}

pub fn handle_plugin_action(
    config: &mut Config,
    plugin_name: &str,
    action: &str,
    args: &[String],
) -> Result<()> {
    let resolved_plugin = config.resolve_plugin_alias(plugin_name);
    let mut plugin_manager = PluginManager::new(config.clone());
    let requested = std::collections::HashSet::from([resolved_plugin.clone()]);
    plugin_manager.discover_plugin_paths_named(&config.plugin_search_paths(None), &requested)?;
    plugin_manager.perform_plugin_action(&resolved_plugin, action, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_choices_fit_without_slicing_utf8() {
        for columns in 1..=80 {
            let item = choice("測試", "3.1", "🗂️ my folder と資料", 4, columns);
            assert!(width(&console::strip_ansi_codes(&item)) <= columns);
        }
    }
}
