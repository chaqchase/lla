use crate::commands::args::PluginOutputFormat;
use crate::config::Config;
use crate::error::{LlaError, Result};
use crate::scan::format::visible;
use crate::theme::report;
use dashmap::DashMap;
use libloading::Library;
use lla_plugin_interface::{
    manifest::{
        ActionArgument, ActionArgumentType, ActionDescriptor, ActionOutputSchema, FieldType,
        ManifestValue, PluginManifest, PluginRuntime, MANIFEST_FILE_NAME,
    },
    proto::{self, plugin_message::Message, PluginMessage},
    ActionInfo, PluginApiV3, MAX_BATCH_ENTRIES, MAX_RESPONSE_BYTES, PLUGIN_API_VERSION,
    PLUGIN_CREATE_SYMBOL_V3,
};
use object::{Object as _, ObjectSymbol as _};
use once_cell::sync::Lazy;
use prost::Message as _;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};

pub(crate) mod catalog;
pub(crate) mod grants;
mod human;
pub(crate) mod install;
pub(crate) mod package;
pub(crate) use catalog::diagnose_packages;
mod query;
#[cfg(all(
    feature = "wasm-plugins",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod wasm_runtime;

#[derive(Clone, Default)]
struct CachedDecoration {
    custom_fields: HashMap<String, String>,
    typed_fields: HashMap<String, proto::TypedValue>,
}

type DecorationCache = DashMap<(String, String, String), CachedDecoration>;
static DECORATION_CACHE: Lazy<DecorationCache> = Lazy::new(DashMap::new);

struct ScopedEnvVar {
    key: &'static str,
    previous: Option<std::ffi::OsString>,
}

impl ScopedEnvVar {
    fn set_path(key: &'static str, value: &Path) -> Self {
        let previous = std::env::var_os(key);
        std::env::set_var(key, value);
        Self { key, previous }
    }
}

impl Drop for ScopedEnvVar {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            std::env::set_var(self.key, previous);
        } else {
            std::env::remove_var(self.key);
        }
    }
}

pub const DYNAMIC_PLUGINS_AVAILABLE: bool = true;
pub const DYNAMIC_PLUGINS_UNAVAILABLE: &str =
    "Dynamic plugins are unavailable in this build; install a full-featured lla binary.";

pub(crate) fn wasm_runtime_supported(architecture: &str) -> bool {
    matches!(architecture, "x86_64" | "aarch64")
}

fn wasm_runtime_platform_supported(os: &str, architecture: &str) -> bool {
    wasm_runtime_supported(architecture) && !matches!(os, "netbsd" | "openbsd")
}

fn ensure_wasm_runtime_available_for(
    plugin_name: &str,
    os: &str,
    architecture: &str,
    feature_enabled: bool,
) -> Result<()> {
    if !wasm_runtime_platform_supported(os, architecture) {
        return Err(LlaError::Plugin(format!(
            "Plugin '{plugin_name}' is a WASM component, but the embedded Wasmtime runtime is unsupported on {os}/{architecture}"
        )));
    }
    if !feature_enabled {
        return Err(LlaError::Plugin(format!(
            "Plugin '{plugin_name}' is a WASM component, but this lla build does not include WASM plugin support; rebuild with '--features wasm-plugins' or use an official full-featured binary"
        )));
    }
    Ok(())
}

pub(crate) fn ensure_wasm_runtime_available(plugin_name: &str) -> Result<()> {
    ensure_wasm_runtime_available_for(
        plugin_name,
        std::env::consts::OS,
        std::env::consts::ARCH,
        cfg!(feature = "wasm-plugins"),
    )
}

enum PluginHandle {
    Native(*mut PluginApiV3),
    #[cfg(all(
        feature = "wasm-plugins",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    Wasm(Box<std::sync::Mutex<wasm_runtime::WasmPlugin>>),
}

impl Drop for PluginHandle {
    fn drop(&mut self) {
        match self {
            Self::Native(api) => unsafe {
                if !api.is_null() {
                    ((**api).destroy)(*api);
                    *api = std::ptr::null_mut();
                }
            },
            #[cfg(all(
                feature = "wasm-plugins",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))]
            Self::Wasm(_) => {}
        }
    }
}

struct LoadedPlugin {
    // `api` must be destroyed before the dynamic library is unloaded. Rust
    // drops fields in declaration order, so keep it before `_library`.
    api: PluginHandle,
    // The library must outlive every function pointer stored in `api`.
    _library: Option<Library>,
    path: PathBuf,
    embedded_manifest: PluginManifest,
}

impl PluginHandle {
    unsafe fn send(&self, request: &[u8], _timeout: std::time::Duration) -> Result<Vec<u8>> {
        match self {
            Self::Native(api) => {
                let response =
                    ((**api).handle_request)((**api).context, request.as_ptr(), request.len());
                if response.ptr.is_null() {
                    return Err(LlaError::Plugin(
                        "Plugin returned an empty response".to_string(),
                    ));
                }
                if response.len > MAX_RESPONSE_BYTES {
                    ((**api).free_response)(response);
                    return Err(LlaError::Plugin(format!(
                        "Plugin response exceeds the {} MiB limit",
                        MAX_RESPONSE_BYTES / (1024 * 1024)
                    )));
                }
                let bytes = std::slice::from_raw_parts(response.ptr, response.len).to_vec();
                ((**api).free_response)(response);
                Ok(bytes)
            }
            #[cfg(all(
                feature = "wasm-plugins",
                any(target_arch = "x86_64", target_arch = "aarch64")
            ))]
            Self::Wasm(plugin) => plugin
                .lock()
                .map_err(|_| LlaError::Plugin("WASM plugin state is poisoned".to_string()))?
                .send(request, _timeout),
        }
    }
}

fn normalize_plugin_format(format: &str) -> Option<&'static str> {
    match format {
        "default" => Some("default"),
        "long" => Some("long"),
        "table" => Some("long"),
        "tree" => Some("tree"),
        "grid" => Some("grid"),
        "recursive" => Some("recursive"),
        "sizemap" => Some("sizemap"),
        "timeline" => Some("timeline"),
        "git" => Some("git"),
        "fuzzy" => Some("fuzzy"),
        _ => None,
    }
}

fn plugin_name_hint(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    Some(stem.strip_prefix("lib").unwrap_or(stem).to_string())
}

fn detect_legacy_plugin_api(path: &Path) -> Option<u32> {
    let bytes = fs::read(path).ok()?;
    let object = object::File::parse(bytes.as_slice()).ok()?;
    let mut names = object
        .dynamic_symbols()
        .chain(object.symbols())
        .filter_map(|symbol| symbol.name().ok());
    if names.any(|name| name.ends_with("_plugin_create_v2")) {
        return Some(2);
    }
    let mut names = object
        .dynamic_symbols()
        .chain(object.symbols())
        .filter_map(|symbol| symbol.name().ok());
    names
        .any(|name| name.ends_with("_plugin_create"))
        .then_some(1)
}

fn scalar_value(value: &str, argument: &ActionArgument) -> Result<proto::TypedValue> {
    use proto::typed_value::Value;
    let parsed = match argument.argument_type {
        ActionArgumentType::String => Value::StringValue(value.to_string()),
        ActionArgumentType::Path => Value::PathValue(value.to_string()),
        ActionArgumentType::Integer => Value::IntegerValue(value.parse().map_err(|_| {
            LlaError::Plugin(format!("argument '{}' expects an integer", argument.name))
        })?),
        ActionArgumentType::Float => Value::FloatValue(value.parse().map_err(|_| {
            LlaError::Plugin(format!("argument '{}' expects a number", argument.name))
        })?),
        ActionArgumentType::Boolean => Value::BooleanValue(value.parse().map_err(|_| {
            LlaError::Plugin(format!(
                "argument '{}' expects true or false",
                argument.name
            ))
        })?),
    };
    let typed = proto::TypedValue {
        value: Some(parsed),
    };
    validate_action_value(&typed, argument)?;
    Ok(typed)
}

fn manifest_value(value: &ManifestValue, kind: ActionArgumentType) -> proto::TypedValue {
    use proto::typed_value::Value;
    let value = match (value, kind) {
        (ManifestValue::String(value), ActionArgumentType::Path) => Value::PathValue(value.clone()),
        (ManifestValue::String(value), _) => Value::StringValue(value.clone()),
        (ManifestValue::Integer(value), ActionArgumentType::Float) => {
            Value::FloatValue(*value as f64)
        }
        (ManifestValue::Integer(value), _) => Value::IntegerValue(*value),
        (ManifestValue::Float(value), _) => Value::FloatValue(*value),
        (ManifestValue::Boolean(value), _) => Value::BooleanValue(*value),
    };
    proto::TypedValue { value: Some(value) }
}

fn validate_action_value(value: &proto::TypedValue, argument: &ActionArgument) -> Result<()> {
    use proto::typed_value::Value;
    let choice_matches = |choice: &ManifestValue| {
        let candidate = manifest_value(choice, argument.argument_type);
        candidate == *value
    };
    if !argument.choices.is_empty() && !argument.choices.iter().any(choice_matches) {
        return Err(LlaError::Plugin(format!(
            "argument '{}' is not one of the allowed choices",
            argument.name
        )));
    }
    let numeric = match value.value.as_ref() {
        Some(Value::IntegerValue(value)) => Some(*value as f64),
        Some(Value::FloatValue(value)) => Some(*value),
        _ => None,
    };
    if numeric
        .zip(argument.min)
        .is_some_and(|(value, min)| value < min)
    {
        return Err(LlaError::Plugin(format!(
            "argument '{}' is below its minimum",
            argument.name
        )));
    }
    if numeric
        .zip(argument.max)
        .is_some_and(|(value, max)| value > max)
    {
        return Err(LlaError::Plugin(format!(
            "argument '{}' is above its maximum",
            argument.name
        )));
    }
    Ok(())
}

fn parse_action_arguments(
    action: &ActionDescriptor,
    raw: &[String],
) -> Result<HashMap<String, proto::TypedValue>> {
    let option_arguments = action
        .arguments
        .iter()
        .filter_map(|argument| {
            argument
                .option
                .as_ref()
                .map(|option| (option.as_str(), argument))
        })
        .collect::<HashMap<_, _>>();
    let mut positional = action
        .arguments
        .iter()
        .filter(|argument| argument.position.is_some())
        .collect::<Vec<_>>();
    positional.sort_by_key(|argument| argument.position);
    let mut values = HashMap::<String, Vec<proto::TypedValue>>::new();
    let mut position = 0usize;
    let mut index = 0usize;
    while index < raw.len() {
        let token = &raw[index];
        if token.starts_with("--") {
            let (option, inline) = token
                .split_once('=')
                .map_or((token.as_str(), None), |(option, value)| {
                    (option, Some(value))
                });
            let argument = option_arguments.get(option).ok_or_else(|| {
                LlaError::Plugin(format!(
                    "unknown option '{option}' for action '{}'",
                    action.id
                ))
            })?;
            let value = if argument.argument_type == ActionArgumentType::Boolean && inline.is_none()
            {
                "true"
            } else if let Some(value) = inline {
                value
            } else {
                index += 1;
                raw.get(index).map(String::as_str).ok_or_else(|| {
                    LlaError::Plugin(format!("option '{option}' requires a value"))
                })?
            };
            values
                .entry(argument.name.clone())
                .or_default()
                .push(scalar_value(value, argument)?);
        } else {
            let argument = positional.get(position).ok_or_else(|| {
                LlaError::Plugin(format!(
                    "too many positional arguments for action '{}'",
                    action.id
                ))
            })?;
            values
                .entry(argument.name.clone())
                .or_default()
                .push(scalar_value(token, argument)?);
            if !argument.repeatable {
                position += 1;
            }
        }
        index += 1;
    }

    let mut typed = HashMap::new();
    for argument in &action.arguments {
        let mut supplied = values.remove(&argument.name).unwrap_or_default();
        if supplied.len() > 1 && !argument.repeatable {
            return Err(LlaError::Plugin(format!(
                "argument '{}' cannot be repeated",
                argument.name
            )));
        }
        if supplied.is_empty() {
            if let Some(default) = &argument.default {
                supplied.push(manifest_value(default, argument.argument_type));
            } else if argument.required {
                return Err(LlaError::Plugin(format!(
                    "missing required argument '{}'",
                    argument.name
                )));
            } else {
                continue;
            }
        }
        let value = if argument.repeatable {
            proto::TypedValue {
                value: Some(proto::typed_value::Value::ListValue(proto::ListValue {
                    values: supplied,
                })),
            }
        } else {
            supplied.pop().unwrap()
        };
        typed.insert(argument.name.clone(), value);
    }
    Ok(typed)
}

fn typed_value_json(value: &proto::TypedValue) -> serde_json::Value {
    use proto::typed_value::Value;
    match value.value.as_ref() {
        None | Some(Value::NullValue(_)) => serde_json::Value::Null,
        Some(Value::StringValue(value) | Value::PathValue(value)) => value.clone().into(),
        Some(Value::IntegerValue(value)) => (*value).into(),
        Some(Value::FloatValue(value)) => serde_json::Number::from_f64(*value)
            .map_or(serde_json::Value::Null, serde_json::Value::Number),
        Some(Value::BooleanValue(value)) => (*value).into(),
        Some(Value::BytesValue(value) | Value::TimestampValue(value)) => (*value).into(),
        Some(Value::ListValue(value)) => {
            serde_json::Value::Array(value.values.iter().map(typed_value_json).collect())
        }
        Some(Value::ObjectValue(value)) => serde_json::Value::Object(
            value
                .fields
                .iter()
                .map(|(key, value)| (key.clone(), typed_value_json(value)))
                .collect(),
        ),
    }
}

fn typed_value_plain(value: &proto::TypedValue) -> String {
    use proto::typed_value::Value;
    match &value.value {
        None | Some(Value::NullValue(_)) => String::new(),
        Some(Value::StringValue(value) | Value::PathValue(value)) => value.clone(),
        Some(Value::IntegerValue(value)) => value.to_string(),
        Some(Value::FloatValue(value)) => value.to_string(),
        Some(Value::BooleanValue(value)) => value.to_string(),
        Some(Value::BytesValue(value) | Value::TimestampValue(value)) => value.to_string(),
        Some(Value::ListValue(_) | Value::ObjectValue(_)) => typed_value_json(value).to_string(),
    }
}

fn typed_value_matches_field(value: &proto::TypedValue, field: FieldType) -> bool {
    use proto::typed_value::Value;
    matches!(
        (value.value.as_ref(), field),
        (Some(Value::StringValue(_)), FieldType::String)
            | (Some(Value::IntegerValue(_)), FieldType::Integer)
            | (Some(Value::FloatValue(_)), FieldType::Float)
            | (Some(Value::BooleanValue(_)), FieldType::Boolean)
            | (Some(Value::BytesValue(_)), FieldType::Bytes)
            | (Some(Value::TimestampValue(_)), FieldType::Timestamp)
            | (Some(Value::PathValue(_)), FieldType::Path)
    )
}

pub struct PluginManager {
    plugins: HashMap<String, LoadedPlugin>,
    loaded_paths: HashSet<PathBuf>,
    manifests: HashMap<String, PluginManifest>,
    shadowed_plugins: Vec<(String, PathBuf)>,
    pub enabled_plugins: HashSet<String>,
    config: Config,
    formatted_fields: HashMap<(String, String, String), Vec<String>>,
}

impl PluginManager {
    pub fn new(config: Config) -> Self {
        let enabled_plugins = config
            .enabled_plugins
            .iter()
            .map(|name| config.resolve_plugin_alias(name))
            .collect();
        PluginManager {
            plugins: HashMap::new(),
            loaded_paths: HashSet::new(),
            manifests: HashMap::new(),
            shadowed_plugins: Vec::new(),
            enabled_plugins,
            config,
            formatted_fields: HashMap::new(),
        }
    }

    fn convert_metadata(metadata: &std::fs::Metadata) -> proto::EntryMetadata {
        crate::utils::fs_metadata::from_metadata(metadata)
    }

    fn send_request(&self, plugin_name: &str, request: PluginMessage) -> Result<PluginMessage> {
        if let Some(plugin) = self.plugins.get(plugin_name) {
            let mut buf = Vec::with_capacity(request.encoded_len());
            request.encode(&mut buf).map_err(|e| {
                LlaError::Plugin(format!(
                    "Failed to encode request for plugin '{}': {}",
                    plugin_name, e
                ))
            })?;

            let timeout = if matches!(request.message, Some(Message::Action(_))) {
                std::time::Duration::from_secs(60)
            } else {
                std::time::Duration::from_secs(5)
            };
            let response_vec = unsafe { plugin.api.send(&buf, timeout) }.map_err(|error| {
                LlaError::Plugin(format!("Plugin '{}' failed: {}", plugin_name, error))
            })?;
            let response = proto::PluginMessage::decode(&response_vec[..]).map_err(|e| {
                LlaError::Plugin(format!(
                    "Failed to decode response from plugin '{}': {}",
                    plugin_name, e
                ))
            })?;
            if let Some(Message::StructuredErrorResponse(error)) = &response.message {
                return Err(LlaError::Plugin(format!(
                    "{} [{}]",
                    error.message, error.code
                )));
            }
            Ok(response)
        } else {
            Err(LlaError::Plugin(format!(
                "Plugin '{}' not found",
                plugin_name
            )))
        }
    }

    pub fn perform_plugin_action(
        &mut self,
        plugin_name: &str,
        action: &str,
        args: &[String],
    ) -> Result<()> {
        human::warn("'lla plugin <plugin> <action>' is deprecated. Use 'lla plugin run <plugin> <action> -- <arguments>'.");
        self.run_plugin_action(plugin_name, action, args, PluginOutputFormat::Human)
    }

    pub fn run_plugin_action(
        &mut self,
        plugin_name: &str,
        action: &str,
        args: &[String],
        output_format: PluginOutputFormat,
    ) -> Result<()> {
        if !self.enabled_plugins.contains(plugin_name) {
            // Check if the plugin exists
            if !self.plugins.contains_key(plugin_name) {
                // List available plugins to help the user
                let available: Vec<String> = self.plugins.keys().cloned().collect();
                let suggestion = if available.is_empty() {
                    "No plugins are currently installed. Run 'lla install' to install plugins."
                        .to_string()
                } else {
                    format!("Available plugins: {}", available.join(", "))
                };
                return Err(LlaError::Plugin(format!(
                    "Plugin '{}' not found.\n\n{}",
                    plugin_name, suggestion
                )));
            }

            // Running an action should never change future listings.
            self.enabled_plugins.insert(plugin_name.to_string());
        }

        let manifest = self.manifests.get(plugin_name).ok_or_else(|| {
            LlaError::Plugin(format!("Plugin '{plugin_name}' has no API v3 manifest"))
        })?;
        let action_schema = manifest
            .actions
            .iter()
            .find(|candidate| candidate.id == action)
            .cloned()
            .ok_or_else(|| LlaError::Plugin(format!("Unknown action '{action}'")))?;
        if action_schema.interactive
            && (output_format != PluginOutputFormat::Human
                || !std::io::stdin().is_terminal()
                || !std::io::stdout().is_terminal())
        {
            return Err(LlaError::Plugin(format!(
                "Action '{}:{}' is interactive and requires a TTY with --output human",
                plugin_name, action
            )));
        }
        let arguments = parse_action_arguments(&action_schema, args)?;

        let request = PluginMessage {
            message: Some(Message::Action(proto::ActionRequest {
                action: action.to_string(),
                arguments,
            })),
        };

        match self.send_request(plugin_name, request)?.message {
            Some(Message::ActionResponse(response)) => {
                if response.success {
                    self.render_action_output(
                        plugin_name,
                        &action_schema,
                        response.output,
                        output_format,
                    )
                } else {
                    let error_msg = response.structured_error.map_or_else(
                        || {
                            response
                                .error
                                .unwrap_or_else(|| "Unknown error".to_string())
                        },
                        |error| format!("{} [{}]", error.message, error.code),
                    );

                    // If it's an unknown action error, try to list available actions
                    if error_msg.to_lowercase().contains("unknown action") {
                        if let Ok(actions) = self.get_plugin_actions(plugin_name) {
                            let action_list: Vec<String> = actions
                                .iter()
                                .map(|a| format!("  • {} - {}", a.name, a.description))
                                .collect();

                            if !action_list.is_empty() {
                                return Err(LlaError::Plugin(format!(
                                    "{}\n\nAvailable actions for '{}':\n{}",
                                    error_msg,
                                    plugin_name,
                                    action_list.join("\n")
                                )));
                            }
                        }
                    }

                    Err(LlaError::Plugin(error_msg))
                }
            }
            _ => Err(LlaError::Plugin("Invalid response type".to_string())),
        }
    }

    fn render_action_output(
        &self,
        plugin_name: &str,
        action: &ActionDescriptor,
        output: Option<proto::ActionOutput>,
        format: PluginOutputFormat,
    ) -> Result<()> {
        use proto::action_output::Output;
        let output = output.and_then(|output| output.output);
        let contract_matches = matches!(
            (&action.output, &output),
            (ActionOutputSchema::None, None | Some(Output::None(_)))
                | (ActionOutputSchema::Text, Some(Output::Text(_)))
                | (ActionOutputSchema::Value { .. }, Some(Output::Value(_)))
                | (ActionOutputSchema::Table { .. }, Some(Output::Table(_)))
        );
        if !contract_matches {
            return Err(LlaError::Plugin(format!(
                "action '{}' returned output that does not match plugin.toml",
                action.id
            )));
        }
        if let (ActionOutputSchema::Table { columns }, Some(Output::Table(table))) =
            (&action.output, &output)
        {
            let declared = columns
                .iter()
                .map(|column| column.name.as_str())
                .collect::<Vec<_>>();
            let returned = table.columns.iter().map(String::as_str).collect::<Vec<_>>();
            if declared != returned
                || table.rows.iter().any(|row| {
                    row.cells.len() != columns.len()
                        || row.cells.iter().zip(columns).any(|(value, column)| {
                            !typed_value_matches_field(value, column.field_type)
                        })
                })
            {
                return Err(LlaError::Plugin(format!(
                    "action '{}' returned a table that violates its column schema",
                    action.id
                )));
            }
        }

        let json = || match &output {
            None | Some(Output::None(_)) => serde_json::Value::Null,
            Some(Output::Text(text)) => serde_json::Value::String(text.clone()),
            Some(Output::Value(value)) => typed_value_json(value),
            Some(Output::Table(table)) => {
                let rows = table
                    .rows
                    .iter()
                    .map(|row| {
                        serde_json::Value::Object(
                            table
                                .columns
                                .iter()
                                .zip(&row.cells)
                                .map(|(column, value)| (column.clone(), typed_value_json(value)))
                                .collect(),
                        )
                    })
                    .collect();
                serde_json::Value::Array(rows)
            }
        };

        match format {
            PluginOutputFormat::Json => println!(
                "{}",
                serde_json::to_string_pretty(&json())
                    .map_err(|error| LlaError::Plugin(error.to_string()))?
            ),
            PluginOutputFormat::Ndjson => match json() {
                serde_json::Value::Array(values) => {
                    for value in values {
                        println!("{}", serde_json::to_string(&value).unwrap());
                    }
                }
                value => println!("{}", serde_json::to_string(&value).unwrap()),
            },
            PluginOutputFormat::Csv => {
                let Some(Output::Table(table)) = output else {
                    return Err(LlaError::Plugin(
                        "CSV output requires a table action result".to_string(),
                    ));
                };
                let mut writer = csv::Writer::from_writer(std::io::stdout());
                writer.write_record(&table.columns).map_err(|error| {
                    LlaError::Plugin(format!("failed to write CSV header: {error}"))
                })?;
                for row in table.rows {
                    writer
                        .write_record(row.cells.iter().map(typed_value_plain))
                        .map_err(|error| {
                            LlaError::Plugin(format!("failed to write CSV row: {error}"))
                        })?;
                }
                writer.flush().map_err(LlaError::Io)?;
            }
            PluginOutputFormat::Human => {
                let rendered = match output {
                    None | Some(Output::None(_)) => return Ok(()),
                    Some(Output::Text(text)) => {
                        println!("{}", human::plugin_text(text, report::enabled()));
                        return Ok(());
                    }
                    Some(Output::Value(value)) => human::value(&value),
                    Some(Output::Table(table)) => human::table(&table, report::width()),
                };
                let title = report::plain(&format!("{plugin_name} · {}", action.id));
                println!("{}\n{rendered}", report::heading(title));
            }
        }
        Ok(())
    }

    pub fn list_plugins(&mut self) -> Vec<(String, String, String)> {
        self.plugins
            .keys()
            .filter_map(|plugin_name| self.manifests.get(plugin_name))
            .map(|manifest| {
                (
                    manifest.plugin.name.clone(),
                    manifest.plugin.version.clone(),
                    manifest.plugin.description.clone(),
                )
            })
            .collect()
    }

    pub fn get_plugin_actions(&mut self, plugin_name: &str) -> Result<Vec<ActionInfo>> {
        let manifest = self.manifests.get(plugin_name).ok_or_else(|| {
            LlaError::Plugin(format!("Plugin '{}' has no API v3 manifest", plugin_name))
        })?;
        Ok(manifest
            .actions
            .iter()
            .map(|action| ActionInfo {
                name: action.id.clone(),
                usage: action
                    .arguments
                    .iter()
                    .map(|argument| {
                        if let Some(option) = &argument.option {
                            option.clone()
                        } else {
                            format!("<{}>", argument.name)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
                description: action.description.clone(),
                examples: action.examples.clone(),
            })
            .collect())
    }

    fn get_registered_actions(&mut self, plugin_name: &str) -> Result<Vec<ActionInfo>> {
        if !self.plugins.contains_key(plugin_name) {
            return Err(LlaError::Plugin(format!(
                "Plugin '{}' not found",
                plugin_name
            )));
        }

        let request = PluginMessage {
            message: Some(Message::ListActions(true)),
        };

        match self.send_request(plugin_name, request)?.message {
            Some(Message::ListActionsResponse(response)) => {
                let actions = response
                    .actions
                    .into_iter()
                    .map(|action| ActionInfo {
                        name: action.name,
                        usage: action.usage,
                        description: action.description,
                        examples: action.examples,
                    })
                    .collect();
                Ok(actions)
            }
            _ => Err(LlaError::Plugin(
                "Invalid response type for list actions".to_string(),
            )),
        }
    }

    pub fn load_plugin<P: AsRef<Path>>(&mut self, path: P) -> Result<()> {
        let path = path.as_ref().canonicalize()?;
        if self.loaded_paths.contains(&path) {
            return Ok(());
        }
        if let Some(version) = detect_legacy_plugin_api(&path) {
            return Err(LlaError::Plugin(format!(
                "Plugin {} uses API v{} and is disabled; migrate it to API v3",
                path.display(),
                version
            )));
        }
        self.load_native_v3(path)
    }

    /// Loads a library already known to be an API v3 package (its manifest
    /// declares a v3 range), skipping the legacy symbol scan of the binary.
    fn load_native_v3(&mut self, path: PathBuf) -> Result<()> {
        catalog::ensure_native_runtime()?;
        if self.loaded_paths.contains(&path) {
            return Ok(());
        }

        unsafe {
            let library = Library::new(&path).map_err(|error| {
                LlaError::Plugin(format!(
                    "Failed to load plugin library {}: {error}",
                    path.display()
                ))
            })?;

            let create = match library
                .get::<unsafe extern "C" fn() -> *mut PluginApiV3>(PLUGIN_CREATE_SYMBOL_V3)
            {
                Ok(create) => create,
                Err(_) => {
                    return Err(LlaError::Plugin(format!(
                        "Plugin {} does not export _plugin_create_v3",
                        path.display()
                    )))
                }
            };
            let raw_api = create();
            if raw_api.is_null() {
                return Err(LlaError::Plugin(format!(
                    "Plugin {} returned a null v3 API",
                    path.display()
                )));
            }
            let api = PluginHandle::Native(raw_api);
            if (*raw_api).abi_version != PLUGIN_API_VERSION
                || (*raw_api).min_host_api > PLUGIN_API_VERSION
                || (*raw_api).max_host_api < PLUGIN_API_VERSION
            {
                return Err(LlaError::Plugin(format!(
                    "Plugin {} has an incompatible v3 API range",
                    path.display()
                )));
            }
            if (*raw_api).manifest_ptr.is_null() || (*raw_api).manifest_len == 0 {
                return Err(LlaError::Plugin(format!(
                    "Plugin {} does not embed plugin.toml",
                    path.display()
                )));
            }
            let manifest_bytes =
                std::slice::from_raw_parts((*raw_api).manifest_ptr, (*raw_api).manifest_len);
            let manifest_source = std::str::from_utf8(manifest_bytes).map_err(|error| {
                LlaError::Plugin(format!(
                    "Plugin {} embeds invalid UTF-8: {error}",
                    path.display()
                ))
            })?;
            let embedded_manifest: PluginManifest =
                toml::from_str(manifest_source).map_err(|error| {
                    LlaError::Plugin(format!(
                        "Plugin {} embeds an invalid manifest: {error}",
                        path.display()
                    ))
                })?;
            embedded_manifest.validate().map_err(LlaError::Plugin)?;
            let name = embedded_manifest.plugin.name.clone();

            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.plugins.entry(name.clone())
            {
                self.manifests.insert(name, embedded_manifest.clone());
                entry.insert(LoadedPlugin {
                    api,
                    _library: Some(library),
                    path: path.clone(),
                    embedded_manifest,
                });
                self.loaded_paths.insert(path);
            }
        }
        Ok(())
    }

    #[cfg(all(
        feature = "wasm-plugins",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    fn load_wasm_plugin(&mut self, path: &Path, manifest: &PluginManifest) -> Result<()> {
        let path = path.canonicalize()?;
        if self.loaded_paths.contains(&path) {
            return Ok(());
        }
        let grants_path = grants::GrantStore::path(&self.config.plugins_dir);
        let grants = grants::GrantStore::load(&grants_path).map_err(LlaError::Plugin)?;
        if !grants.approves(manifest) {
            return Err(LlaError::Plugin(format!(
                "Plugin '{}' is missing approved permissions in {}",
                manifest.plugin.name,
                grants_path.display()
            )));
        }
        let plugin = wasm_runtime::WasmPlugin::load(&path, manifest)?;
        let embedded_manifest = plugin.manifest().clone();
        let name = embedded_manifest.plugin.name.clone();
        if let std::collections::hash_map::Entry::Vacant(entry) = self.plugins.entry(name.clone()) {
            self.manifests.insert(name, embedded_manifest.clone());
            entry.insert(LoadedPlugin {
                api: PluginHandle::Wasm(Box::new(std::sync::Mutex::new(plugin))),
                _library: None,
                path: path.clone(),
                embedded_manifest,
            });
            self.loaded_paths.insert(path);
        }
        Ok(())
    }

    #[cfg(not(all(
        feature = "wasm-plugins",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )))]
    fn load_wasm_plugin(&mut self, _path: &Path, manifest: &PluginManifest) -> Result<()> {
        ensure_wasm_runtime_available(&manifest.plugin.name)
    }

    fn load_manifest_plugin(&mut self, path: &Path, manifest: &PluginManifest) -> Result<()> {
        match manifest.plugin.runtime {
            PluginRuntime::Native => self.load_native_v3(path.canonicalize()?),
            PluginRuntime::WasmComponent => self.load_wasm_plugin(path, manifest),
        }
    }

    pub fn discover_plugin_paths(&mut self, plugin_dirs: &[PathBuf]) -> Result<()> {
        for plugin_dir in plugin_dirs {
            self.discover_plugins_impl(plugin_dir, None)?;
        }
        Ok(())
    }

    pub fn discover_plugin_paths_named(
        &mut self,
        plugin_dirs: &[PathBuf],
        names: &HashSet<String>,
    ) -> Result<()> {
        if names.is_empty() {
            return Ok(());
        }
        for plugin_dir in plugin_dirs {
            if plugin_dir.is_dir() {
                self.discover_plugins_impl(plugin_dir, Some(names))?;
            }
        }

        // Enabled plugins that no longer resolve (e.g. uninstalled but still in
        // config) are reported once instead of loading every other library.
        let mut missing: Vec<_> = names
            .iter()
            .filter(|name| self.config.enabled_plugins.contains(name))
            .filter(|name| !self.has_plugin_named(name))
            .collect();
        missing.sort();
        for name in missing {
            human::warn(format!(
                "Enabled plugin not found: {name} (run `lla use` to update the enabled plugins)"
            ));
        }
        Ok(())
    }

    fn has_plugin_named(&self, requested: &str) -> bool {
        self.plugins.contains_key(requested)
            || self
                .manifests
                .values()
                .any(|manifest| manifest.plugin.id == requested)
    }

    fn discover_plugins_impl(
        &mut self,
        plugin_dir: &Path,
        names: Option<&HashSet<String>>,
    ) -> Result<()> {
        // Discovery is read-only: a missing directory simply has no plugins.
        // Installation creates the directory when it needs it.
        if !plugin_dir.is_dir() {
            return Ok(());
        }
        if plugin_dir == self.config.plugins_dir {
            install::recover(plugin_dir)?;
        }

        let mut paths = fs::read_dir(plugin_dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        paths.sort();

        let mut package_candidates = Vec::new();
        let mut legacy_candidates = Vec::new();
        for path in paths {
            if is_regular_directory(&path) {
                let manifest_path = path.join(MANIFEST_FILE_NAME);
                if is_regular_file(&manifest_path) {
                    match PluginManifest::from_path(&manifest_path) {
                        Ok(manifest) => {
                            if !manifest.supports_host_api(PLUGIN_API_VERSION) {
                                human::warn(format!(
                                    "Plugin '{}' does not support host API v{}",
                                    manifest.plugin.name, PLUGIN_API_VERSION
                                ));
                                continue;
                            }
                            if names.is_some_and(|requested| {
                                !requested.contains(&manifest.plugin.name)
                                    && !requested.contains(&manifest.plugin.id)
                            }) {
                                continue;
                            }
                            match resolve_manifest_entrypoint(&path, &manifest.plugin.entrypoint) {
                                Some(entrypoint) => {
                                    match package::verify_package_checksums(&entrypoint) {
                                        Ok(true) => package_candidates.push((
                                            entrypoint,
                                            manifest,
                                            manifest_path,
                                        )),
                                        Ok(false) => human::warn(format!(
                                            "Plugin package '{}' is missing checksums.toml",
                                            manifest.plugin.name
                                        )),
                                        Err(error) => human::warn(format!(
                                            "Plugin package '{}' failed checksum verification: {}",
                                            manifest.plugin.name, error
                                        )),
                                    }
                                }
                                None => human::warn(format!(
                                    "Plugin '{}' entrypoint '{}' was not found in {}",
                                    manifest.plugin.name,
                                    manifest.plugin.entrypoint,
                                    path.display()
                                )),
                            }
                        }
                        Err(error) => human::warn(error),
                    }
                }
                continue;
            }
            if let Some(extension) = path.extension() {
                if extension == "so" || extension == "dll" || extension == "dylib" {
                    legacy_candidates.push(path);
                }
            }
        }

        for (entrypoint, manifest, manifest_path) in package_candidates {
            let name = manifest.plugin.name.clone();
            if self.plugins.contains_key(&name) {
                self.shadowed_plugins.push((name, manifest_path));
                continue;
            }

            if let Err(error) = self.load_manifest_plugin(&entrypoint, &manifest) {
                human::warn(format!(
                    "Failed to load plugin package '{}': {}",
                    manifest.plugin.name, error
                ));
                continue;
            }
            if self.loaded_plugin_matches_manifest(&manifest, &entrypoint) {
                self.manifests.insert(name, manifest);
            } else {
                self.unload_plugin_path(&entrypoint);
                human::warn(format!(
                    "Plugin package '{}' does not match its v3 manifest",
                    manifest.plugin.name
                ));
            }
        }

        if let Some(names) = names {
            // Installed libraries conventionally use lib<plugin-name>.<ext>. Load
            // only the requested libraries, never unrelated ones because a
            // requested name did not resolve.
            let matching: Vec<_> = legacy_candidates
                .into_iter()
                .filter(|path| plugin_name_hint(path).is_some_and(|name| names.contains(&name)))
                .collect();
            self.load_plugin_candidates(matching);
        } else {
            self.load_plugin_candidates(legacy_candidates);
        }

        Ok(())
    }

    pub fn doctor(&self, paths: &[PathBuf]) -> Result<bool> {
        let mut healthy = true;
        let mut found = 0usize;
        let mut seen_names = HashMap::<String, PathBuf>::new();
        let mut seen_ids = HashMap::<String, PathBuf>::new();
        let verification_data = tempfile::tempdir().map_err(|error| {
            LlaError::Plugin(format!(
                "Failed to isolate plugin verification data: {error}"
            ))
        })?;
        let _data_guard = ScopedEnvVar::set_path("LLA_PLUGIN_DATA_DIR", verification_data.path());
        println!("{}", report::heading("Plugin Platform v3 diagnostics"));

        for plugin_dir in paths {
            if !plugin_dir.is_dir() {
                println!(
                    "  {}",
                    report::muted(format!("· {} (not present)", visible(plugin_dir)))
                );
                continue;
            }
            println!(
                "  {} {}",
                report::success("✓"),
                report::path(visible(plugin_dir))
            );
            let mut package_paths = fs::read_dir(plugin_dir)?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<std::io::Result<Vec<_>>>()?;
            package_paths.sort();
            for path in package_paths {
                if !is_regular_directory(&path) {
                    if let Some(version) = detect_legacy_plugin_api(&path) {
                        found += 1;
                        healthy = false;
                        human::issue(
                            report::danger("✗"),
                            format!(
                                "{}: API v{version} is disabled. Run `lla plugin migrate --prebuilt` for official plugins.",
                                visible(&path)
                            ),
                        );
                    }
                    continue;
                }
                let manifest_path = path.join(MANIFEST_FILE_NAME);
                if !is_regular_file(&manifest_path) {
                    continue;
                }
                found += 1;
                match PluginManifest::from_path(&manifest_path) {
                    Ok(manifest) => {
                        if let Some(selected) = seen_names.get(&manifest.plugin.name) {
                            human::issue(
                                report::warning("!"),
                                format!(
                                    "{} at {} is shadowed by {}",
                                    manifest.plugin.name,
                                    visible(&manifest_path),
                                    visible(selected)
                                ),
                            );
                        } else {
                            seen_names.insert(manifest.plugin.name.clone(), manifest_path.clone());
                        }
                        if let Some(selected) = seen_ids.get(&manifest.plugin.id) {
                            human::issue(
                                report::warning("!"),
                                format!(
                                    "ID {} at {} is already provided by {}",
                                    manifest.plugin.id,
                                    visible(&manifest_path),
                                    visible(selected)
                                ),
                            );
                        } else {
                            seen_ids.insert(manifest.plugin.id.clone(), manifest_path.clone());
                        }
                        let compatible = manifest.supports_host_api(PLUGIN_API_VERSION);
                        let entrypoint =
                            resolve_manifest_entrypoint(&path, &manifest.plugin.entrypoint);
                        let checksum_result = entrypoint.as_ref().map_or(Ok(false), |entrypoint| {
                            package::verify_package_checksums(entrypoint)
                        });
                        let checksums_verified = matches!(&checksum_result, Ok(true));
                        let runtime_matches = checksums_verified
                            && entrypoint.as_ref().is_some_and(|entrypoint| {
                                self.manifest_matches_runtime(&manifest, entrypoint)
                            });
                        if compatible && runtime_matches && checksums_verified {
                            println!(
                                "{}",
                                report::row(
                                    4,
                                    &[
                                        report::success("✓"),
                                        report::highlight(report::plain(&format!(
                                            "{} v{}",
                                            manifest.plugin.name, manifest.plugin.version
                                        ))),
                                        report::muted(format!(
                                            "API {}  ·  checksums + contract verified",
                                            catalog::api(&manifest)
                                        )),
                                    ]
                                )
                            );
                        } else {
                            healthy = false;
                            let checksum_error = checksum_result.err();
                            human::issue(
                                report::danger("✗"),
                                format!(
                                    "{}: {}",
                                    manifest.plugin.name,
                                    if !compatible {
                                        "incompatible API"
                                    } else if entrypoint.is_none() {
                                        "missing entrypoint"
                                    } else if let Some(error) = checksum_error.as_deref() {
                                        error
                                    } else if !checksums_verified {
                                        "missing checksums.toml"
                                    } else if catalog::STATIC_MUSL
                                        && manifest.plugin.runtime == PluginRuntime::Native
                                    {
                                        catalog::NATIVE_UNAVAILABLE
                                    } else if !runtime_matches {
                                        "manifest/runtime metadata mismatch"
                                    } else {
                                        ""
                                    }
                                ),
                            );
                        }
                    }
                    Err(error) => {
                        healthy = false;
                        human::issue(report::danger("✗"), error);
                    }
                }
            }
        }
        let total = format!("{found} plugin artifact(s) checked");
        println!(
            "  {}",
            if healthy {
                report::success(total)
            } else {
                report::danger(total)
            }
        );
        if !self.shadowed_plugins.is_empty() {
            for (name, path) in &self.shadowed_plugins {
                human::issue(
                    report::warning("!"),
                    format!("{name} is shadowed at {}", visible(path)),
                );
            }
        }
        Ok(healthy)
    }

    fn manifest_matches_runtime(&self, manifest: &PluginManifest, entrypoint: &Path) -> bool {
        let mut probe = PluginManager::new(self.config.clone());
        let matches = match probe.load_manifest_plugin(entrypoint, manifest) {
            Err(error) => {
                human::warn(format!(
                    "Plugin '{}' could not be loaded for verification: {}",
                    manifest.plugin.name, error
                ));
                false
            }
            Ok(()) if !probe.loaded_plugin_matches_manifest(manifest, entrypoint) => false,
            Ok(()) => match probe.verify_functional_contract(manifest) {
                Ok(()) => true,
                Err(error) => {
                    human::warn(format!(
                        "Plugin '{}' failed v3 functional verification: {}",
                        manifest.plugin.name, error
                    ));
                    false
                }
            },
        };

        // Unloading arbitrary DLLs after exercising them can crash on Windows when
        // a dependency retains process-global or thread-local state. Verification
        // commands are short-lived, so keep successful probes mapped and let the OS
        // reclaim them at process exit. Native Unix plugins retain normal teardown.
        #[cfg(windows)]
        std::mem::forget(probe);

        matches
    }

    fn loaded_plugin_matches_manifest(
        &mut self,
        manifest: &PluginManifest,
        entrypoint: &Path,
    ) -> bool {
        let Ok(entrypoint) = entrypoint.canonicalize() else {
            return false;
        };
        let Some(plugin) = self.plugins.get(&manifest.plugin.name) else {
            return false;
        };
        if plugin.path != entrypoint || plugin.embedded_manifest != *manifest {
            return false;
        }

        let Ok(runtime_actions) = self.get_registered_actions(&manifest.plugin.name) else {
            return false;
        };
        if runtime_actions.iter().any(|action| {
            action.name.trim().is_empty()
                || action.usage.trim().is_empty()
                || action.description.trim().is_empty()
        }) {
            return false;
        }
        let runtime_action_set = runtime_actions
            .iter()
            .map(|action| action.name.clone())
            .collect::<HashSet<_>>();
        if runtime_action_set.len() != runtime_actions.len() {
            return false;
        }
        let declared_actions = manifest
            .actions
            .iter()
            .map(|action| action.id.clone())
            .collect::<HashSet<_>>();
        runtime_action_set == declared_actions
    }

    fn verify_functional_contract(&mut self, manifest: &PluginManifest) -> Result<()> {
        let fixture = tempfile::tempdir().map_err(|error| {
            LlaError::Plugin(format!(
                "Failed to create plugin verification fixture: {error}"
            ))
        })?;
        let fixture_path = fixture.path().join("lla-v3-fixture.txt");
        fs::write(&fixture_path, b"lla plugin platform v3\n")?;
        let mut entries = Vec::new();
        for path in [&fixture_path, fixture.path()] {
            let metadata = fs::metadata(path)?;
            entries.push(proto::DecoratedEntry {
                path: path.to_string_lossy().to_string(),
                metadata: Some(Self::convert_metadata(&metadata)),
                custom_fields: HashMap::new(),
                typed_fields: HashMap::new(),
            });
        }

        let mut singles = Vec::with_capacity(entries.len());
        for entry in &entries {
            let decorated = self
                .send_request(
                    &manifest.plugin.name,
                    PluginMessage {
                        message: Some(Message::Decorate(entry.clone())),
                    },
                )?
                .message
                .and_then(|message| match message {
                    Message::DecoratedResponse(entry) => Some(entry),
                    _ => None,
                })
                .ok_or_else(|| {
                    LlaError::Plugin(
                        "single-entry decoration returned the wrong response".to_string(),
                    )
                })?;
            singles.push(decorated);
        }

        let format = manifest
            .capabilities
            .formats
            .first()
            .map(String::as_str)
            .unwrap_or("default");
        let batch = self
            .send_request(
                &manifest.plugin.name,
                PluginMessage {
                    message: Some(Message::DecorateBatch(proto::BatchDecorateRequest {
                        entries,
                        format: format.to_string(),
                    })),
                },
            )?
            .message
            .and_then(|message| match message {
                Message::DecorateBatchResponse(response)
                    if response.entries.len() == singles.len() =>
                {
                    Some(response.entries)
                }
                _ => None,
            })
            .ok_or_else(|| {
                LlaError::Plugin("batch decoration returned the wrong response shape".to_string())
            })?;
        if batch != singles {
            return Err(LlaError::Plugin(
                "batch decoration does not preserve single-entry behavior".to_string(),
            ));
        }

        self.manifests
            .insert(manifest.plugin.name.clone(), manifest.clone());
        for entry in &mut singles {
            self.apply_typed_fields(entry);
            for field in &manifest.fields {
                if entry.custom_fields.contains_key(&field.name)
                    && !entry.typed_fields.contains_key(&field.name)
                {
                    return Err(LlaError::Plugin(format!(
                        "field '{}' cannot be converted to its declared {:?} type",
                        field.name, field.field_type
                    )));
                }
            }
        }

        for format in &manifest.capabilities.formats {
            for entry in &singles {
                let has_declared_fields = manifest
                    .fields
                    .iter()
                    .any(|field| entry.custom_fields.contains_key(&field.name));
                let response = self.send_request(
                    &manifest.plugin.name,
                    PluginMessage {
                        message: Some(Message::FormatField(proto::FormatFieldRequest {
                            entry: Some(entry.clone()),
                            format: format.clone(),
                        })),
                    },
                )?;
                match response.message {
                    Some(Message::FieldResponse(response))
                        if !has_declared_fields || response.field.is_some() => {}
                    Some(Message::FieldResponse(_)) => {
                        return Err(LlaError::Plugin(format!(
                            "format '{}' omitted present declared fields",
                            format
                        )));
                    }
                    _ => {
                        return Err(LlaError::Plugin(format!(
                            "format '{}' returned the wrong response",
                            format
                        )));
                    }
                }
            }
        }

        let unknown_action = "__lla_v3_contract_probe__";
        let response = self.send_request(
            &manifest.plugin.name,
            PluginMessage {
                message: Some(Message::Action(proto::ActionRequest {
                    action: unknown_action.to_string(),
                    arguments: HashMap::new(),
                })),
            },
        )?;
        if !matches!(
            response.message,
            Some(Message::ActionResponse(proto::ActionResponse {
                success: false,
                ..
            }))
        ) {
            return Err(LlaError::Plugin(
                "action dispatch did not reject an unknown action safely".to_string(),
            ));
        }

        Ok(())
    }

    fn unload_plugin_path(&mut self, path: &Path) {
        let Ok(path) = path.canonicalize() else {
            return;
        };
        self.plugins.retain(|_, plugin| plugin.path != path);
        self.loaded_paths.remove(&path);
    }

    pub fn print_manifest(&self, plugin_name: &str, permissions_only: bool) -> Result<()> {
        let manifest = catalog::inspect(&self.config.plugin_search_paths(None), plugin_name)?;

        let plugin = &manifest.plugin;
        if !permissions_only {
            println!(
                "{}",
                report::heading(report::plain(&format!(
                    "{} v{}",
                    plugin.name, plugin.version
                )))
            );
            if !plugin.description.is_empty() {
                catalog::description(&plugin.description);
            }
            catalog::attribute("ID", &plugin.id);
            catalog::attribute(
                "Runtime",
                match plugin.runtime {
                    PluginRuntime::Native => "Native",
                    PluginRuntime::WasmComponent => "WASM component",
                },
            );
            if catalog::STATIC_MUSL && plugin.runtime == PluginRuntime::Native {
                println!("  {}", report::warning(catalog::NATIVE_UNAVAILABLE));
            }
            catalog::attribute("API", catalog::api(&manifest));
            if !manifest.capabilities.formats.is_empty() {
                catalog::attribute("Formats", manifest.capabilities.formats.join(", "));
            }
            if !manifest.fields.is_empty() {
                catalog::attribute(
                    "Fields",
                    manifest
                        .fields
                        .iter()
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                );
            }
            if !manifest.actions.is_empty() {
                println!("\n{}", report::heading("Actions"));
                for action in &manifest.actions {
                    catalog::attribute(&report::plain(&action.id), &action.description);
                    for example in &action.examples {
                        println!("    {}", report::highlight(report::plain(example)));
                    }
                }
            }
            println!();
        }
        println!(
            "{}",
            report::heading(format!("Permissions for {}", report::plain(&plugin.name)))
        );
        let permissions = &manifest.permissions;
        for (key, scopes) in [
            ("Filesystem", &permissions.filesystem),
            ("Network", &permissions.network),
        ] {
            catalog::attribute(
                key,
                if scopes.is_empty() {
                    "none".to_string()
                } else {
                    scopes.join(", ")
                },
            );
        }
        catalog::attribute("Process execution", permissions.process);
        catalog::attribute("Clipboard", permissions.clipboard);
        catalog::attribute("Open URL", permissions.open_url);
        let native = plugin.runtime == PluginRuntime::Native;
        let note = if native {
            "Native code is fully trusted. Permissions are declarations only."
        } else {
            "WASM capabilities require explicit grants."
        };
        for line in report::wrap(note, report::width().saturating_sub(2)) {
            println!(
                "  {}",
                if native {
                    report::warning(line)
                } else {
                    report::muted(line)
                }
            );
        }
        Ok(())
    }

    fn load_plugin_candidates(&mut self, candidates: Vec<PathBuf>) {
        for path in candidates {
            if let Err(e) = self.load_plugin(&path) {
                human::warn(format!("Failed to load plugin {}: {e}", visible(&path)));
            }
        }
    }

    fn supports_format(&mut self, plugin_name: &str, format: &str) -> bool {
        self.manifests.get(plugin_name).is_some_and(|manifest| {
            manifest
                .capabilities
                .formats
                .iter()
                .any(|supported| supported == format)
        })
    }

    pub fn apply_overrides(&mut self, enable: &[String], disable: &[String]) -> Result<()> {
        let disabled: HashSet<_> = disable
            .iter()
            .map(|n| self.config.resolve_plugin_alias(n))
            .collect();
        for requested in enable {
            let name = self.config.resolve_plugin_alias(requested);
            if disabled.contains(&name) {
                continue;
            }
            let manifest = self.manifests.values().find(|m| {
                m.plugin.name == name || m.plugin.id == name
            }).ok_or_else(|| LlaError::Plugin(format!(
                "Plugin '{name}' was not loaded. Check 'lla plugin info {name}' or 'lla plugin search {name}'."
            )))?;
            self.enabled_plugins.insert(manifest.plugin.name.clone());
        }
        for name in disabled {
            self.enabled_plugins.remove(&name);
            if let Some(m) = self.manifests.values().find(|m| m.plugin.id == name) {
                self.enabled_plugins.remove(&m.plugin.name);
            }
        }
        Ok(())
    }

    pub fn reset_listing_cache(&mut self) {
        self.formatted_fields.clear();
        DECORATION_CACHE.clear();
    }

    pub fn enable_plugin(&mut self, name: &str) -> Result<()> {
        if self.plugins.contains_key(name) {
            self.enabled_plugins.insert(name.to_string());
            Config::load(&Config::get_config_path())?.enable_plugin(name)?;
            Ok(())
        } else {
            Err(LlaError::Plugin(format!("Plugin '{}' not found", name)))
        }
    }

    pub fn disable_plugin(&mut self, name: &str) -> Result<()> {
        if self.plugins.contains_key(name) {
            self.enabled_plugins.remove(name);
            Config::load(&Config::get_config_path())?.disable_plugin(name)?;
            Ok(())
        } else {
            Err(LlaError::Plugin(format!("Plugin '{}' not found", name)))
        }
    }

    pub fn decorate_entry(&mut self, entry: &mut proto::DecoratedEntry, format: &str) {
        let Some(plugin_format) = normalize_plugin_format(format) else {
            return;
        };
        if self.enabled_plugins.is_empty() {
            return;
        }

        let path_str = entry.path.clone();
        let cache_key = (
            path_str.clone(),
            format.to_string(),
            self.decoration_cache_scope(),
        );
        if let Some(fields) = DECORATION_CACHE.get(&cache_key) {
            entry.custom_fields.extend(
                fields
                    .custom_fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
            entry.typed_fields.extend(
                fields
                    .typed_fields
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
            self.apply_typed_fields(entry);
            return;
        }

        let enabled_names: Vec<_> = self.enabled_plugins.iter().cloned().collect();
        let supported_names: Vec<_> = enabled_names
            .into_iter()
            .filter(|name| self.supports_format(name, plugin_format))
            .collect();

        if supported_names.is_empty() {
            return;
        }

        let mut new_decorations = HashMap::with_capacity(supported_names.len() * 2);
        let mut new_typed_decorations = HashMap::with_capacity(supported_names.len() * 2);
        for name in supported_names {
            let request = PluginMessage {
                message: Some(Message::Decorate(entry.clone())),
            };

            if let Ok(response) = self.send_request(&name, request) {
                if let Some(Message::DecoratedResponse(decorated)) = response.message {
                    new_decorations.extend(decorated.custom_fields);
                    new_typed_decorations.extend(decorated.typed_fields);
                }
            }
        }

        if !new_decorations.is_empty() || !new_typed_decorations.is_empty() {
            entry
                .custom_fields
                .extend(new_decorations.iter().map(|(k, v)| (k.clone(), v.clone())));
            entry.typed_fields.extend(
                new_typed_decorations
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone())),
            );
            DECORATION_CACHE.insert(
                cache_key,
                CachedDecoration {
                    custom_fields: new_decorations,
                    typed_fields: new_typed_decorations,
                },
            );
        }
        self.apply_typed_fields(entry);
    }

    pub fn decorate_entries(&mut self, entries: &mut [proto::DecoratedEntry], format: &str) {
        let Some(plugin_format) = normalize_plugin_format(format) else {
            return;
        };
        if entries.is_empty() || self.enabled_plugins.is_empty() {
            return;
        }

        let cache_scope = self.decoration_cache_scope();
        let enabled_names: Vec<_> = self.enabled_plugins.iter().cloned().collect();
        let supported_names: Vec<_> = enabled_names
            .into_iter()
            .filter(|name| self.supports_format(name, plugin_format))
            .collect();

        for name in supported_names {
            for chunk in entries.chunks_mut(MAX_BATCH_ENTRIES) {
                let request = PluginMessage {
                    message: Some(Message::DecorateBatch(proto::BatchDecorateRequest {
                        entries: chunk.to_vec(),
                        format: plugin_format.to_string(),
                    })),
                };
                let batch_entries = self.send_request(&name, request).ok().and_then(|response| {
                    match response.message {
                        Some(Message::DecorateBatchResponse(batch))
                            if batch.entries.len() == chunk.len()
                                && chunk
                                    .iter()
                                    .zip(&batch.entries)
                                    .all(|(entry, decorated)| entry.path == decorated.path) =>
                        {
                            Some(batch.entries)
                        }
                        _ => None,
                    }
                });
                if let Some(batch_entries) = batch_entries {
                    for (entry, decorated) in chunk.iter_mut().zip(batch_entries) {
                        entry.custom_fields.extend(decorated.custom_fields);
                        entry.typed_fields.extend(decorated.typed_fields);
                    }
                } else {
                    self.decorate_entries_individually(&name, chunk);
                }
            }
        }

        for entry in entries {
            self.apply_typed_fields(entry);
            if !entry.custom_fields.is_empty() || !entry.typed_fields.is_empty() {
                DECORATION_CACHE.insert(
                    (entry.path.clone(), format.to_string(), cache_scope.clone()),
                    CachedDecoration {
                        custom_fields: entry.custom_fields.clone(),
                        typed_fields: entry.typed_fields.clone(),
                    },
                );
            }
        }
    }

    fn decorate_entries_individually(
        &self,
        plugin_name: &str,
        entries: &mut [proto::DecoratedEntry],
    ) {
        for entry in entries {
            let request = PluginMessage {
                message: Some(Message::Decorate(entry.clone())),
            };
            if let Ok(response) = self.send_request(plugin_name, request) {
                if let Some(Message::DecoratedResponse(decorated)) = response.message {
                    entry.custom_fields.extend(decorated.custom_fields);
                    entry.typed_fields.extend(decorated.typed_fields);
                }
            }
        }
    }

    fn decoration_cache_scope(&self) -> String {
        let mut plugins = self.enabled_plugins.iter().cloned().collect::<Vec<_>>();
        plugins.sort();
        plugins.join("\0")
    }

    fn apply_typed_fields(&self, entry: &mut proto::DecoratedEntry) {
        for manifest in self.manifests.values() {
            for field in &manifest.fields {
                let Some(value) = entry.custom_fields.get(&field.name) else {
                    continue;
                };
                let typed = match field.field_type {
                    FieldType::String => {
                        Some(proto::typed_value::Value::StringValue(value.clone()))
                    }
                    FieldType::Integer => value
                        .parse::<i64>()
                        .ok()
                        .map(proto::typed_value::Value::IntegerValue),
                    FieldType::Float => value
                        .parse::<f64>()
                        .ok()
                        .map(proto::typed_value::Value::FloatValue),
                    FieldType::Boolean => value
                        .parse::<bool>()
                        .ok()
                        .map(proto::typed_value::Value::BooleanValue),
                    FieldType::Bytes => value
                        .parse::<u64>()
                        .ok()
                        .map(proto::typed_value::Value::BytesValue),
                    FieldType::Timestamp => value
                        .parse::<u64>()
                        .ok()
                        .map(proto::typed_value::Value::TimestampValue),
                    FieldType::Path => Some(proto::typed_value::Value::PathValue(value.clone())),
                };
                if let Some(value) = typed {
                    entry
                        .typed_fields
                        .entry(field.name.clone())
                        .or_insert(proto::TypedValue { value: Some(value) });
                }
            }
        }
    }

    pub fn format_fields(&mut self, entry: &proto::DecoratedEntry, format: &str) -> Vec<String> {
        let Some(plugin_format) = normalize_plugin_format(format) else {
            return Vec::new();
        };
        if self.enabled_plugins.is_empty() {
            return Vec::new();
        }

        let cache_key = (
            entry.path.clone(),
            plugin_format.to_string(),
            self.decoration_cache_scope(),
        );
        if let Some(fields) = self.formatted_fields.get(&cache_key) {
            return fields.clone();
        }

        let mut result = Vec::with_capacity(self.enabled_plugins.len());
        let mut enabled_names: Vec<_> = self.enabled_plugins.iter().cloned().collect();
        enabled_names.sort();
        for name in enabled_names {
            if self.supports_format(&name, plugin_format) {
                if let Some(field) = self.format_field_for_plugin(&name, entry, plugin_format) {
                    result.push(human::plugin_text(field, report::enabled()));
                }
            }
        }
        self.formatted_fields.insert(cache_key, result.clone());
        result
    }

    pub fn prepare_format_fields(&mut self, entries: &[proto::DecoratedEntry], format: &str) {
        let Some(plugin_format) = normalize_plugin_format(format) else {
            return;
        };
        if entries.is_empty() || self.enabled_plugins.is_empty() {
            return;
        }

        let cache_scope = self.decoration_cache_scope();
        for entry in entries {
            self.formatted_fields.insert(
                (
                    entry.path.clone(),
                    plugin_format.to_string(),
                    cache_scope.clone(),
                ),
                Vec::new(),
            );
        }

        let mut enabled_names: Vec<_> = self.enabled_plugins.iter().cloned().collect();
        enabled_names.sort();
        for name in enabled_names {
            if !self.supports_format(&name, plugin_format) {
                continue;
            }
            for chunk in entries.chunks(MAX_BATCH_ENTRIES) {
                let request = PluginMessage {
                    message: Some(Message::FormatBatch(proto::BatchFormatRequest {
                        entries: chunk.to_vec(),
                        format: plugin_format.to_string(),
                    })),
                };
                let fields = self.send_request(&name, request).ok().and_then(|response| {
                    match response.message {
                        Some(Message::FormatBatchResponse(response))
                            if response.fields.len() == chunk.len() =>
                        {
                            Some(response.fields)
                        }
                        _ => None,
                    }
                });

                for (entry, field) in chunk.iter().zip(fields.unwrap_or_else(|| {
                    chunk
                        .iter()
                        .map(|entry| proto::FormattedFieldResponse {
                            field: self.format_field_for_plugin(&name, entry, plugin_format),
                        })
                        .collect()
                })) {
                    if let Some(field) = field.field {
                        self.formatted_fields
                            .entry((
                                entry.path.clone(),
                                plugin_format.to_string(),
                                cache_scope.clone(),
                            ))
                            .or_default()
                            .push(human::plugin_text(field, report::enabled()));
                    }
                }
            }
        }
    }

    fn format_field_for_plugin(
        &self,
        plugin_name: &str,
        entry: &proto::DecoratedEntry,
        format: &str,
    ) -> Option<String> {
        let request = PluginMessage {
            message: Some(Message::FormatField(proto::FormatFieldRequest {
                entry: Some(entry.clone()),
                format: format.to_string(),
            })),
        };
        self.send_request(plugin_name, request)
            .ok()
            .and_then(|response| match response.message {
                Some(Message::FieldResponse(response)) => response.field,
                _ => None,
            })
    }

    pub fn clean_plugins(&mut self, plugins_dir: &Path) -> Result<()> {
        let _guard = install::begin_update(plugins_dir)?;
        println!("{}", report::heading("Plugin cleanup"));

        let mut failed_plugins = Vec::new();

        for entry in fs::read_dir(plugins_dir)? {
            let entry = entry?;
            let path = entry.path();

            if path.is_dir() {
                if matches!(
                    path.file_name().and_then(|name| name.to_str()),
                    Some(".quarantine" | ".legacy" | ".lla-transaction")
                ) {
                    continue;
                }
                let manifest_path = path.join(MANIFEST_FILE_NAME);
                // Removed packages may still have a settings or data directory.
                if !manifest_path.try_exists()? && !path.join("checksums.toml").try_exists()? {
                    continue;
                }
                let manifest = if is_regular_directory(&path) && is_regular_file(&manifest_path) {
                    PluginManifest::from_path(&manifest_path).ok()
                } else {
                    None
                };
                if catalog::STATIC_MUSL
                    && manifest.as_ref().is_some_and(|m| {
                        m.plugin.runtime == PluginRuntime::Native
                            || ensure_wasm_runtime_available(&m.plugin.name).is_err()
                    })
                {
                    human::issue(
                        report::warning("Skipped"),
                        format!("{} · This build cannot verify its runtime.", visible(&path)),
                    );
                    continue;
                }
                let valid = manifest
                    .filter(|manifest| manifest.supports_host_api(PLUGIN_API_VERSION))
                    .and_then(|manifest| {
                        resolve_manifest_entrypoint(&path, &manifest.plugin.entrypoint)
                            .map(|entrypoint| (manifest, entrypoint))
                    })
                    .is_some_and(|(manifest, entrypoint)| {
                        package::verify_package_checksums(&entrypoint) == Ok(true)
                            && self.manifest_matches_runtime(&manifest, &entrypoint)
                    });
                if valid {
                    println!(
                        "  {} {}",
                        report::success("✓ Valid"),
                        report::path(visible(&path))
                    );
                } else {
                    println!(
                        "  {} {}",
                        report::danger("✗ Invalid"),
                        report::path(visible(&path))
                    );
                    failed_plugins.push(path);
                }
                continue;
            }

            if let Some(extension) = path.extension() {
                if extension == "so" || extension == "dll" || extension == "dylib" {
                    if catalog::STATIC_MUSL {
                        human::issue(
                            report::warning("Skipped"),
                            format!("{} · {}", visible(&path), catalog::NATIVE_UNAVAILABLE),
                        );
                        continue;
                    }

                    match std::panic::catch_unwind(|| self.validate_plugin(&path)) {
                        Ok(Ok(true)) => println!(
                            "  {} {}",
                            report::success("✓ Valid"),
                            report::path(visible(&path))
                        ),
                        Ok(Ok(false)) => {
                            println!(
                                "  {} {}",
                                report::danger("✗ Invalid"),
                                report::path(visible(&path))
                            );
                            failed_plugins.push(path);
                        }
                        Ok(Err(e)) => {
                            human::issue(
                                report::danger("✗"),
                                format!("Error validating plugin {}: {e}", visible(&path)),
                            );
                            failed_plugins.push(path);
                        }
                        Err(_) => {
                            human::issue(
                                report::danger("✗"),
                                format!("Plugin validation panicked: {}", visible(&path)),
                            );
                            failed_plugins.push(path);
                        }
                    }
                }
            }
        }

        let quarantine = plugins_dir.join(".quarantine").join(
            jiff::ZonedDateTime::now()
                .strftime("%Y%m%d-%H%M%S")
                .to_string(),
        );
        for path in failed_plugins {
            fs::create_dir_all(&quarantine)?;
            let Some(file_name) = path.file_name() else {
                continue;
            };
            let mut destination = quarantine.join(file_name);
            if destination.exists() {
                destination = quarantine.join(format!(
                    "{}-{}",
                    file_name.to_string_lossy(),
                    std::process::id()
                ));
            }
            if let Err(e) = fs::rename(&path, &destination) {
                human::warn(format!(
                    "Failed to quarantine invalid plugin {}: {}",
                    visible(&path),
                    e
                ));
            } else {
                println!(
                    "{}",
                    report::row(
                        2,
                        &[
                            report::warning("Quarantined invalid plugin at"),
                            report::path(visible(&destination)),
                            report::muted("(recoverable)")
                        ]
                    )
                );
            }
        }

        println!("  {}", report::label("Plugin cleaning complete"));
        Ok(())
    }

    fn validate_plugin<P: AsRef<Path>>(&self, path: P) -> Result<bool> {
        let mut probe = PluginManager::new(self.config.clone());
        Ok(probe.load_plugin(path).is_ok())
    }
}

pub(crate) fn resolve_manifest_entrypoint(plugin_dir: &Path, entrypoint: &str) -> Option<PathBuf> {
    let exact = plugin_dir.join(entrypoint);
    let platform_name = format!(
        "{}{}{}",
        std::env::consts::DLL_PREFIX,
        entrypoint,
        std::env::consts::DLL_SUFFIX
    );
    let without_prefix = format!("{}{}", entrypoint, std::env::consts::DLL_SUFFIX);
    [
        exact,
        plugin_dir.join(platform_name),
        plugin_dir.join(without_prefix),
    ]
    .into_iter()
    .find(|candidate| is_regular_file(candidate))
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_file())
        .unwrap_or(false)
}

fn is_regular_directory(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_dir())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_all_human_plugin_formats() {
        for format in [
            "default",
            "long",
            "tree",
            "grid",
            "recursive",
            "sizemap",
            "timeline",
            "git",
            "fuzzy",
        ] {
            assert_eq!(normalize_plugin_format(format), Some(format));
        }
        assert_eq!(normalize_plugin_format("table"), Some("long"));
        assert_eq!(normalize_plugin_format("unknown"), None);
    }

    #[test]
    fn plugin_name_hint_handles_platform_library_prefix() {
        assert_eq!(
            plugin_name_hint(Path::new("libfile_hash.dylib")).as_deref(),
            Some("file_hash")
        );
        assert_eq!(
            plugin_name_hint(Path::new("file_hash.dll")).as_deref(),
            Some("file_hash")
        );
    }

    #[test]
    fn wasm_runtime_is_explicitly_unsupported_on_i686() {
        assert!(!wasm_runtime_supported("i686"));
        assert!(wasm_runtime_supported("x86_64"));
        assert!(wasm_runtime_supported("aarch64"));
    }

    #[test]
    fn wasm_runtime_reports_when_the_feature_is_disabled() {
        let error =
            ensure_wasm_runtime_available_for("example", "linux", "x86_64", false).unwrap_err();
        assert!(error.to_string().contains("--features wasm-plugins"));
    }

    #[test]
    fn wasm_runtime_reports_when_the_platform_is_unsupported() {
        let netbsd =
            ensure_wasm_runtime_available_for("example", "netbsd", "x86_64", false).unwrap_err();
        let i686 = ensure_wasm_runtime_available_for("example", "linux", "i686", true).unwrap_err();

        assert!(netbsd.to_string().contains("unsupported on netbsd/x86_64"));
        assert!(i686.to_string().contains("unsupported on linux/i686"));
    }

    #[cfg(all(
        feature = "wasm-plugins",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    #[test]
    fn wasm_runtime_is_available_when_the_feature_and_architecture_are_supported() {
        ensure_wasm_runtime_available("example").unwrap();
    }

    #[test]
    fn discovery_does_not_create_missing_plugin_directories() {
        let root = tempfile::tempdir().unwrap();
        let plugin_dir = root.path().join("plugins");
        let mut manager = PluginManager::new(Config::default());

        manager
            .discover_plugin_paths_named(std::slice::from_ref(&plugin_dir), &HashSet::new())
            .unwrap();
        manager
            .discover_plugin_paths_named(
                std::slice::from_ref(&plugin_dir),
                &HashSet::from(["missing".to_string()]),
            )
            .unwrap();
        manager
            .discover_plugin_paths(std::slice::from_ref(&plugin_dir))
            .unwrap();

        assert!(!plugin_dir.exists());
    }

    #[cfg(unix)]
    #[test]
    fn selective_discovery_does_not_load_unrelated_libraries() {
        let root = tempfile::tempdir().unwrap();
        // Not a loadable library: if discovery fell back to loading every
        // candidate, this would surface as a loaded path or an error.
        fs::write(root.path().join("libunrelated.so"), b"not a library").unwrap();
        let mut manager = PluginManager::new(Config::default());

        manager
            .discover_plugin_paths_named(
                &[root.path().to_path_buf()],
                &HashSet::from(["requested".to_string()]),
            )
            .unwrap();

        assert!(manager.loaded_paths.is_empty());
        assert!(manager.plugins.is_empty());
    }

    #[test]
    fn resolves_logical_manifest_entrypoint() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join(format!(
            "{}example{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ));
        fs::write(&library, b"not a real library").unwrap();
        assert_eq!(
            resolve_manifest_entrypoint(root.path(), "example").as_deref(),
            Some(library.as_path())
        );
    }

    #[test]
    fn loading_an_invalid_library_returns_an_error() {
        let root = tempfile::tempdir().unwrap();
        let library = root.path().join(format!(
            "{}invalid{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        ));
        fs::write(&library, b"not a dynamic library").unwrap();
        let mut manager = PluginManager::new(Config::default());

        assert!(manager.load_plugin(&library).is_err());
    }

    #[test]
    fn legacy_v1_and_v2_symbols_are_detected_without_loading_the_library() {
        use object::write::{Object, Symbol, SymbolSection};
        use object::{
            Architecture, BinaryFormat, Endianness, SymbolFlags, SymbolKind, SymbolScope,
        };

        for (symbol, expected) in [("_plugin_create", 1), ("_plugin_create_v2", 2)] {
            let root = tempfile::tempdir().unwrap();
            let library = root.path().join(format!("legacy-v{expected}.o"));
            let mut object =
                Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
            object.add_symbol(Symbol {
                name: symbol.as_bytes().to_vec(),
                value: 0,
                size: 0,
                kind: SymbolKind::Text,
                scope: SymbolScope::Dynamic,
                weak: false,
                section: SymbolSection::Undefined,
                flags: SymbolFlags::None,
            });
            fs::write(&library, object.write().unwrap()).unwrap();

            assert_eq!(detect_legacy_plugin_api(&library), Some(expected));
        }
    }

    fn typed_action() -> ActionDescriptor {
        toml::from_str(
            r#"
id = "query"
arguments = [
  { name = "path", type = "path", position = 0, required = true },
  { name = "limit", type = "integer", option = "--limit", default = 10, min = 1, max = 100 },
  { name = "verbose", type = "boolean", option = "--verbose" },
  { name = "tag", type = "string", option = "--tag", repeatable = true, choices = ["a", "b"] },
]
output = { type = "value" }
"#,
        )
        .unwrap()
    }

    #[test]
    fn typed_arguments_validate_options_defaults_ranges_and_repeats() {
        let values = parse_action_arguments(
            &typed_action(),
            &[
                "README.md".into(),
                "--verbose".into(),
                "--limit=20".into(),
                "--tag".into(),
                "a".into(),
                "--tag=b".into(),
            ],
        )
        .unwrap();
        assert!(matches!(
            values["path"].value,
            Some(proto::typed_value::Value::PathValue(_))
        ));
        assert!(matches!(
            values["limit"].value,
            Some(proto::typed_value::Value::IntegerValue(20))
        ));
        assert!(matches!(
            values["verbose"].value,
            Some(proto::typed_value::Value::BooleanValue(true))
        ));
        assert!(matches!(
            values["tag"].value,
            Some(proto::typed_value::Value::ListValue(_))
        ));
    }

    #[test]
    fn typed_arguments_reject_invalid_host_input_before_invocation() {
        let action = typed_action();
        assert!(
            parse_action_arguments(&action, &["README.md".into(), "--limit=0".into()]).is_err()
        );
        assert!(parse_action_arguments(&action, &["README.md".into(), "--tag=c".into()]).is_err());
        assert!(parse_action_arguments(&action, &[]).is_err());
        assert!(
            parse_action_arguments(&action, &["README.md".into(), "--unknown".into()]).is_err()
        );
    }
}
