# `lla_plugin_sdk`

The maintained Rust SDK for lla Plugin Platform v3.

Plugin authors implement the high-level `Plugin` trait and export either a
native dynamic library with `export_plugin!` or a WebAssembly component with
`export_component!`. The SDK provides entry decoration, overridable native
batching, typed actions, structured output, panic containment, and compile-time
manifest embedding.

Start with the repository's
[plugin development guide](https://github.com/chaqchase/lla/blob/main/docs/plugins/developing.md).
The complete schema is documented in the
[manifest reference](https://github.com/chaqchase/lla/blob/main/docs/plugins/manifest.md).

```rust
use lla_plugin_sdk::{interface::proto, Plugin};

#[derive(Default)]
struct Example;

impl Plugin for Example {
    fn decorate_entry(
        &mut self,
        mut entry: proto::DecoratedEntry,
    ) -> proto::DecoratedEntry {
        entry.custom_fields.insert("example".into(), "yes".into());
        entry
    }
}

lla_plugin_sdk::export_plugin!(Example);
```

Every plugin crate must contain a valid schema-3 `plugin.toml` at its crate
root. The export macro validates and embeds that file in the compiled artifact.

## Expose a numeric field for selection

Declare the field in the provider manifest. Set each operation explicitly.

```toml
[[fields]]
name = "cyclomatic_complexity"
type = "integer"
sortable = true
filterable = true
```

Insert the typed integer when a file can be analyzed. Keep the formatted label separate and omit missing measurements.

```rust
use lla_plugin_sdk::{interface::proto::DecoratedEntry, value, DecoratedEntryExt};

fn add_metric(entry: &mut DecoratedEntry, score: i64) {
    entry.insert_field("cyclomatic_complexity", value::integer(score), score.to_string());
}
```

The bundled [code complexity provider](../plugins/code_complexity/src/lib.rs) shows a complete batch implementation. After installing it, try the following in a directory with source files.

```bash
lla plugin fields
lla --enable-plugin code_complexity --where 'cyclomatic_complexity >= 5' --sort cyclomatic_complexity -r
```
