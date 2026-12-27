use crate::commands::args::{Args, Command, InstallSource, ShortcutAction};
use crate::commands::diff;
use crate::commands::init_wizard;
use crate::commands::jump;
use crate::commands::plugin_utils::{handle_plugin_action, list_plugins, use_plugins};
use crate::commands::zsh_completion::fix_zsh_completion;
use crate::config::{self, Config, ShortcutCommand};
use crate::error::{LlaError, Result};
use crate::installer::PluginInstaller;
use crate::plugin::{PluginManager, DYNAMIC_PLUGINS_AVAILABLE, DYNAMIC_PLUGINS_UNAVAILABLE};
use crate::theme::report;
use clap_complete;
use dialoguer::{Input, Select};
use std::fs::{self, create_dir_all, File};
use std::io::{IsTerminal, Write};

fn command_requires_dynamic_plugins(args: &Args) -> bool {
    let plugin_command = matches!(
        &args.command,
        Some(
            Command::Install(..)
                | Command::PluginRemove(_)
                | Command::Update(_)
                | Command::ListPlugins
                | Command::Use
                | Command::PluginAction(_, _, _)
                | Command::PluginRun(_, _, _, _)
                | Command::PluginMigratePrebuilt
                | Command::PluginDoctor
                | Command::PluginInfo(_)
                | Command::PluginPermissions(_)
                | Command::Clean
                | Command::Shortcut(
                    ShortcutAction::Add(_, _) | ShortcutAction::Create | ShortcutAction::Run(_, _),
                )
        )
    );

    plugin_command
        || !args.enable_plugin.is_empty()
        || !args.disable_plugin.is_empty()
        || !args.search_pipelines.is_empty()
}

fn install_completion(
    shell: clap_complete::Shell,
    app: &mut clap::App,
    custom_path: Option<&str>,
    output_path: Option<&str>,
) -> Result<()> {
    let mut buf = Vec::new();
    clap_complete::generate(shell, app, env!("CARGO_PKG_NAME"), &mut buf);
    if shell == clap_complete::Shell::Zsh {
        buf = fix_zsh_completion(&String::from_utf8_lossy(&buf)).into_bytes();
    }

    match (output_path, custom_path) {
        (None, None) => {
            std::io::stdout().lock().write_all(&buf)?;
            Ok(())
        }
        (Some(path), _) => {
            if let Some(parent) = std::path::Path::new(path).parent() {
                create_dir_all(parent)?;
            }
            let mut file = File::create(path)?;
            file.write_all(&buf)?;
            println!(
                "✓ Generated {} shell completion to {}",
                report::success(format!("{shell:?}")),
                report::path(path)
            );
            Ok(())
        }
        (None, Some(path)) => {
            let install_path = std::path::Path::new(path);
            let post_install_msg = "Restart your shell to apply changes";

            if let Some(parent) = install_path.parent() {
                create_dir_all(parent)?;
            }
            fs::write(install_path, buf)?;

            println!(
                "✓ {} shell completion installed to {}",
                report::success(format!("{shell:?}")),
                report::path(install_path.display())
            );
            println!("ℹ {}", report::highlight(post_install_msg));
            Ok(())
        }
    }
}

pub fn handle_command(
    args: &Args,
    config: &mut Config,
    plugin_manager: &mut PluginManager,
    config_error: Option<LlaError>,
) -> Result<()> {
    if !DYNAMIC_PLUGINS_AVAILABLE && command_requires_dynamic_plugins(args) {
        return Err(LlaError::Plugin(DYNAMIC_PLUGINS_UNAVAILABLE.to_string()));
    }

    match &args.command {
        Some(Command::PrintLicense) => {
            std::io::stdout()
                .lock()
                .write_all(include_bytes!("../../LICENSE"))?;
            Ok(())
        }
        Some(Command::GenerateCompletion(shell, custom_path, output_path)) => {
            let mut app = Args::get_cli(config);
            install_completion(
                *shell,
                &mut app,
                custom_path.as_deref(),
                output_path.as_deref(),
            )
        }
        Some(Command::Theme) => crate::theme::select_theme(config),
        Some(Command::ThemePull) => crate::theme::pull_themes(),
        Some(Command::ThemeInstall(path)) => crate::theme::install_themes(path),
        Some(Command::ThemePreview(name)) => crate::theme::preview_theme(name),
        Some(Command::Shortcut(action)) => {
            // A management command may persist its changes. Never copy the
            // active directory's project overrides to the user's defaults.
            if matches!(
                action,
                ShortcutAction::List | ShortcutAction::Run(..) | ShortcutAction::Export(_)
            ) {
                handle_shortcut_action(action, config)
            } else {
                let mut global = Config::load(&Config::get_config_path())?;
                handle_shortcut_action(action, &mut global)
            }
        }
        Some(Command::Install(source, selection)) => {
            selection.check_terminal()?;
            handle_install(source, args)
        }
        Some(Command::Upgrade(options)) => crate::installer::upgrade_cli(args, options),
        Some(Command::Update(plugin_name)) => {
            let installer = PluginInstaller::new(&args.plugins_dir, args);
            let name = plugin_name
                .as_deref()
                .map(|n| config.resolve_plugin_alias(n));
            installer.update_plugins(name.as_deref())
        }
        Some(Command::ListPlugins) => list_plugins(plugin_manager),
        Some(Command::Use) => use_plugins(plugin_manager),
        Some(Command::Diff(diff_args)) => diff::run(diff_args.clone()),
        Some(Command::InitConfig { defaults_only }) => {
            if *defaults_only {
                config::initialize_config()
            } else {
                init_wizard::run_wizard()
            }
        }
        Some(Command::Config(action)) => config::handle_config_command(action.clone()),
        Some(Command::PluginAction(plugin_name, action, action_args)) => {
            // Resolve plugin alias if exists
            let resolved_plugin = config.resolve_plugin_alias(plugin_name);
            if action == "__default__" {
                // If we are in a non-interactive context (no TTY), prefer help over an interactive menu.
                let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();

                // Best-effort: if the plugin has a "menu" action, open it; otherwise fallback to "help".
                let preferred = if is_tty {
                    match plugin_manager.get_plugin_actions(&resolved_plugin) {
                        Ok(actions) => {
                            if actions.iter().any(|a| a.name == "menu") {
                                "menu"
                            } else {
                                "help"
                            }
                        }
                        Err(_) => "help",
                    }
                } else {
                    "help"
                };

                plugin_manager.perform_plugin_action(&resolved_plugin, preferred, &[])
            } else {
                plugin_manager.perform_plugin_action(&resolved_plugin, action, action_args)
            }
        }
        Some(Command::PluginRun(plugin_name, action, output, action_args)) => {
            let resolved_plugin = config.resolve_plugin_alias(plugin_name);
            plugin_manager.run_plugin_action(&resolved_plugin, action, action_args, *output)
        }
        Some(Command::PluginMigratePrebuilt) => {
            let installer = PluginInstaller::new(&args.plugins_dir, args);
            installer.migrate_prebuilt()
        }
        Some(Command::PluginDoctor) => {
            let plugin_paths = config.plugin_search_paths(Some(&args.plugins_dir));
            if plugin_manager.doctor(&plugin_paths)? {
                Ok(())
            } else {
                Err(LlaError::Plugin(
                    "Plugin Platform v3 diagnostics found problems".to_string(),
                ))
            }
        }
        Some(Command::PluginInfo(plugin_name)) => {
            let resolved = config.resolve_plugin_alias(plugin_name);
            plugin_manager.print_manifest(&resolved, false)
        }
        Some(Command::PluginSearch(term)) => crate::plugin::catalog::display(
            &config.plugin_search_paths(Some(&args.plugins_dir)),
            Some(term),
            config,
        ),
        Some(Command::PluginFields) => crate::plugin::catalog::display(
            &config.plugin_search_paths(Some(&args.plugins_dir)),
            None,
            config,
        ),
        Some(Command::PluginRemove(name)) => PluginInstaller::new(&args.plugins_dir, args)
            .remove_plugin(&config.resolve_plugin_alias(name), config),
        Some(Command::PluginPermissions(plugin_name)) => {
            let resolved = config.resolve_plugin_alias(plugin_name);
            plugin_manager.print_manifest(&resolved, true)
        }
        Some(Command::Doctor(json)) => {
            let mut effective = config.clone();
            effective.plugins_dir.clone_from(&args.plugins_dir);
            super::inspect::doctor(&effective, *json, config_error.as_ref())
        }
        Some(Command::Project(path, json)) => super::inspect::project(path, *json),
        Some(Command::Snapshot(action)) => super::snapshot::run(action),
        Some(Command::Jump(action)) => jump::handle_jump(action, config),
        Some(Command::Scan(options)) => crate::scan::run(options.clone()),
        Some(Command::ShellInit(shell)) => crate::commands::shell_init::run(shell),
        Some(Command::Clean) => unreachable!(),
        None => unreachable!("listings are handled by the output loop"),
    }
}

fn handle_shortcut_action(action: &ShortcutAction, config: &mut Config) -> Result<()> {
    match action {
        ShortcutAction::Add(name, command) => {
            config.add_shortcut(name.clone(), command.clone())?;
            println!(
                "✓ Added shortcut '{}' -> {} {}",
                report::success(name),
                report::highlight(&command.plugin_name),
                report::highlight(&command.action)
            );
            if let Some(desc) = &command.description {
                println!("  {}", report::muted(report::plain(desc)));
            }
            Ok(())
        }
        ShortcutAction::Remove(name) => {
            if config.get_shortcut(name).is_some() {
                config.remove_shortcut(name)?;
                println!("✓ Removed shortcut '{}'", report::success(name));
            } else {
                println!("✗ Shortcut '{}' not found", report::danger(name));
            }
            Ok(())
        }
        ShortcutAction::List => {
            if config.shortcuts.is_empty() {
                println!("{}", report::muted("No shortcuts configured"));
                return Ok(());
            }
            println!("{}", report::heading("Configured shortcuts"));
            let mut shortcuts: Vec<_> = config.shortcuts.iter().collect();
            shortcuts.sort_by_key(|(name, _)| *name);
            for (name, cmd) in shortcuts {
                println!(
                    "{}",
                    report::row(
                        2,
                        &[
                            report::label(report::plain(name)),
                            report::muted("→"),
                            report::highlight(report::plain(&format!(
                                "{} {}",
                                cmd.plugin_name, cmd.action
                            ))),
                        ]
                    )
                );
                if let Some(desc) = &cmd.description {
                    for line in
                        report::wrap(&report::plain(desc), report::width().saturating_sub(4))
                    {
                        println!("    {}", report::muted(line));
                    }
                }
            }
            Ok(())
        }
        ShortcutAction::Create => {
            let theme = report::dialog();

            // Create plugin manager to query plugins
            let mut plugin_manager = PluginManager::new(config.clone());
            plugin_manager.discover_plugin_paths(&config.plugin_search_paths(None))?;

            // Get all discovered plugins
            let all_plugins = plugin_manager.list_plugins();
            let plugin_names: Vec<String> = all_plugins
                .iter()
                .map(|(name, _, _)| name.clone())
                .collect();

            if plugin_names.is_empty() {
                println!(
                    "{}",
                    report::warning("No plugins found. Install plugins first.")
                );
                return Ok(());
            }

            // State machine for wizard navigation
            enum WizardState {
                SelectPlugin,
                SelectAction(String),
                EnterName(String, String),
                EnterDescription(String, String, String),
                Done,
            }

            let mut state = WizardState::SelectPlugin;

            loop {
                state = match state {
                    WizardState::SelectPlugin => {
                        // Add Cancel option
                        let mut items_with_cancel = plugin_names.clone();
                        items_with_cancel.push("✗ Cancel".to_string());

                        let selection = Select::with_theme(&theme)
                            .with_prompt("Select a plugin")
                            .items(&items_with_cancel)
                            .default(0)
                            .interact()?;

                        if selection == items_with_cancel.len() - 1 {
                            // User selected Cancel
                            println!("{}", report::muted("Cancelled"));
                            return Ok(());
                        }

                        WizardState::SelectAction(plugin_names[selection].clone())
                    }
                    WizardState::SelectAction(ref selected_plugin) => {
                        // Query actions
                        let actions = match plugin_manager.get_plugin_actions(selected_plugin) {
                            Ok(acts) => acts,
                            Err(e) => {
                                println!(
                                    "✗ Failed to get actions for plugin '{}': {}",
                                    report::danger(selected_plugin),
                                    e
                                );
                                return Ok(());
                            }
                        };

                        if actions.is_empty() {
                            println!(
                                "✗ No actions available for plugin '{}'",
                                report::danger(selected_plugin)
                            );
                            return Ok(());
                        }

                        let mut action_items: Vec<String> = actions
                            .iter()
                            .map(|a| format!("{} - {}", a.name, a.description))
                            .collect();
                        action_items.push("← Go Back".to_string());

                        let selection = Select::with_theme(&theme)
                            .with_prompt("Select an action")
                            .items(&action_items)
                            .default(0)
                            .interact()?;

                        if selection == action_items.len() - 1 {
                            // Go back to plugin selection
                            WizardState::SelectPlugin
                        } else {
                            WizardState::EnterName(
                                selected_plugin.clone(),
                                actions[selection].name.clone(),
                            )
                        }
                    }
                    WizardState::EnterName(ref plugin, ref action) => {
                        // First ask if they want to continue or go back
                        let choice = Select::with_theme(&theme)
                            .with_prompt("Enter shortcut name")
                            .items(&["Continue", "← Go Back"])
                            .default(0)
                            .interact()?;

                        if choice == 1 {
                            // Go back to action selection
                            WizardState::SelectAction(plugin.clone())
                        } else {
                            let shortcut_name: String = Input::with_theme(&theme)
                                .with_prompt("Shortcut name")
                                .interact_text()?;

                            if shortcut_name.is_empty() {
                                println!("{}", report::danger("Shortcut name cannot be empty"));
                                WizardState::EnterName(plugin.clone(), action.clone())
                            } else if config.get_shortcut(&shortcut_name).is_some() {
                                println!(
                                    "✗ Shortcut '{}' already exists. Try a different name.\n",
                                    report::danger(shortcut_name)
                                );
                                WizardState::EnterName(plugin.clone(), action.clone())
                            } else {
                                WizardState::EnterDescription(
                                    plugin.clone(),
                                    action.clone(),
                                    shortcut_name,
                                )
                            }
                        }
                    }
                    WizardState::EnterDescription(ref plugin, ref action, ref name) => {
                        // Get the action info for default description
                        let actions = plugin_manager.get_plugin_actions(plugin)?;
                        let selected_action = actions.iter().find(|a| &a.name == action).unwrap();

                        // First ask if they want to continue or go back
                        let choice = Select::with_theme(&theme)
                            .with_prompt("Enter description (optional)")
                            .items(&["Continue", "← Go Back"])
                            .default(0)
                            .interact()?;

                        if choice == 1 {
                            // Go back to name entry
                            WizardState::EnterName(plugin.clone(), action.clone())
                        } else {
                            let description: String = Input::with_theme(&theme)
                                .with_prompt("Description (press Enter to use action description)")
                                .allow_empty(true)
                                .interact_text()?;

                            let final_description = if description.is_empty() {
                                Some(selected_action.description.clone())
                            } else {
                                Some(description)
                            };

                            // Create shortcut
                            let shortcut_cmd = ShortcutCommand {
                                plugin_name: plugin.clone(),
                                action: action.clone(),
                                description: final_description.clone(),
                            };

                            config.add_shortcut(name.clone(), shortcut_cmd)?;

                            println!(
                                "\n✓ Created shortcut '{}' → {} {}",
                                report::success(name),
                                report::highlight(plugin),
                                report::highlight(action)
                            );
                            if let Some(desc) = &final_description {
                                println!("  {}", report::muted(report::plain(desc)));
                            }
                            println!(
                                "\n  Usage: {} {}",
                                report::highlight("lla"),
                                report::success(name)
                            );

                            WizardState::Done
                        }
                    }
                    WizardState::Done => break,
                };
            }

            Ok(())
        }
        ShortcutAction::Export(output_path) => {
            // Create export structure
            #[derive(serde::Serialize)]
            struct ShortcutExport {
                shortcuts: std::collections::HashMap<String, ShortcutCommand>,
                plugin_aliases: std::collections::HashMap<String, String>,
            }

            let export_data = ShortcutExport {
                shortcuts: config.shortcuts.clone(),
                plugin_aliases: config.plugin_aliases.clone(),
            };

            let toml_string = toml::to_string_pretty(&export_data)
                .map_err(|e| LlaError::Other(format!("Failed to serialize shortcuts: {}", e)))?;

            match output_path {
                Some(path) => {
                    // Write to file
                    fs::write(path, toml_string)?;
                    println!(
                        "✓ Exported {} shortcuts to {}",
                        report::success(config.shortcuts.len()),
                        report::path(path)
                    );
                }
                None => {
                    // Print to stdout
                    println!("{}", toml_string);
                }
            }
            Ok(())
        }
        ShortcutAction::Import(file_path, merge) => {
            // Read and parse file
            let content = fs::read_to_string(file_path).map_err(|e| {
                LlaError::Other(format!("Failed to read file '{}': {}", file_path, e))
            })?;

            #[derive(serde::Deserialize)]
            struct ShortcutImport {
                #[serde(default)]
                shortcuts: std::collections::HashMap<String, ShortcutCommand>,
                #[serde(default)]
                plugin_aliases: std::collections::HashMap<String, String>,
            }

            let import_data: ShortcutImport = toml::from_str(&content)
                .map_err(|e| LlaError::Other(format!("Failed to parse TOML file: {}", e)))?;

            if *merge {
                // Merge mode: add new shortcuts, skip conflicts
                let mut added = 0;
                let mut skipped = 0;

                for (name, cmd) in import_data.shortcuts {
                    if config.get_shortcut(&name).is_some() {
                        skipped += 1;
                    } else {
                        config.add_shortcut(name, cmd)?;
                        added += 1;
                    }
                }

                // Merge plugin aliases
                for (alias, plugin) in import_data.plugin_aliases {
                    config.plugin_aliases.entry(alias).or_insert(plugin);
                }
                config.save(&Config::get_config_path())?;

                println!(
                    "✓ Imported {} shortcuts, skipped {} conflicts",
                    report::success(added),
                    report::warning(skipped)
                );
            } else {
                // Replace mode: replace all shortcuts
                config.shortcuts = import_data.shortcuts;
                config.plugin_aliases = import_data.plugin_aliases;
                config.save(&Config::get_config_path())?;

                println!(
                    "✓ Imported {} shortcuts (replaced existing)",
                    report::success(config.shortcuts.len())
                );
            }
            Ok(())
        }
        ShortcutAction::Run(name, args) => match config.get_shortcut(name) {
            Some(shortcut) => {
                let plugin_name = shortcut.plugin_name.clone();
                let action = shortcut.action.clone();
                handle_plugin_action(config, &plugin_name, &action, args)
            }
            None => {
                println!("✗ Shortcut '{}' not found", report::danger(name));
                Ok(())
            }
        },
    }
}

fn handle_install(source: &InstallSource, args: &Args) -> Result<()> {
    let installer = PluginInstaller::new(&args.plugins_dir, args);
    match source {
        InstallSource::Prebuilt => installer.install_from_prebuilt(),
        InstallSource::GitHub(url) => installer.install_from_git(url),
        InstallSource::LocalDir(dir) => installer.install_from_directory(dir),
    }
}
