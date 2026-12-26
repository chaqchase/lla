//! Exercise package management through the public CLI without a network,
//! plugin runtime or the user's plugin directory.
#![cfg(feature = "dynamic-plugins")]
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn lla(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_lla"))
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("APPDATA", root.join("AppData/Roaming"))
        .env("LOCALAPPDATA", root.join("AppData/Local"))
        .env("XDG_CONFIG_HOME", root.join(".config"))
        .env("XDG_CACHE_HOME", root.join(".cache"))
        .env("LLA_PLUGIN_DATA_DIR", root.join("data"))
        .env("NO_COLOR", "1")
        .current_dir(root)
        .arg("--plugins-dir")
        .arg(root.join("packages"))
        .args(args)
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn error(out: &Output) -> String {
    assert!(!out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn package(root: &Path, name: &str) {
    let dir = root.join("packages").join(name);
    fs::create_dir_all(&dir).unwrap();
    let source = format!(
        r#"schema_version = 3
[plugin]
id = "dev.example.{name}"
name = "{name}"
runtime = "native"
entrypoint = "{name}.so"
version = "4.5.6"
api_min = 3
api_max = 3
description = "Fixture package"
[permissions]
filesystem = ["read:selection"]
[[fields]]
name = "{name}_score"
type = "integer"
filterable = true
[[actions]]
id = "help"
description = "Show help"
examples = ["lla plugin run {name} help"]
"#
    );
    // A runtime load would fail. Manifest inspection must still succeed.
    let binary = "deliberately not a dynamic library";
    fs::write(dir.join("plugin.toml"), &source).unwrap();
    fs::write(dir.join(format!("{name}.so")), binary).unwrap();
    fs::write(
        dir.join("checksums.toml"),
        format!(
            "[files]\n\"{name}.so\" = \"{:x}\"\n\"plugin.toml\" = \"{:x}\"\n",
            Sha256::digest(binary),
            Sha256::digest(&source)
        ),
    )
    .unwrap();
}

#[test]
fn manifest_inspection_is_read_only_and_verifies_the_binary() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    package(root, "demo");
    let info = stdout(&lla(root, &["plugin", "info", "demo"]));
    assert!(info.contains("lla plugin run demo help"));
    let permissions = stdout(&lla(root, &["plugin", "permissions", "demo"]));
    assert!(permissions.contains("fully trusted") && permissions.contains("read:selection"));
    let search = stdout(&lla(root, &["plugin", "search", "demo"]));
    assert!(search.contains("demo v4.5.6") && search.contains("Fixture package"));
    let fields = stdout(&lla(root, &["plugin", "fields"]));
    assert!(
        fields.contains("demo.demo_score")
            && fields.contains("code_complexity.cyclomatic_complexity")
    );
    assert!(error(&lla(root, &["--where", "demo_score > 0"])).contains("--enable-plugin demo"));
    let dir = root.join("packages/demo");
    assert!(!dir.join(".lla-verified").exists());
    fs::write(dir.join("demo.so"), "modified").unwrap();
    assert!(error(&lla(root, &["plugin", "info", "demo"]))
        .to_lowercase()
        .contains("checksum"));
}

#[test]
fn unattended_installs_require_an_explicit_selection_before_any_download() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    for args in [vec!["install", "--prebuilt"], vec!["install", "--dir", "."]] {
        assert!(error(&lla(root, &args)).contains("name or --all"));
    }
    assert!(error(&lla(root, &["install", "--all", "demo"])).contains("--all"));
    assert!(!root.join("packages").exists());
}

#[test]
fn removal_keeps_other_packages_shortcuts_and_plugin_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let packages = root.join("packages");
    for name in ["demo", "other"] {
        package(root, name);
    }
    let mut metadata = String::new();
    for name in ["demo", "other"] {
        metadata.push_str(&format!(
            r#"[plugins.{name}]
name = "{name}"
version = "4.5.6"
source = {{ Local = {{ directory = "." }} }}
installed_at = "2025-01-01"
last_updated = "2025-01-01"
"#
        ));
    }
    fs::write(packages.join("metadata.toml"), metadata).unwrap();
    fs::write(packages.join("demo/settings.toml"), "custom=true").unwrap();
    let profile = format!(
        r#"plugins_dir = {}
enabled_plugins = ["demo"]
[shortcuts.trydemo]
plugin_name = "demo"
action = "help"
"#,
        toml::Value::String(packages.to_string_lossy().into_owned())
    );
    fs::write(root.join(".lla.toml"), &profile).unwrap();
    let removed = lla(root, &["plugin", "remove", "demo"]);
    assert!(stdout(&removed).contains("Removed demo"));
    let warnings = String::from_utf8_lossy(&removed.stderr);
    assert!(
        warnings.contains("trydemo") && warnings.contains("enabled_plugins"),
        "{warnings}"
    );
    assert!(!packages.join("demo/demo.so").exists());
    assert!(packages.join("other/other.so").exists());
    assert_eq!(
        fs::read_to_string(packages.join("demo/settings.toml")).unwrap(),
        "custom=true"
    );
    assert_eq!(fs::read_to_string(root.join(".lla.toml")).unwrap(), profile);
    let metadata = fs::read_to_string(packages.join("metadata.toml")).unwrap();
    assert!(metadata.contains("other") && !metadata.contains("demo"));
}
