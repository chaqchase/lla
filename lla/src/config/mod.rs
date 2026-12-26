use crate::commands::args::ConfigAction;
use crate::error::{ConfigErrorKind, LlaError, Result};
use crate::theme::{load_theme, report, Theme};
use crate::utils::dates::date_pattern;
use colored::*;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use toml::Value as TomlValue;

pub const DEFAULT_LONG_DATE_FORMAT: &str = "%b %d %H:%M";

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TreeFormatterConfig {
    #[serde(default)]
    pub max_lines: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GridFormatterConfig {
    #[serde(default)]
    pub ignore_width: bool,
    #[serde(default = "default_grid_max_width")]
    pub max_width: usize,
}

impl Default for GridFormatterConfig {
    fn default() -> Self {
        Self {
            ignore_width: false,
            max_width: default_grid_max_width(),
        }
    }
}

fn default_grid_max_width() -> usize {
    200
}

impl Default for TreeFormatterConfig {
    fn default() -> Self {
        Self {
            max_lines: Some(20_000),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct SizeMapConfig {}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TableFormatterConfig {
    #[serde(default = "default_table_columns")]
    pub columns: Vec<String>,
}

impl Default for TableFormatterConfig {
    fn default() -> Self {
        Self {
            columns: default_table_columns(),
        }
    }
}

fn default_table_columns() -> Vec<String> {
    vec![
        "permissions".to_string(),
        "size".to_string(),
        "modified".to_string(),
        "name".to_string(),
    ]
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct FormatterConfig {
    #[serde(default)]
    pub tree: TreeFormatterConfig,
    #[serde(default)]
    pub grid: GridFormatterConfig,
    #[serde(default)]
    pub long: LongFormatterConfig,
    #[serde(default)]
    pub table: TableFormatterConfig,
    #[serde(default)]
    pub sizemap: SizeMapConfig,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LongFormatterConfig {
    #[serde(default)]
    pub hide_group: bool,
    #[serde(default)]
    pub relative_dates: bool,
    #[serde(default = "default_long_date_format")]
    pub date_format: String,
    #[serde(default = "default_long_columns")]
    pub columns: Vec<String>,
}

impl Default for LongFormatterConfig {
    fn default() -> Self {
        Self {
            hide_group: false,
            relative_dates: false,
            date_format: default_long_date_format(),
            columns: default_long_columns(),
        }
    }
}

fn default_long_date_format() -> String {
    DEFAULT_LONG_DATE_FORMAT.to_string()
}

fn default_long_columns() -> Vec<String> {
    vec![
        "permissions".to_string(),
        "size".to_string(),
        "modified".to_string(),
        "user".to_string(),
        "group".to_string(),
        "name".to_string(),
    ]
}

pub fn validate_long_date_format(key: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
            key.to_string(),
            "must not be empty".to_string(),
        )));
    }

    if value != DEFAULT_LONG_DATE_FORMAT && date_pattern(value).is_none() {
        return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
            key.to_string(),
            "must be a valid strftime format".to_string(),
        )));
    }

    Ok(())
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RecursiveConfig {
    #[serde(default)]
    pub max_entries: Option<usize>,
}

impl Default for RecursiveConfig {
    fn default() -> Self {
        Self {
            max_entries: Some(20_000),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct FuzzyConfig {
    #[serde(default = "default_ignore_patterns")]
    pub ignore_patterns: Vec<String>,
    /// Editor to use for editing files in fuzzy view. Overrides $EDITOR env var.
    /// Skip serializing None to omit the key in `lla config show-effective` output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
    /// Remember the index of large folders between runs so results show up
    /// right away while the folder is read again.
    #[serde(default = "default_true")]
    pub remember_index: bool,
}

impl Default for FuzzyConfig {
    fn default() -> Self {
        Self {
            ignore_patterns: default_ignore_patterns(),
            editor: None,
            remember_index: true,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_ignore_patterns() -> Vec<String> {
    vec![
        String::from("node_modules"),
        String::from("target"),
        String::from(".git"),
        String::from(".idea"),
        String::from(".vscode"),
    ]
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ListerConfig {
    #[serde(default)]
    pub recursive: RecursiveConfig,
    #[serde(default)]
    pub fuzzy: FuzzyConfig,
}

// Missing fields take the values from `Default`, so a partial `[sort]`
// section keeps natural ordering on.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct SortConfig {
    pub dirs_first: bool,
    pub case_sensitive: bool,
    pub natural: bool,
}

impl Default for SortConfig {
    fn default() -> Self {
        Self {
            dirs_first: false,
            case_sensitive: false,
            natural: true,
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct FilterConfig {
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub no_dotfiles: bool,
    #[serde(default)]
    pub respect_gitignore: bool,
    #[serde(default)]
    pub presets: HashMap<String, FilterPreset>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct FilterPreset {
    pub description: Option<String>,
    pub filter: Option<String>,
    pub size: Option<String>,
    pub modified: Option<String>,
    pub created: Option<String>,
    #[serde(default)]
    pub refine: Vec<String>,
}

// A config file only needs the keys it changes; everything else comes from
// `Config::default()` instead of failing the whole file.
#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Config {
    pub default_sort: String,
    pub default_format: String,
    pub enabled_plugins: Vec<String>,
    #[serde(deserialize_with = "deserialize_path_with_tilde")]
    pub plugins_dir: PathBuf,
    /// Additional read-only or package-manager-owned plugin locations.
    /// Earlier entries take precedence over later entries.
    #[serde(deserialize_with = "deserialize_paths_with_tilde")]
    pub plugin_dirs: Vec<PathBuf>,
    #[serde(deserialize_with = "deserialize_paths_with_tilde")]
    pub exclude_paths: Vec<PathBuf>,
    pub default_depth: Option<usize>,
    pub show_icons: bool,
    pub include_dirs: bool,
    pub sort: SortConfig,
    pub filter: FilterConfig,
    pub formatters: FormatterConfig,
    pub listers: ListerConfig,
    pub shortcuts: HashMap<String, ShortcutCommand>,
    pub plugin_aliases: HashMap<String, String>,
    #[serde(default = "default_theme_name")]
    pub theme: String,
    #[serde(default = "default_permission_format")]
    pub permission_format: String,
}

fn deserialize_path_with_tilde<'de, D>(deserializer: D) -> std::result::Result<PathBuf, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let path_str = String::deserialize(deserializer)?;
    if path_str == "~" || path_str.starts_with("~/") {
        let home = dirs::home_dir()
            .ok_or_else(|| serde::de::Error::custom("Could not determine home directory"))?;
        Ok(home.join(path_str.strip_prefix("~/").unwrap_or("")))
    } else {
        Ok(PathBuf::from(path_str))
    }
}

fn deserialize_paths_with_tilde<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<PathBuf>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let list = Vec::<String>::deserialize(deserializer)?;
    let mut result = Vec::with_capacity(list.len());
    for s in list {
        if s == "~" || s.starts_with("~/") {
            let home = dirs::home_dir()
                .ok_or_else(|| serde::de::Error::custom("Could not determine home directory"))?;
            result.push(home.join(s.strip_prefix("~/").unwrap_or("")));
        } else {
            result.push(PathBuf::from(s));
        }
    }
    Ok(result)
}

fn default_theme_name() -> String {
    "default".to_string()
}

fn default_permission_format() -> String {
    "symbolic".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShortcutCommand {
    pub plugin_name: String,
    pub action: String,
    pub description: Option<String>,
}

#[derive(Clone)]
pub struct ConfigLayers {
    pub default: Config,
    pub global: Config,
    pub effective: Config,
    pub profile_path: Option<PathBuf>,
}

pub fn load_config_layers(start_dir: Option<&Path>) -> Result<(ConfigLayers, Option<LlaError>)> {
    let default_config = Config::default();
    let config_path = Config::get_config_path();
    let (global_config, config_error) = match Config::load(&config_path) {
        Ok(cfg) => (cfg, None),
        Err(err) => (Config::default(), Some(err)),
    };

    let mut effective_config = global_config.clone();
    let mut config_error = config_error;
    let profile_path = match find_profile_file(start_dir)? {
        Some(path) => {
            // A broken project profile is reported like a broken global config:
            // with its path, and without blocking the listing.
            let mut profiled = effective_config.clone();
            match profiled.apply_profile_file(&path) {
                Ok(()) => effective_config = profiled,
                Err(err) => {
                    let error = LlaError::Config(ConfigErrorKind::InvalidFormat(format!(
                        "ignoring {}: {}",
                        path.display(),
                        err
                    )));
                    config_error = Some(match config_error {
                        Some(previous) => LlaError::Other(format!("{}\n{}", previous, error)),
                        None => error,
                    });
                }
            }
            Some(path)
        }
        None => None,
    };

    Ok((
        ConfigLayers {
            default: default_config,
            global: global_config,
            effective: effective_config,
            profile_path,
        },
        config_error,
    ))
}

pub fn find_profile_file(start_dir: Option<&Path>) -> Result<Option<PathBuf>> {
    let mut current_dir = match start_dir {
        Some(dir) => dir.to_path_buf(),
        None => env::current_dir()?,
    };

    loop {
        let candidate = current_dir.join(".lla.toml");
        if candidate.is_file() {
            return Ok(Some(candidate));
        }

        if !current_dir.pop() {
            break;
        }
    }

    Ok(None)
}

impl Config {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Config::default()
    }

    pub fn load(path: &Path) -> Result<Self> {
        if path.exists() {
            let contents = fs::read_to_string(path)?;
            let config: Config = toml::from_str(&contents)?;
            config.validate_settings()?;
            Ok(config)
        } else {
            Ok(Config::default())
        }
    }

    fn generate_config_content(&self) -> String {
        let plugins_dir_str = self.plugins_dir.to_string_lossy();
        let plugins_dir_display = if let Some(home) = dirs::home_dir() {
            if let Ok(relative) = self.plugins_dir.strip_prefix(&home) {
                format!("~/{}", relative.to_string_lossy())
            } else {
                plugins_dir_str.to_string()
            }
        } else {
            plugins_dir_str.to_string()
        };

        let format_string = |value: &str| TomlValue::String(value.to_string()).to_string();
        let long_columns = TomlValue::Array(
            self.formatters
                .long
                .columns
                .iter()
                .map(|c| TomlValue::String(c.clone()))
                .collect(),
        )
        .to_string();
        let table_columns = TomlValue::Array(
            self.formatters
                .table
                .columns
                .iter()
                .map(|c| TomlValue::String(c.clone()))
                .collect(),
        )
        .to_string();
        let mut content = format!(
            r#"# lla Configuration File
# This file controls the behavior and appearance of the lla command

# Default sorting method for file listings
# Possible values:
#   - "name": Sort alphabetically by filename (default)
#   - "size": Sort by file size, largest first
#   - "date": Sort by modification time, newest first
default_sort = "{}"

# Default format for displaying files
# Possible values:
#   - "default": Quick and clean directory listing
#   - "long": Detailed file information with metadata
#   - "tree": Hierarchical directory visualization
#   - "fuzzy": Interactive fuzzy search
#   - "grid": Organized grid layout for better readability
#   - "git": Git-aware view with repository status
#   - "timeline": Group files by time periods
#   - "sizemap": Visual representation of file sizes
#   - "table": Structured data display
default_format = "{}"

# Whether to show icons by default
# When true, file and directory icons will be displayed in all views
# Default: false
show_icons = {}

# Whether to include directory sizes in file listings
# When true, directory sizes will be calculated recursively
# This may impact performance for large directories; some views skip this when size is not used
# Default: false
include_dirs = {}

# Format for displaying file permissions
# Possible values:
#   - "symbolic": Traditional Unix-style (e.g., -rw-r--r--)
#   - "octal": Numeric mode (e.g., d644)
#   - "binary": Binary representation (e.g., 110100100)
#   - "compact": Compact representation (e.g., 644)
#   - "verbose": Verbose representation (e.g., type:file owner:rwx group:r-x others:r-x)
# Default: "symbolic"
permission_format = "{}"

# The theme to use for coloring
# Place custom themes in ~/.config/lla/themes/
# Default: "default"
theme = "{}"

# List of enabled plugins
# Each plugin provides additional functionality
# Examples:
#   - "git_status": Show Git repository information
#   - "file_hash": Calculate and display file hashes
#   - "file_tagger": Add and manage file tags
enabled_plugins = {}

# Directory where plugins are stored
# Default: ~/.config/lla/plugins
plugins_dir = {}

# Additional plugin locations searched after plugins_dir.
# Package managers can install plugins into system directories without touching $HOME.
plugin_dirs = []

# Paths to exclude from listings (tilde is supported)
# Examples:
#   - "~/Library/Mobile Documents"  # macOS iCloud Drive (Mobile Documents)
#   - "~/Library/CloudStorage"      # macOS cloud storage providers
# Default: [] (no exclusions)
exclude_paths = {}

# Maximum depth for recursive directory traversal
# Controls how deep lla will go when showing directory contents
# Set to None for unlimited depth (may impact performance)
# Default: 3 levels deep
default_depth = {}

# Sorting configuration
[sort]
# List directories before files
# Default: false
dirs_first = {}

# Enable case-sensitive sorting
# Default: false
case_sensitive = {}

# Use natural sorting for numbers (e.g., 2.txt before 10.txt)
# Default: true
natural = {}

# Filtering configuration
[filter]
# Enable case-sensitive filtering by default
# Default: false
case_sensitive = {}

# Hide dot files and directories by default
# Default: false
no_dotfiles = {}

# Respect .gitignore (and git exclude) rules when listing files
# Default: false
respect_gitignore = {}

# Named filter presets let you reuse complex filter combinations
# Uncomment and customize the example below or define your own under [filter.presets.<name>]
# [filter.presets.rust_sources]
# description = "Common Rust sources"
# filter = "glob:*.{{rs,toml}}"
# size = "<2M"
# modified = "<30d"

# Formatter-specific configurations
[formatters.tree]
# Maximum number of entries to display in tree view
# Controls memory usage and performance for large directories
# Set to 0 to show all entries (may impact performance)
# Default: 20000 entries
max_lines = {}

# Grid formatter configuration
[formatters.grid]
# Whether to ignore terminal width by default
# When true, grid view will use max_width instead of terminal width
# Default: false
ignore_width = {}

# Maximum width for grid view when ignore_width is true
# This value is used when terminal width is ignored
# Default: 200 columns
max_width = {}

# Long formatter configuration
[formatters.long]
# Hide the group column in long format
# Default: false
hide_group = {}

# Show relative dates (e.g., "2h ago") in long format
# Default: false
relative_dates = {}

# Date/time format for absolute dates in long format
# Uses strftime syntax (e.g., "%Y-%m-%d %H:%M" to show the year)
# Default: "%b %d %H:%M"
date_format = "{}"

# Column order for long view (use built-in keys or field:<custom_field> for plugin data)
columns = {}

# Table formatter configuration
[formatters.table]
# Columns rendered in table view (same keys as long view; include plugin fields via field:<name>)
columns = {}

# Lister-specific configurations
[listers.recursive]
# Maximum number of entries to process in recursive listing
# Controls memory usage and performance for deep directory structures
# Set to 0 to process all entries (may impact performance)
# Default: 20000 entries
max_entries = {}

# Fuzzy lister configuration
[listers.fuzzy]
# Patterns to ignore when listing files in fuzzy mode
# Can be:
#  - Simple substring match: "node_modules"
#  - Glob pattern: "glob:*.min.js"
#  - Regular expression: "regex:.*\\.pyc$"
# Default: ["node_modules", "target", ".git", ".idea", ".vscode"]
ignore_patterns = {}

# Editor to use for editing files in fuzzy view
# Overrides the $EDITOR environment variable if set
# Examples: "nvim", "vim", "nano", "code"
# Default: "" (falls back to $EDITOR or $VISUAL, then nano)
editor = {}

# Remember the file index of large folders between runs, so results show up
# right away while the folder is read again in the background
# Default: true
remember_index = {}"#,
            self.default_sort,
            self.default_format,
            self.show_icons,
            self.include_dirs,
            self.permission_format,
            self.theme,
            serde_json::to_string(&self.enabled_plugins).unwrap_or_else(|_| "[]".to_string()),
            format_string(&plugins_dir_display),
            {
                let home = dirs::home_dir();
                let display_paths: Vec<String> = self
                    .exclude_paths
                    .iter()
                    .map(|p| {
                        if let Some(home) = &home {
                            if let Ok(relative) = p.strip_prefix(home) {
                                format!("~/{}", relative.to_string_lossy())
                            } else {
                                p.to_string_lossy().to_string()
                            }
                        } else {
                            p.to_string_lossy().to_string()
                        }
                    })
                    .collect();
                serde_json::to_string(&display_paths).unwrap_or_else(|_| "[]".to_string())
            },
            match self.default_depth {
                Some(depth) => depth.to_string(),
                None => "null".to_string(),
            },
            self.sort.dirs_first,
            self.sort.case_sensitive,
            self.sort.natural,
            self.filter.case_sensitive,
            self.filter.no_dotfiles,
            self.filter.respect_gitignore,
            self.formatters.tree.max_lines.unwrap_or(0),
            self.formatters.grid.ignore_width,
            self.formatters.grid.max_width,
            self.formatters.long.hide_group,
            self.formatters.long.relative_dates,
            self.formatters.long.date_format,
            long_columns,
            table_columns,
            self.listers.recursive.max_entries.unwrap_or(0),
            serde_json::to_string(&self.listers.fuzzy.ignore_patterns)
                .unwrap_or_else(|_| "[]".to_string()),
            self.listers
                .fuzzy
                .editor
                .as_ref()
                .map(|e| TomlValue::String(e.clone()).to_string())
                .unwrap_or_else(|| TomlValue::String(String::new()).to_string()),
            self.listers.fuzzy.remember_index,
        );

        if !self.filter.presets.is_empty() {
            content.push('\n');
            content.push_str("# Saved filter presets\n");
            for (name, preset) in &self.filter.presets {
                content.push_str(&format!("[filter.presets.{}]\n", name));
                if let Some(desc) = &preset.description {
                    content.push_str(&format!("description = {}\n", format_string(desc)));
                }
                if let Some(pattern) = &preset.filter {
                    content.push_str(&format!("filter = {}\n", format_string(pattern)));
                }
                if let Some(size) = &preset.size {
                    content.push_str(&format!("size = {}\n", format_string(size)));
                }
                if let Some(modified) = &preset.modified {
                    content.push_str(&format!("modified = {}\n", format_string(modified)));
                }
                if let Some(created) = &preset.created {
                    content.push_str(&format!("created = {}\n", format_string(created)));
                }
                if !preset.refine.is_empty() {
                    let arr = TomlValue::Array(
                        preset
                            .refine
                            .iter()
                            .map(|v| TomlValue::String(v.clone()))
                            .collect(),
                    )
                    .to_string();
                    content.push_str(&format!("refine = {}\n", arr));
                }
                content.push('\n');
            }
        }

        if !self.shortcuts.is_empty() || !self.plugin_aliases.is_empty() {
            content.push_str("\n\n# Command shortcuts and plugin aliases\n");
            for (key, table) in [
                ("shortcuts", TomlValue::try_from(&self.shortcuts)),
                ("plugin_aliases", TomlValue::try_from(&self.plugin_aliases)),
            ] {
                if let Ok(TomlValue::Table(values)) = table {
                    if !values.is_empty() {
                        content.push_str(&format!("[{key}]\n"));
                        for (name, value) in values {
                            content.push_str(&format!("{} = {value}\n", format_string(&name)));
                        }
                    }
                }
            }
        }

        content
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        self.validate()?;

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        self.ensure_plugins_dir()?;
        let contents = if path.is_file() {
            // Edit only changed settings. Preserve unknown keys, comments and path spelling.
            let source = fs::read_to_string(path)?;
            let previous: Self = toml::from_str(&source)?;
            let parse = |s: &str| {
                s.parse::<toml_edit::DocumentMut>()
                    .map_err(|e| LlaError::Config(ConfigErrorKind::InvalidFormat(e.to_string())))
            };
            let mut doc = parse(&source)?;
            let typed = |cfg: &Self| {
                toml::to_string(cfg)
                    .map_err(|e| LlaError::Config(ConfigErrorKind::InvalidFormat(e.to_string())))
            };
            let before = parse(&typed(&previous)?)?;
            let after = parse(&typed(self)?)?;
            edit_settings(doc.as_table_mut(), before.as_table(), after.as_table());
            doc.to_string()
        } else {
            self.generate_config_content()
        };
        let _: Self = toml::from_str(&contents)?;
        let target = if path.is_symlink() {
            path.canonicalize()?
        } else {
            path.to_owned()
        };
        let mut temp = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(Path::new(".")))?;
        std::io::Write::write_all(&mut temp, contents.as_bytes())?;
        if let Ok(meta) = target.metadata() {
            temp.as_file().set_permissions(meta.permissions())?
        }
        temp.as_file().sync_all()?;
        temp.persist(&target).map_err(|err| err.error)?;
        Ok(())
    }

    pub fn apply_profile_file(&mut self, profile_path: &Path) -> Result<()> {
        if !profile_path.is_file() {
            return Err(LlaError::Config(ConfigErrorKind::InvalidPath(
                profile_path.display().to_string(),
            )));
        }

        let contents = fs::read_to_string(profile_path)?;
        let overlay: TomlValue = toml::from_str(&contents)?;
        self.apply_profile_value(&overlay)
    }

    fn apply_profile_value(&mut self, overlay: &TomlValue) -> Result<()> {
        let mut base_value = TomlValue::try_from(self.clone())
            .map_err(|err| LlaError::Config(ConfigErrorKind::InvalidFormat(err.to_string())))?;

        merge_toml_values(&mut base_value, overlay);

        let merged: Config = base_value.try_into().map_err(|err: toml::de::Error| {
            LlaError::Config(ConfigErrorKind::InvalidFormat(err.to_string()))
        })?;

        *self = merged;
        self.validate_settings()?;
        Ok(())
    }

    pub fn get_config_path() -> PathBuf {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        home.join(".config").join("lla").join("config.toml")
    }

    pub fn ensure_plugins_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.plugins_dir).map_err(|e| {
            LlaError::Config(ConfigErrorKind::InvalidPath(format!(
                "Failed to create plugins directory: {}",
                e
            )))
        })
    }

    pub fn plugin_search_paths(&self, primary_override: Option<&Path>) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        let primary = primary_override.unwrap_or(&self.plugins_dir).to_path_buf();
        paths.push(primary);
        paths.extend(self.plugin_dirs.iter().cloned());

        #[cfg(target_os = "linux")]
        paths.extend([
            PathBuf::from("/usr/local/lib/lla/plugins"),
            PathBuf::from("/usr/lib/lla/plugins"),
        ]);
        #[cfg(target_os = "macos")]
        paths.extend([
            PathBuf::from("/opt/homebrew/lib/lla/plugins"),
            PathBuf::from("/usr/local/lib/lla/plugins"),
        ]);
        #[cfg(target_os = "windows")]
        if let Some(program_data) = std::env::var_os("PROGRAMDATA") {
            paths.push(PathBuf::from(program_data).join("lla").join("plugins"));
        }

        let mut seen = std::collections::HashSet::new();
        paths.retain(|path| seen.insert(path.clone()));
        paths
    }

    #[cfg(feature = "dynamic-plugins")]
    pub fn enable_plugin(&mut self, plugin_name: &str) -> Result<()> {
        self.ensure_plugins_dir().map_err(|e| {
            LlaError::Config(ConfigErrorKind::InvalidPath(format!(
                "Failed to create plugins directory: {}",
                e
            )))
        })?;
        if !self.enabled_plugins.contains(&plugin_name.to_string()) {
            self.enabled_plugins.push(plugin_name.to_string());
            self.save(&Self::get_config_path())?;
        }
        Ok(())
    }

    #[cfg(feature = "dynamic-plugins")]
    pub fn disable_plugin(&mut self, plugin_name: &str) -> Result<()> {
        self.enabled_plugins.retain(|name| name != plugin_name);
        self.save(&Self::get_config_path())?;
        Ok(())
    }

    pub fn add_shortcut(&mut self, name: String, command: ShortcutCommand) -> Result<()> {
        if name.is_empty() {
            return Err(LlaError::Config(ConfigErrorKind::ValidationError(
                "Shortcut name cannot be empty".to_string(),
            )));
        }
        if command.plugin_name.is_empty() {
            return Err(LlaError::Config(ConfigErrorKind::ValidationError(
                "Plugin name cannot be empty".to_string(),
            )));
        }
        if command.action.is_empty() {
            return Err(LlaError::Config(ConfigErrorKind::ValidationError(
                "Action cannot be empty".to_string(),
            )));
        }

        self.shortcuts.insert(name, command);
        self.save(&Self::get_config_path())?;
        Ok(())
    }

    pub fn remove_shortcut(&mut self, name: &str) -> Result<()> {
        self.shortcuts.remove(name);
        self.save(&Self::get_config_path())?;
        Ok(())
    }

    pub fn get_shortcut(&self, name: &str) -> Option<&ShortcutCommand> {
        self.shortcuts.get(name)
    }

    pub fn resolve_plugin_alias(&self, name: &str) -> String {
        self.plugin_aliases
            .get(name)
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    /// Full validation, including that every enabled plugin is installed.
    /// Used when the user changes settings explicitly.
    pub fn validate(&self) -> Result<()> {
        self.validate_settings()?;
        self.validate_enabled_plugins()
    }

    #[allow(clippy::unused_self)]
    fn validate_enabled_plugins(&self) -> Result<()> {
        #[cfg(feature = "dynamic-plugins")]
        for plugin in &self.enabled_plugins {
            let possible_names = [
                format!("lib{}.dylib", plugin),
                format!("lib{}.so", plugin),
                format!("{}.dll", plugin),
                format!("{}.dylib", plugin),
                format!("{}.so", plugin),
                plugin.clone(),
            ];

            let exists = self.plugin_search_paths(None).iter().any(|plugin_dir| {
                possible_names
                    .iter()
                    .any(|name| plugin_dir.join(name).exists())
                    || plugin_dir.join(plugin).join("plugin.toml").is_file()
            });

            if !exists {
                return Err(LlaError::Config(ConfigErrorKind::ValidationError(format!(
                    "Enabled plugin not found: {}",
                    plugin
                ))));
            }
        }

        Ok(())
    }

    /// Validation applied whenever a config is loaded. A stale entry in
    /// `enabled_plugins` is reported by the plugin loader instead, so it
    /// doesn't throw away every other setting.
    pub fn validate_settings(&self) -> Result<()> {
        if !["name", "size", "date"].contains(&self.default_sort.as_str()) {
            return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                "default_sort".to_string(),
                format!(
                    "Invalid sort value: {}. Must be one of: name, size, date",
                    self.default_sort
                ),
            )));
        }

        let valid_formats = [
            "default", "long", "tree", "grid", "git", "timeline", "sizemap", "table", "fuzzy",
        ];
        if !valid_formats.contains(&self.default_format.as_str()) {
            return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                "default_format".to_string(),
                format!(
                    "Invalid format value: {}. Must be one of: {}",
                    self.default_format,
                    valid_formats.join(", ")
                ),
            )));
        }

        if self.plugins_dir.exists() && !self.plugins_dir.is_dir() {
            return Err(LlaError::Config(ConfigErrorKind::InvalidPath(format!(
                "Plugin path is not a directory: {}",
                self.plugins_dir.display()
            ))));
        }

        // Validate exclude_paths entries are non-empty
        for p in &self.exclude_paths {
            if p.as_os_str().is_empty() {
                return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                    "exclude_paths".to_string(),
                    "exclude_paths cannot contain empty paths".to_string(),
                )));
            }
        }

        if let Some(depth) = self.default_depth {
            if depth == 0 {
                return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                    "default_depth".to_string(),
                    "Depth must be greater than 0 or None".to_string(),
                )));
            }
        }

        if let Some(max_lines) = self.formatters.tree.max_lines {
            if max_lines > 100_000 {
                return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                    "formatters.tree.max_lines".to_string(),
                    "Tree formatter max lines should not exceed 100,000".to_string(),
                )));
            }
        }

        validate_long_date_format(
            "formatters.long.date_format",
            &self.formatters.long.date_format,
        )?;

        if let Some(max_entries) = self.listers.recursive.max_entries {
            if max_entries > 100_000 {
                return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                    "listers.recursive.max_entries".to_string(),
                    "Recursive lister max entries should not exceed 100,000".to_string(),
                )));
            }
        }

        for (name, cmd) in &self.shortcuts {
            if name.is_empty() {
                return Err(LlaError::Config(ConfigErrorKind::ValidationError(
                    "Shortcut name cannot be empty".to_string(),
                )));
            }
            if cmd.plugin_name.is_empty() {
                return Err(LlaError::Config(ConfigErrorKind::ValidationError(format!(
                    "Plugin name cannot be empty for shortcut: {}",
                    name
                ))));
            }
            if cmd.action.is_empty() {
                return Err(LlaError::Config(ConfigErrorKind::ValidationError(format!(
                    "Action cannot be empty for shortcut: {}",
                    name
                ))));
            }
        }

        Ok(())
    }

    pub fn set_value(&mut self, key: &str, value: &str) -> Result<()> {
        self.set_value_at_path(key, value, &Self::get_config_path())
    }

    fn set_value_at_path(&mut self, key: &str, value: &str, config_path: &Path) -> Result<()> {
        match key.split('.').collect::<Vec<_>>().as_slice() {
            ["plugins_dir"] => {
                let new_dir = PathBuf::from(value);
                fs::create_dir_all(&new_dir).map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidPath(format!(
                        "Failed to create directory: {}",
                        new_dir.display()
                    )))
                })?;
                self.plugins_dir = new_dir;
            }
            ["plugin_dirs"] => {
                let paths: Vec<String> = serde_json::from_str(value).map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be a JSON array of plugin directories".to_string(),
                    ))
                })?;
                self.plugin_dirs = paths
                    .into_iter()
                    .map(|path| {
                        if let Some(suffix) = path.strip_prefix("~/") {
                            dirs::home_dir()
                                .unwrap_or_else(|| PathBuf::from("."))
                                .join(suffix)
                        } else {
                            PathBuf::from(path)
                        }
                    })
                    .collect();
            }
            ["exclude_paths"] => {
                // Accept JSON array (e.g., ["~/foo","/bar"]) or a single path string
                let paths: Vec<String> = if value.trim_start().starts_with('[') {
                    serde_json::from_str(value).map_err(|_| {
                        LlaError::Config(ConfigErrorKind::InvalidValue(
                            key.to_string(),
                            "must be a JSON array of strings or a single path".to_string(),
                        ))
                    })?
                } else {
                    vec![value.to_string()]
                };

                let mut resolved = Vec::with_capacity(paths.len());
                for s in paths {
                    if s == "~" || s.starts_with("~/") {
                        let home = dirs::home_dir().ok_or_else(|| {
                            LlaError::Config(ConfigErrorKind::InvalidPath(
                                "Could not determine home directory".to_string(),
                            ))
                        })?;
                        resolved.push(home.join(s.strip_prefix("~/").unwrap_or("")));
                    } else {
                        resolved.push(PathBuf::from(s));
                    }
                }

                self.exclude_paths = resolved;
            }
            ["default_sort"] => {
                if !["name", "size", "date"].contains(&value) {
                    return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be one of: name, size, date".to_string(),
                    )));
                }
                self.default_sort = value.to_string();
            }
            ["default_format"] => {
                let valid_formats = [
                    "default", "long", "tree", "grid", "git", "timeline", "sizemap", "table",
                    "fuzzy",
                ];
                if !valid_formats.contains(&value) {
                    return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        format!("must be one of: {}", valid_formats.join(", ")),
                    )));
                }
                self.default_format = value.to_string();
            }
            ["show_icons"] => {
                self.show_icons = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["include_dirs"] => {
                self.include_dirs = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["default_depth"] => {
                if value.to_lowercase() == "null" {
                    self.default_depth = None;
                } else {
                    let depth = value.parse().map_err(|_| {
                        LlaError::Config(ConfigErrorKind::InvalidValue(
                            key.to_string(),
                            "must be a positive number or null".to_string(),
                        ))
                    })?;
                    if depth == 0 {
                        return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                            key.to_string(),
                            "must be greater than 0 or null".to_string(),
                        )));
                    }
                    self.default_depth = Some(depth);
                }
            }
            ["sort", "dirs_first"] => {
                self.sort.dirs_first = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["sort", "case_sensitive"] => {
                self.sort.case_sensitive = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["sort", "natural"] => {
                self.sort.natural = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["filter", "case_sensitive"] => {
                self.filter.case_sensitive = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["filter", "no_dotfiles"] => {
                self.filter.no_dotfiles = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["filter", "respect_gitignore"] => {
                self.filter.respect_gitignore = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be true or false".to_string(),
                    ))
                })?;
            }
            ["formatters", "tree", "max_lines"] => {
                let max_lines = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be a number".to_string(),
                    ))
                })?;
                if max_lines > 100_000 {
                    return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "should not exceed 100,000".to_string(),
                    )));
                }
                self.formatters.tree.max_lines = Some(max_lines);
            }
            ["formatters", "long", "columns"] => {
                let columns: Vec<String> = serde_json::from_str(value).map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be a JSON array of strings (e.g., [\"permissions\",\"size\"])"
                            .to_string(),
                    ))
                })?;
                self.formatters.long.columns = columns;
            }
            ["formatters", "long", "date_format"] => {
                validate_long_date_format(key, value)?;
                self.formatters.long.date_format = value.to_string();
            }
            ["formatters", "table", "columns"] => {
                let columns: Vec<String> = serde_json::from_str(value).map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be a JSON array of strings (e.g., [\"permissions\",\"name\"])"
                            .to_string(),
                    ))
                })?;
                self.formatters.table.columns = columns;
            }

            ["listers", "recursive", "max_entries"] => {
                let max_entries = value.parse().map_err(|_| {
                    LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be a number".to_string(),
                    ))
                })?;
                if max_entries > 100_000 {
                    return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "should not exceed 100,000".to_string(),
                    )));
                }
                self.listers.recursive.max_entries = Some(max_entries);
            }
            ["theme"] => {
                if let Ok(themes) = crate::theme::list_themes() {
                    if !themes.contains(&value.to_string()) {
                        return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                            key.to_string(),
                            format!(
                                "Theme '{}' not found. Available themes: {}",
                                value,
                                themes.join(", ")
                            ),
                        )));
                    }
                }
                self.theme = value.to_string();
            }
            ["permission_format"] => {
                if value != "symbolic"
                    && value != "octal"
                    && value != "binary"
                    && value != "verbose"
                    && value != "compact"
                {
                    return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                        key.to_string(),
                        "must be one of: symbolic, octal, binary, numeric, verbose, compact"
                            .to_string(),
                    )));
                }
                self.permission_format = value.to_string();
            }
            _ => {
                return Err(LlaError::Config(ConfigErrorKind::InvalidValue(
                    key.to_string(),
                    format!("unknown configuration key: {}", key),
                )));
            }
        }
        self.save(config_path)?;
        Ok(())
    }

    pub fn get_theme(&self) -> Theme {
        load_theme(&self.theme).unwrap_or_default()
    }
}

impl Default for Config {
    fn default() -> Self {
        let default_plugins_dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config")
            .join("lla")
            .join("plugins");

        Config {
            default_sort: String::from("name"),
            default_format: String::from("default"),
            enabled_plugins: vec![],
            plugins_dir: default_plugins_dir,
            plugin_dirs: Vec::new(),
            exclude_paths: Vec::new(),
            default_depth: Some(3),
            show_icons: false,
            include_dirs: false,
            sort: SortConfig::default(),
            filter: FilterConfig::default(),
            formatters: FormatterConfig::default(),
            listers: ListerConfig::default(),
            shortcuts: HashMap::new(),
            plugin_aliases: HashMap::new(),
            theme: default_theme_name(),
            permission_format: default_permission_format(),
        }
    }
}

fn edit_settings(doc: &mut toml_edit::Table, before: &toml_edit::Table, after: &toml_edit::Table) {
    for (k, _) in before.iter() {
        if !after.contains_key(k) {
            doc.remove(k);
        }
    }
    for (k, v) in after.iter() {
        if before
            .get(k)
            .is_some_and(|old| old.to_string() == v.to_string())
        {
            continue;
        }
        if let (Some(dst), Some(prev), Some(next)) = (
            doc.get_mut(k).and_then(toml_edit::Item::as_table_mut),
            before.get(k).and_then(toml_edit::Item::as_table),
            v.as_table(),
        ) {
            edit_settings(dst, prev, next);
        } else {
            doc.insert(k, v.clone());
        }
    }
}

fn merge_toml_values(base: &mut TomlValue, overlay: &TomlValue) {
    if let (Some(base_table), TomlValue::Table(overlay_table)) = (base.as_table_mut(), overlay) {
        for (key, overlay_value) in overlay_table {
            if let Some(existing) = base_table.get_mut(key) {
                merge_toml_values(existing, overlay_value);
            } else {
                base_table.insert(key.clone(), overlay_value.clone());
            }
        }
    } else {
        *base = overlay.clone();
    }
}

pub fn initialize_config() -> Result<()> {
    let config_path = Config::get_config_path();
    let config_dir = config_path.parent().ok_or_else(|| {
        LlaError::Config(ConfigErrorKind::InvalidPath(format!(
            "config path has no parent directory: {}",
            config_path.display()
        )))
    })?;
    let themes_dir = config_dir.join("themes");

    fs::create_dir_all(config_dir)?;
    fs::create_dir_all(&themes_dir)?;
    let default_theme_path = themes_dir.join("default.toml");
    if !default_theme_path.exists() {
        let default_theme_content = include_str!("default.toml");
        fs::write(&default_theme_path, default_theme_content)?;
        println!(
            "{} {}",
            report::success("Created default theme at"),
            report::path(default_theme_path.display())
        );
    }

    if config_path.exists() {
        println!(
            "{} {}",
            report::warning("Config file already exists at"),
            report::path(config_path.display())
        );
        println!(
            "Use {} to view or modify the configuration.",
            report::highlight("lla config")
        );
        return Ok(());
    }

    let config = Config::default();
    config.ensure_plugins_dir()?;
    fs::write(&config_path, config.generate_config_content())?;
    println!(
        "{} {}",
        report::success("Created default configuration at"),
        report::path(config_path.display())
    );
    Ok(())
}

pub fn handle_config_command(action: Option<ConfigAction>) -> Result<()> {
    let config_path = Config::get_config_path();
    match action {
        Some(ConfigAction::View) | None => view_config(),
        Some(ConfigAction::Set(key, value)) => {
            let mut config = Config::load(&config_path)?;
            config.set_value(&key, &value)?;
            println!(
                "{} {} = {}",
                report::success("Updated"),
                report::label(report::plain(&key)),
                report::text(report::plain(&value))
            );
            Ok(())
        }
        Some(ConfigAction::ShowEffective) => show_effective_config(),
        Some(ConfigAction::DiffDefault) => diff_with_defaults(),
    }
}

pub fn view_config() -> Result<()> {
    let config_path = Config::get_config_path();
    let config = Config::load(&config_path)?;
    print_config_summary(&config_path, &config);
    Ok(())
}

fn show_effective_config() -> Result<()> {
    let (layers, config_error) = load_config_layers(None)?;
    if let Some(err) = config_error {
        println!(
            "{} {}",
            report::warning("⚠ Using default config due to load error"),
            err
        );
    }
    if let Some(profile) = &layers.profile_path {
        println!(
            "{} {}",
            report::heading("Profile overlay:"),
            report::path(profile.display())
        );
    } else {
        println!(
            "{} {}",
            report::heading("Profile overlay:"),
            report::muted("<none>")
        );
    }
    let rendered = toml::to_string_pretty(&layers.effective)
        .map_err(|err| LlaError::Config(ConfigErrorKind::InvalidFormat(err.to_string())))?;
    // Preserve the exact TOML text when color is off, including embedded whitespace.
    if report::enabled() {
        for line in rendered.lines() {
            if line.starts_with('[') && line.ends_with(']') {
                println!("{}", report::heading(line));
            } else if let Some((key, value)) = line.split_once(" = ") {
                println!("{} = {}", report::label(key), report::highlight(value));
            } else {
                println!("{}", report::text(line));
            }
        }
        if rendered.ends_with('\n') {
            println!();
        }
    } else {
        println!("{rendered}");
    }
    Ok(())
}

fn diff_with_defaults() -> Result<()> {
    let (layers, config_error) = load_config_layers(None)?;
    if let Some(err) = config_error {
        println!(
            "{}",
            report::warning(format!(
                "⚠ Global config could not be loaded cleanly ({err}). Diffing may be incomplete."
            ))
        );
    }

    let diffs = collect_diff_entries(&layers)?;
    if diffs.is_empty() {
        println!(
            "{}",
            report::success("Effective configuration matches built-in defaults.")
        );
        if let Some(profile) = &layers.profile_path {
            println!(
                "Profile '{}' is present but does not override defaults.",
                profile.display()
            );
        }
        return Ok(());
    }

    println!(
        "{}",
        report::heading("Effective overrides compared to built-in defaults")
    );
    for diff in diffs {
        println!("\n{}", report::label(report::plain(&diff.key)));
        println!(
            "{}",
            report::field_with("Default", diff.default_value, |s| report::muted(s))
        );
        println!(
            "{}",
            report::field_with("Current", diff.effective_value, |s| report::highlight(s))
        );
        let source = match diff.source {
            DiffSource::Global => "global config".to_owned(),
            DiffSource::Profile(path) => format!("profile ({})", path.display()),
        };
        println!("{}", report::field("Source", source));
    }
    Ok(())
}

fn print_config_summary(config_path: &Path, config: &Config) {
    println!("{}", report::heading("Configuration"));
    report::setting(
        "Config file",
        report::path(report::plain(&config_path.to_string_lossy())),
    );
    print_section("Look & feel");
    report::setting("Theme", report::highlight(report::plain(&config.theme)));
    report::setting(
        "Default view",
        report::text(describe_format(&config.default_format)),
    );
    report::setting("Permissions", report::text(&config.permission_format));
    report::setting(
        "Icons",
        report::toggle(config.show_icons, "enabled", "disabled"),
    );
    report::setting(
        "Include dirs",
        report::toggle(config.include_dirs, "include", "files only"),
    );
    report::setting("Depth limit", report::limit(config.default_depth, "levels"));

    print_section("Sorting & filters");
    report::setting(
        "Sort order",
        report::highlight(describe_sort(&config.default_sort)),
    );
    report::setting(
        "Dirs first",
        report::toggle(config.sort.dirs_first, "yes", "no"),
    );
    report::setting(
        "Sort casing",
        report::toggle(config.sort.case_sensitive, "case sensitive", "ignore case"),
    );
    report::setting(
        "Natural sort",
        report::toggle(config.sort.natural, "natural", "lexical"),
    );
    report::setting(
        "Filter casing",
        report::toggle(
            config.filter.case_sensitive,
            "case sensitive",
            "ignore case",
        ),
    );
    report::setting(
        "Hide dotfiles",
        report::toggle(config.filter.no_dotfiles, "hidden", "show"),
    );
    report::setting(
        "Gitignore filter",
        report::toggle(
            config.filter.respect_gitignore,
            "respect .gitignore",
            "show all files",
        ),
    );
    report::setting(
        "Filter presets",
        format_count(config.filter.presets.len(), "preset"),
    );

    print_section("Formatter defaults");
    report::setting(
        "Long columns",
        format_column_preview(&config.formatters.long.columns),
    );
    report::setting(
        "Long relative",
        report::toggle(
            config.formatters.long.relative_dates,
            "relative",
            "absolute",
        ),
    );
    report::setting(
        "Long date format",
        report::text(report::plain(&config.formatters.long.date_format)),
    );
    report::setting(
        "Hide group",
        report::toggle(config.formatters.long.hide_group, "hidden", "visible"),
    );
    report::setting(
        "Tree max lines",
        report::limit(config.formatters.tree.max_lines, "lines"),
    );
    report::setting(
        "Grid width cap",
        format_plain_number(config.formatters.grid.max_width, "cols"),
    );
    report::setting(
        "Grid ignores width",
        report::toggle(config.formatters.grid.ignore_width, "ignore", "respect"),
    );

    print_section("Plugins & automation");
    report::setting(
        "Plugin dir",
        report::path(report::plain(&config.plugins_dir.to_string_lossy())),
    );
    report::setting("Plugins", format_plugin_list(&config.enabled_plugins));
    report::setting(
        "Shortcuts",
        format_count(config.shortcuts.len(), "shortcut"),
    );
    report::setting(
        "Aliases",
        format_count(config.plugin_aliases.len(), "alias"),
    );

    print_section("Safety & limits");
    report::setting(
        "Recursive guard",
        report::limit(config.listers.recursive.max_entries, "entries"),
    );
    report::setting(
        "Exclude paths",
        format_count(config.exclude_paths.len(), "path"),
    );

    println!(
        "\n{}",
        report::muted("Show all settings with `lla config show-effective`.")
    );
    println!(
        "{}",
        report::muted("Compare defaults with `lla config diff --default`.")
    );
}

fn describe_format(format: &str) -> &str {
    match format {
        "tree" => "Tree (hierarchical)",
        "long" => "Long (detailed)",
        "grid" => "Grid (compact)",
        "table" => "Table (columns)",
        "timeline" => "Timeline",
        "git" => "Git status",
        "sizemap" => "Size map",
        "fuzzy" => "Fuzzy finder",
        _ => "Recommended default",
    }
}

fn describe_sort(sort: &str) -> &str {
    match sort {
        "size" => "Size (small → large)",
        "date" => "Date (newest first)",
        _ => "Name (A→Z)",
    }
}

fn print_section(title: &str) {
    println!("\n{}", report::heading(title));
}

fn format_plain_number(value: usize, noun: &str) -> ColoredString {
    report::highlight(format!("{value} {noun}"))
}

fn format_plugin_list(plugins: &[String]) -> ColoredString {
    if plugins.is_empty() {
        report::muted("(none enabled)")
    } else {
        let preview = format_preview_list(plugins, 5);
        report::highlight(report::plain(&preview))
    }
}

fn format_column_preview(columns: &[String]) -> ColoredString {
    if columns.is_empty() {
        report::muted("(none configured)")
    } else {
        let preview = format_preview_list(columns, 6);
        report::highlight(report::plain(&preview))
    }
}

fn format_count(count: usize, noun: &str) -> ColoredString {
    if count == 0 {
        report::muted("none")
    } else {
        let plural = if count == 1 {
            noun.to_string()
        } else {
            format!("{}s", noun)
        };
        report::highlight(format!("{count} {plural}"))
    }
}

fn format_preview_list(items: &[String], limit: usize) -> String {
    if items.is_empty() {
        return String::new();
    }
    let show = items.len().min(limit);
    let mut preview = items
        .iter()
        .take(show)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let remaining = items.len().saturating_sub(show);
    if remaining > 0 {
        preview.push_str(&format!(" … (+{} more)", remaining));
    }
    preview
}

struct DiffEntry {
    key: String,
    default_value: String,
    effective_value: String,
    source: DiffSource,
}

enum DiffSource {
    Global,
    Profile(PathBuf),
}

fn collect_diff_entries(layers: &ConfigLayers) -> Result<Vec<DiffEntry>> {
    let default_map = flatten_config(&layers.default)?;
    let global_map = flatten_config(&layers.global)?;
    let effective_map = flatten_config(&layers.effective)?;

    let mut entries = Vec::new();
    for (key, effective_value) in &effective_map {
        let default_value = default_map.get(key);
        if default_value == Some(effective_value) {
            continue;
        }

        let global_value = global_map.get(key);
        let source = if let Some(profile) = &layers.profile_path {
            if global_value != Some(effective_value) {
                DiffSource::Profile(profile.clone())
            } else {
                DiffSource::Global
            }
        } else {
            DiffSource::Global
        };

        entries.push(DiffEntry {
            key: key.clone(),
            default_value: option_value_to_string(default_value),
            effective_value: json_value_to_string(effective_value),
            source,
        });
    }

    Ok(entries)
}

fn flatten_config(config: &Config) -> Result<BTreeMap<String, JsonValue>> {
    let root = serde_json::to_value(config)?;
    let mut map = BTreeMap::new();
    flatten_json("", &root, &mut map);
    Ok(map)
}

fn flatten_json(prefix: &str, value: &JsonValue, map: &mut BTreeMap<String, JsonValue>) {
    match value {
        JsonValue::Object(obj) => {
            for (key, child) in obj {
                let next_prefix = if prefix.is_empty() {
                    key.clone()
                } else {
                    format!("{}.{}", prefix, key)
                };
                flatten_json(&next_prefix, child, map);
            }
        }
        _ => {
            if !prefix.is_empty() {
                map.insert(prefix.to_string(), value.clone());
            }
        }
    }
}

fn option_value_to_string(value: Option<&JsonValue>) -> String {
    value
        .map(json_value_to_string)
        .unwrap_or_else(|| "<unset>".to_string())
}

fn json_value_to_string(value: &JsonValue) -> String {
    match value {
        JsonValue::String(s) => format!("\"{}\"", s),
        JsonValue::Number(n) => n.to_string(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Null => "null".to_string(),
        JsonValue::Array(arr) => {
            let items: Vec<String> = arr.iter().map(json_value_to_string).collect();
            format!("[{}]", items.join(", "))
        }
        JsonValue::Object(obj) => {
            let items: Vec<String> = obj
                .iter()
                .map(|(k, v)| format!("{}: {}", k, json_value_to_string(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_date_format_defaults_to_existing_output_shape() {
        let config = Config::default();

        assert_eq!(config.formatters.long.date_format, DEFAULT_LONG_DATE_FORMAT);
    }

    #[test]
    fn generated_config_includes_long_date_format() {
        let content = Config::default().generate_config_content();

        assert!(content.contains("date_format = \"%b %d %H:%M\""));
        assert!(content.contains("%Y-%m-%d %H:%M"));
    }

    #[test]
    fn generated_config_escapes_windows_paths() {
        let config = Config {
            plugins_dir: PathBuf::from(r"C:\Users\runner\.config\lla\plugins"),
            ..Default::default()
        };

        let content = config.generate_config_content();
        let document = content.parse::<TomlValue>().unwrap();

        assert_eq!(
            document.get("plugins_dir").and_then(TomlValue::as_str),
            Some(r"C:\Users\runner\.config\lla\plugins")
        );
    }

    #[test]
    fn config_set_updates_long_date_format() {
        let config_dir = tempfile::tempdir().unwrap();
        let plugins_dir = config_dir.path().join("plugins");
        let config_path = config_dir.path().join("config.toml");
        fs::create_dir(&plugins_dir).unwrap();
        let mut config = Config {
            plugins_dir,
            ..Default::default()
        };

        config
            .set_value_at_path(
                "formatters.long.date_format",
                "%Y-%m-%d %H:%M",
                &config_path,
            )
            .unwrap();

        assert_eq!(config.formatters.long.date_format, "%Y-%m-%d %H:%M");
        assert!(config_path.is_file());
    }

    #[test]
    fn loading_config_is_read_only_and_explicit_save_preserves_custom_settings() {
        let config_dir = tempfile::tempdir().unwrap();
        let plugins_dir = config_dir.path().join("missing-plugins");
        let config_path = config_dir.path().join("config.toml");
        let config = Config {
            plugins_dir: plugins_dir.clone(),
            ..Default::default()
        };
        fs::write(&config_path, config.generate_config_content()).unwrap();

        let loaded = Config::load(&config_path).unwrap();

        assert_eq!(loaded.plugins_dir, plugins_dir);
        assert!(!loaded.plugins_dir.exists());
        fs::write(
            &config_path,
            format!(
                "{}\n# Keep me\n[plugin_aliases]\nabc = 'abc_plugin'\n[custom]\nanswer = 42\n",
                config.generate_config_content()
            ),
        )
        .unwrap();
        let mut config = Config::load(&config_path).unwrap();
        config.show_icons = !config.show_icons;
        config.save(&config_path).unwrap();
        let text = fs::read_to_string(&config_path).unwrap();
        assert!(text.contains("# Keep me") && text.contains("answer = 42"));
        assert_eq!(
            Config::load(&config_path).unwrap().plugin_aliases["abc"],
            "abc_plugin"
        );
    }

    #[test]
    fn long_date_format_rejects_empty_and_invalid_formats() {
        assert!(validate_long_date_format("formatters.long.date_format", "").is_err());
        assert!(validate_long_date_format("formatters.long.date_format", "%Q").is_err());
    }

    #[cfg(feature = "dynamic-plugins")]
    #[test]
    fn dynamic_build_rejects_missing_enabled_plugins() {
        let config_dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            plugins_dir: config_dir.path().join("plugins"),
            ..Default::default()
        };
        fs::create_dir(&config.plugins_dir).unwrap();
        config.enabled_plugins = vec!["missing_plugin".to_string()];

        assert!(config.validate().is_err());
    }

    #[cfg(not(feature = "dynamic-plugins"))]
    #[test]
    fn static_build_ignores_enabled_plugins_during_validation() {
        let config_dir = tempfile::tempdir().unwrap();
        let mut config = Config {
            plugins_dir: config_dir.path().join("plugins"),
            ..Default::default()
        };
        fs::create_dir(&config.plugins_dir).unwrap();
        config.enabled_plugins = vec!["missing_plugin".to_string()];

        assert!(config.validate().is_ok());
    }
}
