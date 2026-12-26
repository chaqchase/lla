//! Offline discovery reads trusted inventory data, never plugin code.
use crate::config::Config;
use crate::error::Result;
use crate::scan::format::width;
use crate::theme::report;
use lla_plugin_interface::manifest::{PluginManifest, PluginRuntime};
use std::collections::BTreeMap;
use std::path::PathBuf;

// A static musl binary cannot dlopen a shared library. Its embedded WASM
// runtime can still execute components on supported architectures.
pub(crate) const STATIC_MUSL: bool = cfg!(all(target_env = "musl", target_feature = "crt-static"));
pub(crate) const NATIVE_UNAVAILABLE: &str =
    "Native plugins are unavailable on static musl. Use a dynamically linked build for native plugins.";

pub(crate) fn ensure_native_runtime() -> Result<()> {
    if STATIC_MUSL {
        return Err(crate::error::LlaError::Plugin(NATIVE_UNAVAILABLE.into()));
    }
    Ok(())
}

pub(super) fn bundled() -> Result<Vec<PluginManifest>> {
    let mut manifests: Vec<PluginManifest> = serde_json::from_str(include_str!("catalog.json"))?;
    for manifest in &mut manifests {
        manifest.plugin.version = env!("CARGO_PKG_VERSION").into();
    }
    Ok(manifests)
}

#[cfg(feature = "dynamic-plugins")]
mod installed {
    use super::*;
    use crate::error::LlaError;
    use crate::plugin::{
        is_regular_directory, is_regular_file, package, resolve_manifest_entrypoint,
    };
    use lla_plugin_interface::{manifest::MANIFEST_FILE_NAME, PLUGIN_API_VERSION};
    use std::{fs, path::Path};

    fn packages(dirs: &[PathBuf]) -> Vec<(PathBuf, Result<PluginManifest>)> {
        let mut rows = Vec::new();
        for dir in dirs {
            if !dir.is_dir() {
                continue;
            }
            let entries = match fs::read_dir(dir) {
                Ok(entries) => entries,
                Err(err) => {
                    rows.push((dir.clone(), Err(err.into())));
                    continue;
                }
            };
            let mut paths = entries.flatten().map(|e| e.path()).collect::<Vec<_>>();
            paths.sort();
            for path in paths {
                let source = path.join(MANIFEST_FILE_NAME);
                if is_regular_directory(&path) && is_regular_file(&source) {
                    rows.push((
                        path,
                        PluginManifest::from_path(&source).map_err(LlaError::Plugin),
                    ));
                }
            }
        }
        rows
    }

    fn verify(dir: &Path, manifest: &PluginManifest) -> Result<()> {
        let entry =
            resolve_manifest_entrypoint(dir, &manifest.plugin.entrypoint).ok_or_else(|| {
                LlaError::Plugin(format!("Missing entrypoint for {}", manifest.plugin.name))
            })?;
        if !package::verify_read_only(&entry).map_err(LlaError::Plugin)? {
            return Err(LlaError::Plugin(format!(
                "Missing checksums.toml for {}",
                manifest.plugin.name
            )));
        }
        Ok(())
    }

    pub(crate) fn inspect(dirs: &[PathBuf], name: &str) -> Result<PluginManifest> {
        for (path, result) in packages(dirs) {
            let manifest = match result {
                Ok(m) if m.plugin.name == name || m.plugin.id == name => m,
                Err(error) if path.file_name().is_some_and(|n| n == name) => return Err(error),
                _ => continue,
            };
            verify(&path, &manifest)?;
            return Ok(manifest);
        }
        Err(LlaError::Plugin(format!(
            "Plugin '{name}' has no installed v3 manifest. Try 'lla plugin search {name}'."
        )))
    }

    pub(crate) fn diagnose_packages(dirs: &[PathBuf]) -> Vec<(String, bool, String)> {
        packages(dirs)
            .into_iter()
            .map(|(path, result)| {
                let mut name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                let check = result.and_then(|m| {
                    name.clone_from(&m.plugin.name);
                    verify(&path, &m)?;
                    if !m.supports_host_api(PLUGIN_API_VERSION) {
                        return Err(LlaError::Plugin(format!(
                            "Incompatible with host API {PLUGIN_API_VERSION}"
                        )));
                    }
                    if m.plugin.runtime == PluginRuntime::WasmComponent {
                        crate::plugin::ensure_wasm_runtime_available(&name)?;
                        let grants = crate::plugin::grants::GrantStore::load(
                            &crate::plugin::grants::GrantStore::path(path.parent().unwrap()),
                        )
                        .map_err(LlaError::Plugin)?;
                        if !grants.approves(&m) {
                            return Err(LlaError::Plugin("WASM permissions need approval".into()));
                        }
                    } else {
                        ensure_native_runtime()?;
                    }
                    Ok(format!(
                        "v{} manifest and checksums verified",
                        m.plugin.version
                    ))
                });
                match check {
                    Ok(message) => (name, true, message),
                    Err(error) => (name, false, error.to_string()),
                }
            })
            .collect()
    }

    pub(super) fn merge(dirs: &[PathBuf], found: &mut BTreeMap<String, (PluginManifest, bool)>) {
        for (dir, result) in packages(dirs) {
            match result.and_then(|manifest| {
                verify(&dir, &manifest)?;
                Ok(manifest)
            }) {
                Ok(m) => {
                    if !found
                        .get(&m.plugin.name)
                        .is_some_and(|(_, installed)| *installed)
                    {
                        found.insert(m.plugin.name.clone(), (m, true));
                    }
                }
                Err(e) => eprintln!(
                    "{} {}: {}",
                    report::warning("Ignoring"),
                    report::path(crate::scan::format::visible(&dir)),
                    report::plain(&e.to_string())
                ),
            }
        }
    }
}

#[cfg(feature = "dynamic-plugins")]
pub(crate) use installed::{diagnose_packages, inspect};

#[cfg(feature = "dynamic-plugins")]
fn install_hint(name: &str, prebuilt: bool) -> String {
    if prebuilt {
        format!("Install it with 'lla install --prebuilt {name}'. ")
    } else {
        format!("Build it from source with 'lla install --git https://github.com/chaqchase/lla {name}'. ")
    }
}

#[cfg(feature = "dynamic-plugins")]
pub(super) fn unavailable_field(dirs: &[PathBuf], key: &str) -> Result<String> {
    let mut found = BTreeMap::new();
    for m in bundled()? {
        found.insert(m.plugin.name.clone(), (m, false));
    }
    installed::merge(dirs, &mut found);
    for (name, (m, installed)) in found {
        if m.fields
            .iter()
            .any(|f| f.name == key || format!("{name}.{}", f.name) == key)
        {
            if m.plugin.runtime == PluginRuntime::Native {
                ensure_native_runtime()?;
            }
            let install = if installed {
                String::new()
            } else {
                install_hint(&name, crate::installer::has_prebuilt_plugins())
            };
            return Ok(format!("Plugin field '{key}' needs '{name}'. {install}Enable it with '--enable-plugin {name}'."));
        }
    }
    Ok(format!("Unknown plugin field '{key}'. Check 'lla plugin fields' and enable the provider with --enable-plugin."))
}

fn availability(manifest: &PluginManifest, installed: bool) -> &'static str {
    if !super::DYNAMIC_PLUGINS_AVAILABLE {
        "requires a build with dynamic-plugins"
    } else if !manifest.supports_host_api(lla_plugin_interface::PLUGIN_API_VERSION) {
        "incompatible host API"
    } else if manifest.plugin.runtime == PluginRuntime::WasmComponent {
        if super::ensure_wasm_runtime_available(&manifest.plugin.name).is_ok() {
            "WASM • scoped grants"
        } else {
            "WASM runtime unavailable"
        }
    } else if STATIC_MUSL {
        NATIVE_UNAVAILABLE
    } else if !installed && !crate::installer::has_prebuilt_plugins() {
        "native • source installation required"
    } else {
        "native • fully trusted"
    }
}

pub(super) fn api(manifest: &PluginManifest) -> String {
    let p = &manifest.plugin;
    if p.api_min == p.api_max {
        p.api_min.to_string()
    } else {
        format!("{}–{}", p.api_min, p.api_max)
    }
}

// Keep short labels with their values. Long lists of capabilities or
// permissions continue on indented lines without hiding any of the scopes.
pub(super) fn attribute(key: &str, value: impl std::fmt::Display) {
    let label = report::label(format!("{key}:"));
    let value = report::plain(&value.to_string());
    if 4 + width(key) + width(&value) <= report::width() {
        println!("  {label} {}", report::text(value));
    } else {
        println!("  {label}");
        for line in report::wrap(&value, report::width().saturating_sub(4)) {
            println!("    {}", report::text(line));
        }
    }
}

pub(super) fn description(value: &str) {
    for line in report::wrap(&report::plain(value), report::width().saturating_sub(2)) {
        println!("  {}", report::text(line));
    }
}

/// A missing search term means display field descriptors only.
pub(crate) fn display(dirs: &[PathBuf], term: Option<&str>, config: &Config) -> Result<()> {
    let mut found = BTreeMap::new();
    for manifest in bundled()? {
        found.insert(manifest.plugin.name.clone(), (manifest, false));
    }
    #[cfg(feature = "dynamic-plugins")]
    installed::merge(dirs, &mut found);
    #[cfg(not(feature = "dynamic-plugins"))]
    let _ = dirs;
    let mut matches = 0;
    let field_width = if term.is_none() {
        println!("{}", report::heading("Plugin fields"));
        // Allow for the indent, gaps, type, flags and availability columns.
        let fixed = 2 + 3 * 2 + 9 + 14 + "[not installed]".len();
        found
            .iter()
            .flat_map(|(name, (manifest, _))| {
                manifest
                    .fields
                    .iter()
                    .map(move |f| width(name) + 1 + width(&f.name))
            })
            .max()
            .unwrap_or(0)
            .min(report::width().saturating_sub(fixed))
    } else {
        0
    };
    for (name, (manifest, installed)) in found {
        let state = if !installed {
            report::muted("[not installed]")
        } else if config
            .enabled_plugins
            .iter()
            .any(|enabled| config.resolve_plugin_alias(enabled) == name)
        {
            report::success("[installed, enabled]")
        } else {
            report::label("[installed, disabled]")
        };
        let Some(term) = term else {
            for f in &manifest.fields {
                let full = report::plain(&format!("{name}.{}", f.name));
                let padding = " ".repeat(field_width.saturating_sub(width(&full)));
                let flags = match (f.filterable, f.sortable) {
                    (true, true) => "--where --sort",
                    (true, false) => "--where",
                    (false, true) => "--sort",
                    (false, false) => "display only",
                };
                let kind = format!("{:?}", f.field_type);
                let padded = width(&full) <= field_width && state.len() <= "[not installed]".len();
                println!(
                    "{}",
                    report::row(
                        2,
                        &[
                            report::highlight(format!("{full}{padding}")),
                            report::label(if padded { format!("{kind:<9}") } else { kind }),
                            report::text(if padded {
                                format!("{flags:<14}")
                            } else {
                                flags.to_owned()
                            }),
                            state.clone()
                        ]
                    )
                );
            }
            continue;
        };
        let query = term.to_lowercase();
        let p = &manifest.plugin;
        if ![&p.name, &p.description, &p.id]
            .iter()
            .any(|value| value.to_lowercase().contains(&query))
            && !manifest
                .fields
                .iter()
                .any(|f| f.name.to_lowercase().contains(&query))
            && !manifest
                .actions
                .iter()
                .any(|a| a.id.to_lowercase().contains(&query))
        {
            continue;
        }
        if matches > 0 {
            println!();
        }
        matches += 1;
        println!(
            "{}",
            report::row(
                0,
                &[
                    report::heading(report::plain(&format!("{name} v{}", p.version))),
                    state,
                ]
            )
        );
        description(&p.description);
        attribute(
            "Runtime",
            format!(
                "{} · API {}",
                availability(&manifest, installed),
                api(&manifest)
            ),
        );
        let permissions = &manifest.permissions;
        let mut scopes = permissions.filesystem.clone();
        scopes.extend(
            permissions
                .network
                .iter()
                .map(|domain| format!("network:{domain}")),
        );
        for (permission, granted) in [
            ("process", permissions.process),
            ("clipboard", permissions.clipboard),
            ("open-url", permissions.open_url),
        ] {
            if granted {
                scopes.push(permission.into());
            }
        }
        attribute(
            "Declared permissions",
            if scopes.is_empty() {
                "none".to_string()
            } else {
                scopes.join(", ")
            },
        );
        if STATIC_MUSL && p.runtime == PluginRuntime::Native {
            continue;
        }
        let example = manifest
            .actions
            .iter()
            .find(|a| a.id.to_lowercase().contains(&query))
            .and_then(|a| a.examples.first())
            .or_else(|| manifest.actions.iter().flat_map(|a| &a.examples).next());
        let fallback = format!("lla --enable-plugin {name}");
        println!(
            "  {}",
            report::highlight(report::plain(example.unwrap_or(&fallback)))
        );
    }
    if matches == 0 && term.is_some() {
        println!("{}", report::muted("No matching plugins."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "dynamic-plugins")]
    #[test]
    fn missing_provider_suggests_an_available_install_source() {
        let source = install_hint("code_complexity", false);
        assert!(
            source.contains("lla install --git https://github.com/chaqchase/lla code_complexity")
        );
        assert!(!source.contains("--prebuilt"));
        assert!(install_hint("code_complexity", true)
            .contains("lla install --prebuilt code_complexity"));
    }

    #[test]
    fn offline_index_matches_bundled_manifests() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins");
        let catalog = bundled().unwrap();
        assert!(!catalog.is_empty());
        for entry in &catalog {
            entry.validate().unwrap();
            if root.is_dir() {
                let actual =
                    PluginManifest::from_path(&root.join(&entry.plugin.name).join("plugin.toml"))
                        .unwrap();
                assert_eq!(actual.plugin, entry.plugin);
                assert_eq!(actual.fields, entry.fields);
                assert_eq!(actual.permissions, entry.permissions);
                assert_eq!(actual.capabilities, entry.capabilities);
                assert_eq!(actual.actions.len(), entry.actions.len());
                for (action, indexed) in actual.actions.iter().zip(&entry.actions) {
                    assert_eq!(action.id, indexed.id);
                    assert_eq!(action.examples, indexed.examples);
                }
            }
        }
        if root.is_dir() {
            assert_eq!(
                catalog.len(),
                root.read_dir()
                    .unwrap()
                    .flatten()
                    .filter(|entry| entry.path().join("plugin.toml").exists())
                    .count()
            );
        }
    }
}
