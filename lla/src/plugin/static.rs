use crate::commands::args::PluginOutputFormat;
use crate::config::Config;
use crate::error::{LlaError, Result};
use lla_plugin_interface::{proto, ActionInfo};
use std::collections::HashSet;
use std::path::PathBuf;

#[path = "catalog.rs"]
pub(crate) mod catalog;

pub(crate) fn diagnose_packages(_dirs: &[PathBuf]) -> Vec<(String, bool, String)> {
    Vec::new()
}

pub const DYNAMIC_PLUGINS_AVAILABLE: bool = false;
pub const DYNAMIC_PLUGINS_UNAVAILABLE: &str =
    "Dynamic plugins are unavailable in this build; install a full-featured lla binary.";

pub(crate) fn ensure_wasm_runtime_available(plugin_name: &str) -> Result<()> {
    Err(LlaError::Plugin(format!(
        "Plugin '{plugin_name}' is a WASM component, but this lla build does not include WASM plugin support; rebuild with '--features wasm-plugins' or use an official full-featured binary"
    )))
}

pub struct PluginManager {
    pub enabled_plugins: HashSet<String>,
}

impl PluginManager {
    pub fn apply_overrides(&mut self, enable: &[String], disable: &[String]) -> Result<()> {
        if enable.is_empty() && disable.is_empty() {
            Ok(())
        } else {
            Err(unavailable())
        }
    }

    pub fn reset_listing_cache(&mut self) {}

    pub fn query(
        &mut self,
        _entries: &mut Vec<proto::DecoratedEntry>,
        args: &crate::commands::args::Args,
    ) -> Result<bool> {
        if args.where_filters.is_empty()
            && matches!(args.sort_by.as_str(), "name" | "date" | "size")
        {
            Ok(false)
        } else {
            Err(unavailable())
        }
    }

    pub fn new(_config: Config) -> Self {
        Self {
            enabled_plugins: HashSet::new(),
        }
    }

    pub fn perform_plugin_action(
        &mut self,
        _plugin_name: &str,
        _action: &str,
        _args: &[String],
    ) -> Result<()> {
        Err(unavailable())
    }

    pub fn run_plugin_action(
        &mut self,
        _plugin_name: &str,
        _action: &str,
        _args: &[String],
        _output: PluginOutputFormat,
    ) -> Result<()> {
        Err(unavailable())
    }

    pub fn list_plugins(&mut self) -> Vec<(String, String, String)> {
        Vec::new()
    }

    pub fn get_plugin_actions(&mut self, _plugin_name: &str) -> Result<Vec<ActionInfo>> {
        Err(unavailable())
    }

    pub fn discover_plugin_paths(&mut self, _plugin_dirs: &[PathBuf]) -> Result<()> {
        Ok(())
    }

    pub fn discover_plugin_paths_named(
        &mut self,
        _plugin_dirs: &[PathBuf],
        _names: &HashSet<String>,
    ) -> Result<()> {
        Ok(())
    }

    pub fn doctor(&self, _paths: &[PathBuf]) -> Result<bool> {
        Err(unavailable())
    }

    pub fn print_manifest(&self, _plugin_name: &str, _permissions_only: bool) -> Result<()> {
        Err(unavailable())
    }

    pub fn enable_plugin(&mut self, _name: &str) -> Result<()> {
        Err(unavailable())
    }

    pub fn disable_plugin(&mut self, _name: &str) -> Result<()> {
        Err(unavailable())
    }

    pub fn decorate_entry(&mut self, _entry: &mut proto::DecoratedEntry, _format: &str) {}

    pub fn decorate_entries(&mut self, _entries: &mut [proto::DecoratedEntry], _format: &str) {}

    pub fn prepare_format_fields(&mut self, _entries: &[proto::DecoratedEntry], _format: &str) {}

    pub fn format_fields(&mut self, _entry: &proto::DecoratedEntry, _format: &str) -> Vec<String> {
        Vec::new()
    }

    pub fn clean_plugins(&mut self, _plugins_dir: &std::path::Path) -> Result<()> {
        Err(unavailable())
    }
}

fn unavailable() -> LlaError {
    LlaError::Plugin(DYNAMIC_PLUGINS_UNAVAILABLE.to_string())
}
