use colored::Colorize;
use dialoguer::MultiSelect;
use lazy_static::lazy_static;
use lla_plugin_sdk::{interface::proto, ActionArguments, Plugin};
use lla_plugin_utils::transfer::{self, Mode};
use lla_plugin_utils::{
    config::PluginConfig,
    run_cli_action,
    ui::components::{BoxComponent, BoxStyle, HelpFormatter, LlaDialoguerTheme},
    ActionRegistry, BasePlugin, ConfigurablePlugin,
};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    ops::Deref,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MoverConfig {
    #[serde(default = "default_colors")]
    colors: std::collections::HashMap<String, String>,
}

fn default_colors() -> std::collections::HashMap<String, String> {
    let mut colors = std::collections::HashMap::new();
    colors.insert("success".to_string(), "bright_green".to_string());
    colors.insert("info".to_string(), "bright_blue".to_string());
    colors.insert("error".to_string(), "bright_red".to_string());
    colors.insert("path".to_string(), "bright_yellow".to_string());
    colors
}

impl Default for MoverConfig {
    fn default() -> Self {
        Self {
            colors: default_colors(),
        }
    }
}

impl PluginConfig for MoverConfig {}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Clipboard {
    items: HashSet<PathBuf>,
}

impl Clipboard {
    fn add(&mut self, path: PathBuf) {
        self.items.insert(path);
    }

    fn remove(&mut self, path: &Path) {
        self.items.remove(path);
    }

    fn clear(&mut self) {
        self.items.clear();
    }

    fn get_items(&self) -> &HashSet<PathBuf> {
        &self.items
    }

    fn save(&self) -> Result<(), String> {
        let clipboard_file = Self::get_clipboard_path();
        if let Some(parent) = clipboard_file.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create directory: {}", e))?;
        }
        let content =
            serde_json::to_string(self).map_err(|e| format!("Failed to serialize: {}", e))?;
        fs::write(&clipboard_file, content).map_err(|e| format!("Failed to write file: {}", e))?;
        Ok(())
    }

    fn load() -> Self {
        let clipboard_file = Self::get_clipboard_path();
        if let Ok(content) = fs::read_to_string(clipboard_file) {
            if let Ok(clipboard) = serde_json::from_str(&content) {
                return clipboard;
            }
        }
        Self::default()
    }

    fn get_clipboard_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("lla")
            .join("mv_clipboard.json")
    }
}

lazy_static! {
    static ref ACTION_REGISTRY: RwLock<ActionRegistry> = RwLock::new({
        let mut registry = ActionRegistry::new();

        lla_plugin_utils::define_action!(
            registry,
            "add",
            "add [path]",
            "Add files/directories to clipboard from current or specified directory",
            [
                "lla plugin run file_mover add",
                "lla plugin run file_mover add -- /path/to/dir"
            ],
            FileMoverPlugin::add_action
        );

        lla_plugin_utils::define_action!(
            registry,
            "move-all",
            "move-all [target_path]",
            "Move all items from clipboard to current or specified directory",
            [
                "lla plugin run file_mover move-all",
                "lla plugin run file_mover move-all -- /path/to/target"
            ],
            FileMoverPlugin::move_all_action
        );

        lla_plugin_utils::define_action!(
            registry,
            "move-partial",
            "move-partial [target_path]",
            "Move selected items from clipboard to current or specified directory",
            [
                "lla plugin run file_mover move-partial",
                "lla plugin run file_mover move-partial -- /path/to/target"
            ],
            FileMoverPlugin::move_partial_action
        );

        lla_plugin_utils::define_action!(
            registry,
            "clear",
            "clear",
            "Clear the clipboard",
            ["lla plugin run file_mover clear"],
            |_| FileMoverPlugin::clear_action()
        );

        lla_plugin_utils::define_action!(
            registry,
            "show",
            "show",
            "Show clipboard contents",
            ["lla plugin run file_mover show"],
            |_| FileMoverPlugin::show_action()
        );

        lla_plugin_utils::define_action!(
            registry,
            "help",
            "help",
            "Show help information",
            ["lla plugin run file_mover help"],
            |_| FileMoverPlugin::help_action()
        );

        registry
    });
}

pub struct FileMoverPlugin {
    base: BasePlugin<MoverConfig>,
    clipboard: Clipboard,
}

impl FileMoverPlugin {
    pub fn new() -> Self {
        let plugin_name = env!("CARGO_PKG_NAME");
        Self {
            base: BasePlugin::with_name(plugin_name),
            clipboard: Clipboard::load(),
        }
    }

    fn get_directory(path_arg: Option<&str>) -> Result<PathBuf, String> {
        match path_arg {
            Some(path) => Ok(PathBuf::from(path)),
            None => std::env::current_dir()
                .map_err(|e| format!("Failed to get current directory: {}", e)),
        }
    }

    fn add_action(args: &[String]) -> Result<(), String> {
        let mut plugin = Self::new();
        let dir = Self::get_directory(args.first().map(|s| s.as_str()))?;

        let entries = fs::read_dir(&dir)
            .map_err(|e| format!("Failed to read directory '{}': {}", dir.display(), e))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect::<Vec<_>>();

        if entries.is_empty() {
            println!(
                "{} Directory is empty: {}",
                "Info:".bright_blue(),
                dir.display()
            );
            return Ok(());
        }

        let items: Vec<String> = entries
            .iter()
            .map(|p| {
                p.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string()
            })
            .collect();

        let theme = LlaDialoguerTheme::default();
        let selections = MultiSelect::with_theme(&theme)
            .with_prompt("Select items to add to clipboard (Space to select, Enter to confirm)")
            .items(&items)
            .interact()
            .map_err(|e| format!("Failed to show selector: {}", e))?;

        if selections.is_empty() {
            println!("{} No items selected", "Info:".bright_blue());
            return Ok(());
        }

        for &idx in &selections {
            plugin
                .clipboard
                .add(transfer::resolve(&entries[idx]).map_err(|e| e.to_string())?);
        }

        plugin.clipboard.save()?;

        println!(
            "{} Added {} items to clipboard from {}",
            "Success:".bright_green(),
            selections.len(),
            dir.display()
        );
        Ok(())
    }

    fn move_all_action(args: &[String]) -> Result<(), String> {
        Self::transfer_items(args, false)
    }

    fn move_partial_action(args: &[String]) -> Result<(), String> {
        Self::transfer_items(args, true)
    }

    fn transfer_items(args: &[String], partial: bool) -> Result<(), String> {
        let mut plugin = Self::new();
        let mut items = plugin
            .clipboard
            .get_items()
            .iter()
            .map(|p| transfer::resolve(p).map_err(|e| e.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        if items.is_empty() {
            println!("Clipboard is empty");
            return Ok(());
        }
        items.sort();
        if partial {
            let choices = items.iter().map(|p| format!("{p:?}")).collect::<Vec<_>>();
            let selected = MultiSelect::with_theme(&LlaDialoguerTheme::default())
                .with_prompt("Select items to move")
                .items(&choices)
                .interact()
                .map_err(|e| e.to_string())?;
            items = selected.iter().map(|i| items[*i].clone()).collect();
        }
        let dir = Self::get_directory(args.first().map(String::as_str))?;
        let pairs = transfer::unique_sources(items)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|src| {
                let dest = dir.join(src.file_name().expect("resolved name"));
                (src, dest)
            })
            .collect();
        let count = transfer::interactive(pairs, Mode::Move, |source, _| {
            plugin
                .clipboard
                .items
                .retain(|path| !transfer::resolve(path).is_ok_and(|p| p.starts_with(source)));
            plugin.clipboard.save()
        })?;
        println!("Completed {count} transfers");
        Ok(())
    }

    fn clear_action() -> Result<(), String> {
        let mut plugin = Self::new();
        plugin.clipboard.clear();
        plugin.clipboard.save()?;
        println!("{} Clipboard cleared", "Success:".bright_green());
        Ok(())
    }

    fn show_action() -> Result<(), String> {
        let mut plugin = Self::new();
        let items = plugin.clipboard.get_items();

        if items.is_empty() {
            println!("{} Clipboard is empty", "Info:".bright_blue());
            return Ok(());
        }

        let item_strings: Vec<String> = items.iter().map(|p| p.display().to_string()).collect();

        let theme = LlaDialoguerTheme::default();
        let selections = MultiSelect::with_theme(&theme)
            .with_prompt(
                "Select items to remove from clipboard (Space to select, Enter to confirm)",
            )
            .items(&item_strings)
            .interact()
            .map_err(|e| format!("Failed to show selector: {}", e))?;

        if !selections.is_empty() {
            let items_vec: Vec<PathBuf> = items.iter().cloned().collect();
            for &idx in &selections {
                plugin.clipboard.remove(&items_vec[idx]);
            }
            plugin.clipboard.save()?;
            println!(
                "{} Removed {} items from clipboard",
                "Success:".bright_green(),
                selections.len()
            );
        }

        Ok(())
    }

    fn help_action() -> Result<(), String> {
        let mut help = HelpFormatter::new("File Mover".to_string());
        help.add_section("Description".to_string()).add_command(
            "".to_string(),
            "Move files and directories using a clipboard-like interface".to_string(),
            vec![],
        );

        help.add_section("Basic Commands".to_string())
            .add_command(
                "add [path]".to_string(),
                "Add files/directories to clipboard from current or specified directory"
                    .to_string(),
                vec![
                    "lla plugin run file_mover add".to_string(),
                    "lla plugin run file_mover add -- /path/to/dir".to_string(),
                ],
            )
            .add_command(
                "move-all [target_path]".to_string(),
                "Move all items from clipboard to current or specified directory".to_string(),
                vec![
                    "lla plugin run file_mover move-all".to_string(),
                    "lla plugin run file_mover move-all -- /path/to/target".to_string(),
                ],
            )
            .add_command(
                "move-partial [target_path]".to_string(),
                "Move selected items from clipboard to current or specified directory".to_string(),
                vec![
                    "lla plugin run file_mover move-partial".to_string(),
                    "lla plugin run file_mover move-partial -- /path/to/target".to_string(),
                ],
            );

        help.add_section("Clipboard Management".to_string())
            .add_command(
                "show".to_string(),
                "Show clipboard contents with option to remove items".to_string(),
                vec!["lla plugin run file_mover show".to_string()],
            )
            .add_command(
                "clear".to_string(),
                "Clear the clipboard".to_string(),
                vec!["lla plugin run file_mover clear".to_string()],
            );

        println!(
            "{}",
            BoxComponent::new(help.render(&MoverConfig::default().colors))
                .style(BoxStyle::Minimal)
                .padding(1)
                .render()
        );
        Ok(())
    }
}

impl Deref for FileMoverPlugin {
    type Target = MoverConfig;

    fn deref(&self) -> &Self::Target {
        self.base.config()
    }
}

impl Plugin for FileMoverPlugin {
    fn run_action(&mut self, action: String, arguments: ActionArguments) -> proto::ActionResponse {
        run_cli_action(
            &action,
            arguments,
            include_str!("../plugin.toml"),
            |arguments| ACTION_REGISTRY.read().handle(&action, arguments),
        )
    }

    fn registered_actions(&mut self) -> Vec<proto::ActionInfo> {
        lla_plugin_utils::manifest_action_infos(include_str!("../plugin.toml"))
    }
}

impl ConfigurablePlugin for FileMoverPlugin {
    type Config = MoverConfig;

    fn config(&self) -> &Self::Config {
        self.base.config()
    }

    fn config_mut(&mut self) -> &mut Self::Config {
        self.base.config_mut()
    }
}

lla_plugin_sdk::export_plugin!(FileMoverPlugin);

impl Default for FileMoverPlugin {
    fn default() -> Self {
        Self::new()
    }
}
