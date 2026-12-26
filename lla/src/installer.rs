use crate::commands::args::{Args, InstallSelection, UpgradeCommand};
use crate::error::{LlaError, Result};
use crate::theme::color_value_to_color;
use crate::utils::color::{get_theme, ColorState};
use colored::{Color, Colorize};
use console::Term;
#[cfg(feature = "dynamic-plugins")]
use dialoguer::Confirm;
use dialoguer::MultiSelect;
use flate2::read::GzDecoder;
use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use lla_plugin_interface::manifest::{PluginManifest, PluginRuntime};
#[cfg(feature = "dynamic-plugins")]
use lla_plugin_interface::PLUGIN_API_VERSION;
use lla_plugin_utils::ui::components::{BoxComponent, BoxStyle, LlaDialoguerTheme};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, IsTerminal, Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};
use tar::Archive;
use toml::{self, Value};
use ureq::{Agent, AgentBuilder, Error as UreqError, Request};
use walkdir::WalkDir;
use zip::ZipArchive;

mod releases;
pub(crate) use releases::ReleaseRequest;

const PREBUILT_USER_AGENT: &str = concat!("lla/", env!("CARGO_PKG_VERSION"), " prebuilt-installer");

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone)]
struct PrebuiltPlugin {
    path: PathBuf,
    name: String,
    version: String,
    description: String,
}

#[derive(Debug, Clone, Copy)]
struct HostTarget {
    os_label: &'static str,
    arch_label: &'static str,
    library_extension: &'static str,
}

pub(crate) fn has_prebuilt_plugins() -> bool {
    HostTarget::detect().is_ok()
}

impl InstallSelection {
    pub fn check_terminal(&self) -> Result<()> {
        if matches!(self, Self::Interactive)
            && !(std::io::stdout().is_terminal()
                && std::io::stdin().is_terminal()
                && std::io::stderr().is_terminal())
        {
            return Err(LlaError::Plugin(
                "Unattended installation requires a plugin name or --all. Pass the name after the install source.".into(),
            ));
        }
        Ok(())
    }

    fn choose<T: Clone>(
        &self,
        plugins: &[T],
        name: impl Fn(&T) -> String,
    ) -> Result<Option<Vec<T>>> {
        match self {
            Self::Interactive => {
                self.check_terminal()?;
                Ok(None)
            }
            Self::All => Ok(Some(plugins.to_vec())),
            Self::Named(names) => {
                let mut selected = Vec::new();
                for requested in names {
                    let mut found = plugins.iter().filter(|p| name(p) == *requested);
                    let plugin = found.next().ok_or_else(|| {
                        LlaError::Plugin(format!(
                            "Plugin '{requested}' was not found in the selected source"
                        ))
                    })?;
                    if found.next().is_some() {
                        return Err(LlaError::Plugin(format!(
                            "Multiple packages named '{requested}' in the selected source"
                        )));
                    }
                    if !selected.iter().any(|item| name(item) == *requested) {
                        selected.push(plugin.clone());
                    }
                }
                Ok(Some(selected))
            }
        }
    }
}

impl HostTarget {
    fn detect() -> Result<Self> {
        Self::for_platform(std::env::consts::OS, std::env::consts::ARCH)
    }

    fn for_platform(os: &str, arch: &str) -> Result<Self> {
        match (os, arch) {
            ("macos", "x86_64") => Ok(Self {
                os_label: "macos",
                arch_label: "amd64",
                library_extension: "dylib",
            }),
            ("macos", "aarch64") => Ok(Self {
                os_label: "macos",
                arch_label: "arm64",
                library_extension: "dylib",
            }),
            ("linux", "x86_64") => Ok(Self {
                os_label: "linux",
                arch_label: "amd64",
                library_extension: "so",
            }),
            ("linux", "aarch64") => Ok(Self {
                os_label: "linux",
                arch_label: "arm64",
                library_extension: "so",
            }),
            ("linux", arch) if arch == "i686" || arch == "x86" => Ok(Self {
                os_label: "linux",
                arch_label: "i686",
                library_extension: "so",
            }),
            ("windows", "x86_64") => Ok(Self {
                os_label: "windows",
                arch_label: "amd64",
                library_extension: "dll",
            }),
            ("windows", "aarch64") => Ok(Self {
                os_label: "windows",
                arch_label: "arm64",
                library_extension: "dll",
            }),
            _ => Err(LlaError::Plugin(format!(
                "Unsupported platform for prebuilt plugins: {os}-{arch}. Build trusted plugin sources with 'lla install --dir' or 'lla install --git'."
            ))),
        }
    }

    fn asset_candidates(&self) -> Vec<String> {
        if self.os_label == "windows" {
            return vec![format!("plugins-{}-{}.zip", self.os_label, self.arch_label)];
        }
        vec![
            format!("plugins-{}-{}.tar.gz", self.os_label, self.arch_label),
            format!("plugins-{}-{}.zip", self.os_label, self.arch_label),
        ]
    }
}

#[derive(Debug, Clone, Copy)]
struct CliBinaryTarget {
    os_label: &'static str,
    arch_label: &'static str,
    display_os: &'static str,
    musl: bool,
}

impl CliBinaryTarget {
    fn detect() -> Result<Self> {
        use std::env::consts::{ARCH, OS};

        Self::for_platform(OS, ARCH, cfg!(target_env = "musl"))
    }

    fn for_platform(os: &str, arch: &str, musl: bool) -> Result<Self> {
        if musl && os == "linux" && arch != "x86_64" && arch != "aarch64" {
            return Err(LlaError::Other(format!(
                "Unsupported platform for static musl CLI upgrades: {}-{} (supported: Linux on amd64 and arm64)",
                os, arch
            )));
        }

        match (os, arch) {
            ("macos", "x86_64") => Ok(Self {
                os_label: "macos",
                arch_label: "amd64",
                display_os: "macOS",
                musl: false,
            }),
            ("macos", "aarch64") => Ok(Self {
                os_label: "macos",
                arch_label: "arm64",
                display_os: "macOS",
                musl: false,
            }),
            ("linux", "x86_64") => Ok(Self {
                os_label: "linux",
                arch_label: "amd64",
                display_os: "Linux",
                musl,
            }),
            ("linux", "aarch64") => Ok(Self {
                os_label: "linux",
                arch_label: "arm64",
                display_os: "Linux",
                musl,
            }),
            ("linux", arch) if arch == "i686" || arch == "x86" => Ok(Self {
                os_label: "linux",
                arch_label: "i686",
                display_os: "Linux",
                musl: false,
            }),
            ("netbsd", arch) if arch == "x86_64" || arch == "amd64" => Ok(Self {
                os_label: "netbsd",
                arch_label: "amd64",
                display_os: "NetBSD",
                musl: false,
            }),
            ("windows", "x86_64") => Ok(Self {
                os_label: "windows",
                arch_label: "amd64",
                display_os: "Windows",
                musl: false,
            }),
            ("windows", "aarch64") => Ok(Self {
                os_label: "windows",
                arch_label: "arm64",
                display_os: "Windows",
                musl: false,
            }),
            _ => Err(LlaError::Other(format!(
                "Unsupported platform for CLI upgrades: {}-{} (supported: Windows/macOS/Linux on amd64 and arm64; Linux on i686; NetBSD on amd64)",
                os, arch
            ))),
        }
    }

    fn asset_name(&self) -> String {
        let musl_suffix = if self.musl { "-musl" } else { "" };
        let executable_suffix = if self.os_label == "windows" {
            ".exe"
        } else {
            ""
        };
        format!(
            "lla-{}-{}{}{}",
            self.os_label, self.arch_label, musl_suffix, executable_suffix
        )
    }

    fn human_label(&self) -> String {
        let libc = if self.musl { " musl" } else { "" };
        format!("{}{} ({})", self.display_os, libc, self.arch_label)
    }
}

#[derive(Clone, Copy)]
enum StatusKind {
    Success,
    Info,
    Error,
}

struct InstallerUi<'a> {
    color_state: &'a ColorState,
    stdout: Term,
}

impl<'a> InstallerUi<'a> {
    fn new(color_state: &'a ColorState) -> Self {
        Self {
            color_state,
            stdout: Term::stdout(),
        }
    }

    fn write_stdout(&self, line: impl AsRef<str>) {
        let _ = self.stdout.write_line(line.as_ref());
        let _ = self.stdout.flush();
    }

    fn blank_line(&self) {
        self.write_stdout("");
    }

    fn stylize(&self, text: &str, color: Color, bold: bool) -> String {
        if self.color_state.is_enabled() {
            let styled = if bold {
                text.color(color).bold()
            } else {
                text.color(color)
            };
            styled.to_string()
        } else {
            text.to_string()
        }
    }

    fn accent_color(&self) -> Color {
        let theme = get_theme();
        color_value_to_color(&theme.colors.directory)
    }

    fn success_color(&self) -> Color {
        let theme = get_theme();
        color_value_to_color(&theme.colors.executable)
    }

    fn error_color(&self) -> Color {
        let theme = get_theme();
        color_value_to_color(&theme.colors.permission_exec)
    }

    fn info_color(&self) -> Color {
        let theme = get_theme();
        color_value_to_color(&theme.colors.date)
    }

    fn muted_color(&self) -> Color {
        Color::BrightBlack
    }

    fn format_size(bytes: u64) -> String {
        const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
        let mut size = bytes as f64;
        let mut unit_index = 0;

        while size >= 1024.0 && unit_index < UNITS.len() - 1 {
            size /= 1024.0;
            unit_index += 1;
        }

        if unit_index == 0 {
            format!("{:.0} {}", size, UNITS[unit_index])
        } else {
            format!("{:.1} {}", size, UNITS[unit_index])
        }
    }

    fn format_speed(bytes_per_sec: f64) -> String {
        Self::format_size(bytes_per_sec as u64) + "/s"
    }

    fn format_duration(duration: Duration) -> String {
        let total_secs = duration.as_secs();
        if total_secs >= 3600 {
            format!(
                "{}h{}m{}s",
                total_secs / 3600,
                (total_secs % 3600) / 60,
                total_secs % 60
            )
        } else if total_secs >= 60 {
            format!("{}m{}s", total_secs / 60, total_secs % 60)
        } else {
            format!("{}s", total_secs)
        }
    }

    fn accent_text(&self, text: &str) -> String {
        self.stylize(text, self.accent_color(), true)
    }

    fn highlight_text(&self, text: &str) -> String {
        self.stylize(text, self.accent_color(), false)
    }

    fn muted_text(&self, text: &str) -> String {
        self.stylize(text, self.muted_color(), false)
    }

    fn info_text(&self, text: &str) -> String {
        self.stylize(text, self.info_color(), false)
    }

    fn error_text(&self, text: &str) -> String {
        self.stylize(text, self.error_color(), false)
    }

    fn status_icon(&self, kind: StatusKind) -> String {
        match kind {
            StatusKind::Success => self.stylize("✔", self.success_color(), true),
            StatusKind::Info => self.stylize("ℹ", self.info_color(), true),
            StatusKind::Error => self.stylize("✗", self.error_color(), true),
        }
    }

    fn format_status(&self, kind: StatusKind, message: impl AsRef<str>) -> String {
        format!("  {} {}", self.status_icon(kind), message.as_ref())
    }

    fn print_status(&self, kind: StatusKind, message: impl AsRef<str>) {
        let formatted = self.format_status(kind, message);
        self.write_stdout(formatted);
    }

    fn section(&self, title: &str) {
        self.blank_line();
        let dot = self.stylize("›", self.accent_color(), true);
        let label = self.accent_text(title);
        self.write_stdout(format!("  {} {}", dot, label));
    }

    fn banner(&self, title: &str) {
        let content = format!("  {}", title);
        let output = BoxComponent::new(content)
            .style(BoxStyle::Rounded)
            .title(self.accent_text("lla"))
            .padding(1)
            .render();
        self.write_stdout(output);
    }

    fn name_with_version(&self, name: &str, version: &str) -> String {
        let version_tag = format!("v{}", version);
        format!(
            "{}  {}",
            self.accent_text(name),
            self.muted_text(&version_tag)
        )
    }

    fn progress_message(&self, label: &str, subject: &str) -> String {
        format!("{} {}", self.info_text(label), self.highlight_text(subject))
    }

    fn spinner_token(&self) -> &'static str {
        match self.accent_color() {
            Color::Black => "black",
            Color::Red => "red",
            Color::Green => "green",
            Color::Yellow => "yellow",
            Color::Blue => "blue",
            Color::Magenta => "magenta",
            Color::Cyan => "cyan",
            Color::White => "white",
            Color::BrightBlack => "bright_black",
            Color::BrightRed => "bright_red",
            Color::BrightGreen => "bright_green",
            Color::BrightYellow => "bright_yellow",
            Color::BrightBlue => "bright_blue",
            Color::BrightMagenta => "bright_magenta",
            Color::BrightCyan => "bright_cyan",
            Color::BrightWhite => "bright_white",
            _ => "cyan",
        }
    }

    fn progress_style(&self) -> ProgressStyle {
        let template = if self.color_state.is_enabled() {
            format!("{{spinner:.{}}} {{wide_msg}}", self.spinner_token())
        } else {
            "{spinner} {wide_msg}".to_string()
        };

        ProgressStyle::with_template(&template)
            .expect("valid progress style template")
            .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
    }

    fn download_progress_style(&self) -> ProgressStyle {
        let template = if self.color_state.is_enabled() {
            format!(
                "{{spinner:.{}}} {{msg}} [{{bar:18.{}/{}}}] {{percent}}% {{bytes}}/{{total_bytes}} ({{eta}})",
                self.spinner_token(),
                self.spinner_token(),
                "black"
            )
        } else {
            "{spinner} {msg} [{bar:18}] {percent}% {bytes}/{total_bytes} ({eta})".to_string()
        };

        ProgressStyle::with_template(&template)
            .expect("valid download progress style template")
            .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
            .progress_chars("█▉▊▋▌▍▎▏ ")
    }

    fn build_progress_style(&self) -> ProgressStyle {
        let template = if self.color_state.is_enabled() {
            format!(
                "{{spinner:.{}}} {{wide_msg}} {{elapsed}}",
                self.spinner_token()
            )
        } else {
            "{spinner} {wide_msg} {elapsed}".to_string()
        };

        ProgressStyle::with_template(&template)
            .expect("valid build progress style template")
            .tick_chars("⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏")
    }

    fn complete_progress(&self, pb: &ProgressBar) {
        // Stop the spinner animation
        pb.disable_steady_tick();

        // Finish and clear the progress bar immediately
        // Don't show any completion message here - it will be shown in the summary
        pb.finish_and_clear();

        // Brief delay to let the terminal fully process the clear
        std::thread::sleep(std::time::Duration::from_millis(1));
    }

    fn complete_progress_standalone(
        &self,
        pb: &ProgressBar,
        kind: StatusKind,
        message: impl AsRef<str>,
    ) {
        // This version is for standalone progress bars (not grouped with others)
        // Stop the spinner animation
        pb.disable_steady_tick();

        // Format the final message with status icon
        let final_message = self.format_status(kind, message);

        // Clear first, then print to stdout
        pb.finish_and_clear();

        // Critical: ensure stderr is flushed and give terminal time to process
        let _ = std::io::stderr().flush();
        std::thread::sleep(std::time::Duration::from_millis(10));

        // Now write the status to stdout
        self.write_stdout(final_message);
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub enum PluginSource {
    Git {
        url: String,
    },
    Local {
        directory: String,
    },
    Prebuilt {
        release_tag: String,
        asset: String,
        checksum: Option<String>,
    },
}

#[derive(Serialize, Deserialize, Clone)]
pub struct PluginMetadata {
    name: String,
    version: String,
    source: PluginSource,
    installed_at: String,
    last_updated: String,
    repository_name: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct MetadataStore {
    plugins: HashMap<String, PluginMetadata>,
}

impl PluginMetadata {
    fn new(
        name: String,
        version: String,
        source: PluginSource,
        repository_name: Option<String>,
    ) -> Self {
        let now = jiff::ZonedDateTime::now()
            .strftime("%FT%T%.f%:z")
            .to_string();
        Self {
            name,
            version,
            source,
            installed_at: now.clone(),
            last_updated: now,
            repository_name,
        }
    }

    #[cfg(feature = "dynamic-plugins")]
    fn update_timestamp(&mut self) {
        self.last_updated = jiff::ZonedDateTime::now()
            .strftime("%FT%T%.f%:z")
            .to_string();
    }
}

#[derive(Default)]
struct InstallSummary {
    successful: Vec<(String, String)>,
    failed: Vec<(String, String)>,
}

impl InstallSummary {
    fn add_success(&mut self, name: String, version: String) {
        self.successful.push((name, version));
    }

    fn add_failure(&mut self, name: String, error: String) {
        self.failed.push((name, error));
    }

    fn display(&self, ui: &InstallerUi) {
        if self.successful.is_empty() && self.failed.is_empty() {
            ui.print_status(StatusKind::Info, "No plugins processed");
            return;
        }

        let mut lines: Vec<String> = Vec::new();

        if !self.successful.is_empty() {
            let header = format!(
                "  {} {}",
                ui.stylize("●", ui.success_color(), true),
                ui.stylize(
                    &format!("Installed ({})", self.successful.len()),
                    ui.success_color(),
                    true,
                )
            );
            lines.push(header);
            lines.push(String::new());
            for (name, version) in &self.successful {
                lines.push(format!(
                    "      {}  {}",
                    ui.accent_text(name),
                    ui.muted_text(&format!("v{}", version))
                ));
            }
        }

        if !self.successful.is_empty() && !self.failed.is_empty() {
            lines.push(String::new());
        }

        if !self.failed.is_empty() {
            let header = format!(
                "  {} {}",
                ui.stylize("●", ui.error_color(), true),
                ui.stylize(
                    &format!("Failed ({})", self.failed.len()),
                    ui.error_color(),
                    true,
                )
            );
            lines.push(header);
            lines.push(String::new());
            for (name, error) in &self.failed {
                lines.push(format!(
                    "      {}  {}",
                    ui.highlight_text(name),
                    ui.error_text(error)
                ));
            }
        }

        let content = lines.join("\n");
        let output = BoxComponent::new(content)
            .style(BoxStyle::Rounded)
            .title(ui.accent_text("Summary"))
            .padding(1)
            .render();
        ui.write_stdout(output);

        let total = self.successful.len() + self.failed.len();
        ui.write_stdout(format!(
            "  {}  {} {} {} {}",
            ui.muted_text("∑"),
            ui.stylize(
                &format!("{} installed", self.successful.len()),
                ui.success_color(),
                false,
            ),
            ui.muted_text("·"),
            ui.stylize(
                &format!("{} failed", self.failed.len()),
                ui.error_color(),
                false,
            ),
            ui.muted_text(&format!("· {} total", total))
        ));
    }
}

pub struct PluginInstaller {
    plugins_dir: PathBuf,
    selection: InstallSelection,
    color_state: ColorState,
    no_progress: bool,
}

pub fn upgrade_cli(args: &Args, options: &UpgradeCommand) -> Result<()> {
    let installer = PluginInstaller::new(&args.plugins_dir, args);
    let ui = installer.ui();

    ui.banner("lla upgrade");

    let target = CliBinaryTarget::detect()?;
    let install_path = determine_install_path(options)?;

    let requested_version = options.release.label();
    let install_path_display = install_path.display().to_string();

    let env_lines = [
        format!(
            "  {}  {}  {}",
            ui.muted_text("Platform    "),
            ui.muted_text("│"),
            ui.highlight_text(&target.human_label())
        ),
        format!(
            "  {}  {}  {}",
            ui.muted_text("Install Path"),
            ui.muted_text("│"),
            ui.highlight_text(&install_path_display)
        ),
        format!(
            "  {}  {}  {}",
            ui.muted_text("Requested   "),
            ui.muted_text("│"),
            ui.highlight_text(&requested_version)
        ),
    ];
    let env_box = BoxComponent::new(env_lines.join("\n"))
        .style(BoxStyle::Rounded)
        .title(ui.accent_text("Environment"))
        .padding(1)
        .render();
    ui.write_stdout(env_box);

    let release_spinner =
        installer.create_status_spinner(&format!("Fetching {requested_version} release"));
    let release = PluginInstaller::fetch_release(&options.release).map_err(|err| {
        ui.complete_progress_standalone(
            &release_spinner,
            StatusKind::Error,
            format!("Failed to fetch release: {}", err),
        );
        err
    })?;
    ui.complete_progress_standalone(
        &release_spinner,
        StatusKind::Success,
        format!("Release {}", ui.highlight_text(&release.tag_name)),
    );

    let asset_name = target.asset_name();
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name.eq_ignore_ascii_case(&asset_name))
        .ok_or_else(|| {
            LlaError::Other(format!(
                "Release {} does not contain the {} binary",
                release.tag_name, asset_name
            ))
        })?;

    ui.section("Download");
    let agent = PluginInstaller::github_agent();
    let temp_dir = tempfile::tempdir()?;
    let download_path = temp_dir.path().join(&asset_name);
    installer.download_to_path(&agent, &asset.browser_download_url, &download_path, &ui)?;
    mark_file_executable(&download_path)?;

    ui.section("Verification");
    verify_cli_checksum(
        &installer,
        &agent,
        &release,
        &asset_name,
        &download_path,
        &ui,
    )?;

    ui.section("Installation");
    install_cli_binary(
        &installer,
        &download_path,
        &install_path,
        &release.tag_name,
        &ui,
    )?;

    let current_version = format!("v{}", env!("CARGO_PKG_VERSION"));
    let summary_lines = [
        format!(
            "  {}  {}  {}  {}",
            ui.muted_text("Previous"),
            ui.muted_text(&current_version),
            ui.stylize("→", ui.accent_color(), true),
            ui.stylize(&release.tag_name, ui.success_color(), true),
        ),
        format!(
            "  {}  {}",
            ui.muted_text("Path    "),
            ui.highlight_text(&install_path_display),
        ),
    ];
    let summary_content = summary_lines.join("\n");
    let summary_box = BoxComponent::new(summary_content)
        .style(BoxStyle::Rounded)
        .title(ui.accent_text("Upgrade Complete"))
        .padding(1)
        .render();
    ui.write_stdout(summary_box);

    ui.print_status(
        StatusKind::Info,
        format!("Run {} to verify", ui.highlight_text("lla --version")),
    );

    // Keep the temporary directory alive until here so the downloaded file is not removed mid-install
    drop(temp_dir);

    Ok(())
}

fn determine_install_path(options: &UpgradeCommand) -> Result<PathBuf> {
    if let Some(path) = &options.install_path {
        return Ok(path.clone());
    }

    std::env::current_exe().map_err(|err| {
        LlaError::Other(format!(
            "Failed to determine current executable path: {}. Pass --path to specify the install location.",
            err
        ))
    })
}

fn verify_cli_checksum(
    installer: &PluginInstaller,
    agent: &Agent,
    release: &GithubRelease,
    asset_name: &str,
    binary_path: &Path,
    ui: &InstallerUi,
) -> Result<()> {
    let spinner = installer.create_status_spinner("Verifying checksum…");
    let expected = match PluginInstaller::fetch_asset_checksum(agent, release, asset_name) {
        Ok(expected) => expected,
        Err(error) => {
            ui.complete_progress_standalone(&spinner, StatusKind::Error, "No verifiable checksum");
            return Err(error);
        }
    };
    let actual = PluginInstaller::calculate_sha256(binary_path)?;
    if actual.eq_ignore_ascii_case(&expected) {
        ui.complete_progress_standalone(
            &spinner,
            StatusKind::Success,
            format!(
                "Checksum OK ({})",
                ui.muted_text(&expected[..expected.len().min(12)])
            ),
        );
        Ok(())
    } else {
        ui.complete_progress_standalone(&spinner, StatusKind::Error, "Checksum mismatch");
        Err(LlaError::Other(format!(
            "Checksum verification failed. Expected {}, got {}",
            expected, actual
        )))
    }
}

/// Finds `asset_name` in a `sha256sum`-style manifest (`<hash>  <name>`, with
/// an optional `*` binary marker and optional `sha256:` hash prefix). The
/// filename column must match exactly.
fn parse_checksum_manifest(content: &str, asset_name: &str) -> Option<String> {
    let mut matches = content.lines().filter_map(|line| {
        let mut parts = line.split_whitespace();
        let checksum = parts.next()?;
        let name = parts.next()?;
        (parts.next().is_none() && name.strip_prefix('*').unwrap_or(name) == asset_name)
            .then_some(checksum)
    });
    let checksum = matches.next()?;
    let checksum = checksum.strip_prefix("sha256:").unwrap_or(checksum);
    (matches.next().is_none()
        && checksum.len() == 64
        && checksum.bytes().all(|c| c.is_ascii_hexdigit()))
    .then(|| checksum.to_string())
}

fn install_cli_binary(
    installer: &PluginInstaller,
    source: &Path,
    destination: &Path,
    release_tag: &str,
    ui: &InstallerUi,
) -> Result<()> {
    let install_message = ui.progress_message("Installing", &destination.display().to_string());
    let spinner = installer.create_status_spinner(&install_message);

    #[cfg(windows)]
    if destination_is_current_executable(destination) {
        self_replace::self_replace(source).map_err(|err| {
            ui.complete_progress_standalone(
                &spinner,
                StatusKind::Error,
                format!("Failed to replace running executable: {}", err),
            );
            LlaError::Other(format!(
                "Failed to replace the running executable at {}: {}",
                destination.display(),
                err
            ))
        })?;
        ui.complete_progress_standalone(
            &spinner,
            StatusKind::Success,
            format!(
                "Installed {} to {}",
                ui.highlight_text(release_tag),
                ui.highlight_text(&destination.display().to_string())
            ),
        );
        return Ok(());
    }

    let parent = destination.parent().ok_or_else(|| {
        LlaError::Other(format!(
            "Invalid install path '{}': missing parent directory",
            destination.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|err| {
        ui.complete_progress_standalone(
            &spinner,
            StatusKind::Error,
            format!("Failed to prepare {}: {}", parent.display(), err),
        );
        LlaError::Other(format!(
            "Unable to create parent directory {}: {}",
            parent.display(),
            err
        ))
    })?;

    let unique_suffix = SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temp_target = parent.join(format!(
        ".lla-upgrade-{}-{}",
        unique_suffix,
        std::process::id()
    ));

    fs::copy(source, &temp_target).map_err(|err| {
        ui.complete_progress_standalone(
            &spinner,
            StatusKind::Error,
            format!("Failed to copy binary: {}", err),
        );
        LlaError::Other(format!(
            "Failed to copy binary to {}: {}",
            temp_target.display(),
            err
        ))
    })?;
    mark_file_executable(&temp_target)?;

    let rename_result = replace_cli_file(&temp_target, destination);
    if let Err(err) = rename_result {
        let _ = fs::remove_file(&temp_target);
        ui.complete_progress_standalone(
            &spinner,
            StatusKind::Error,
            format!("Failed to install binary: {}", err),
        );
        return Err(LlaError::Other(format!(
            "Failed to install to {}: {}. Try re-running with elevated permissions or provide --path.",
            destination.display(),
            err
        )));
    }

    ui.complete_progress_standalone(
        &spinner,
        StatusKind::Success,
        format!(
            "Installed {} to {}",
            ui.highlight_text(release_tag),
            ui.highlight_text(&destination.display().to_string())
        ),
    );
    Ok(())
}

#[cfg(windows)]
fn destination_is_current_executable(destination: &Path) -> bool {
    let Ok(current) = std::env::current_exe() else {
        return false;
    };
    let current = current.canonicalize().unwrap_or(current);
    let destination = destination
        .canonicalize()
        .unwrap_or_else(|_| destination.to_path_buf());
    current == destination
}

#[cfg(not(windows))]
fn replace_cli_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_cli_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    if !destination.exists() {
        return fs::rename(source, destination);
    }

    let backup = destination.with_extension(format!(
        "lla-backup-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    fs::rename(destination, &backup)?;
    match fs::rename(source, destination) {
        Ok(()) => {
            let _ = fs::remove_file(backup);
            Ok(())
        }
        Err(error) => {
            let _ = fs::rename(backup, destination);
            Err(error)
        }
    }
}

fn mark_file_executable(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        fs::set_permissions(path, perms)?;
    }

    #[cfg(not(unix))]
    let _ = path;

    Ok(())
}

impl PluginInstaller {
    pub fn new(plugins_dir: &Path, args: &Args) -> Self {
        let progress_pref = std::env::var("LLA_PROGRESS").unwrap_or_default();
        let force_progress = matches!(
            progress_pref.as_str(),
            "1" | "true" | "TRUE" | "on" | "ON" | "yes" | "YES"
        );
        let force_quiet = matches!(
            progress_pref.as_str(),
            "0" | "false" | "FALSE" | "off" | "OFF" | "no" | "NO"
        );
        let interactive = std::io::stderr().is_terminal();
        let no_progress = if force_progress {
            false
        } else if force_quiet {
            true
        } else {
            !interactive
        };

        PluginInstaller {
            plugins_dir: plugins_dir.to_path_buf(),
            selection: match &args.command {
                Some(crate::commands::args::Command::Install(_, selection)) => selection.clone(),
                _ => InstallSelection::Interactive,
            },
            color_state: ColorState::new(args),
            no_progress,
        }
    }

    fn ui(&self) -> InstallerUi<'_> {
        InstallerUi::new(&self.color_state)
    }

    #[cfg(feature = "dynamic-plugins")]
    fn ensure_wasm_permissions(
        &self,
        manifest: &PluginManifest,
        progress: Option<&ProgressBar>,
    ) -> Result<()> {
        if manifest.plugin.runtime != PluginRuntime::WasmComponent {
            return Ok(());
        }
        crate::plugin::ensure_wasm_runtime_available(&manifest.plugin.name)?;
        let path = crate::plugin::grants::GrantStore::path(&self.plugins_dir);
        let grants = crate::plugin::grants::GrantStore::load(&path).map_err(LlaError::Plugin)?;
        let expanded = grants.expanded_permissions(manifest);
        if expanded.is_empty() && grants.approves(manifest) {
            return Ok(());
        }
        if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
            return Err(LlaError::Plugin(format!(
                "Plugin '{}' requests new permissions ({}); reinstall from a TTY to approve them",
                manifest.plugin.name,
                expanded.join(", ")
            )));
        }
        let prompt = || {
            eprintln!(
                "Plugin '{}' requests: {}",
                manifest.plugin.name,
                if expanded.is_empty() {
                    "no capabilities".to_string()
                } else {
                    expanded.join(", ")
                }
            );
            Confirm::new()
                .with_prompt("Approve these WASM sandbox permissions?")
                .default(false)
                .interact()
                .map_err(|error| LlaError::Plugin(format!("permission prompt failed: {error}")))
        };
        // Permission prompts and progress bars both render on stderr. Suspend an
        // active bar while dialoguer owns the terminal so the prompt remains
        // visible and can receive input instead of being continuously repainted.
        let approved = match progress {
            Some(progress) => progress.suspend(prompt),
            None => prompt(),
        }?;
        if !approved {
            return Err(LlaError::Plugin(format!(
                "Permission approval denied for '{}'",
                manifest.plugin.name
            )));
        }
        Ok(())
    }

    fn truncate_desc(desc: &str, max: usize) -> String {
        if desc.len() <= max {
            desc.to_string()
        } else if max > 1 {
            format!("{}…", desc.chars().take(max - 1).collect::<String>())
        } else {
            String::new()
        }
    }

    fn get_plugin_version(&self, plugin_dir: &Path) -> Result<String> {
        let path = plugin_dir.join("plugin.toml");
        if path.is_file() {
            return Ok(PluginManifest::from_path(&path)
                .map_err(LlaError::Plugin)?
                .plugin
                .version);
        }
        let cargo_toml_path = plugin_dir.join("Cargo.toml");
        let contents = fs::read_to_string(&cargo_toml_path)
            .map_err(|e| LlaError::Plugin(format!("Failed to read Cargo.toml: {}", e)))?;

        let cargo_toml: Value = toml::from_str(&contents)
            .map_err(|e| LlaError::Plugin(format!("Failed to parse Cargo.toml: {}", e)))?;

        let version = cargo_toml
            .get("package")
            .and_then(|p| p.get("version"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| LlaError::Plugin("No version found in Cargo.toml".to_string()))?;

        Ok(version.to_string())
    }

    fn get_plugin_package_name(&self, plugin_dir: &Path) -> Result<String> {
        let cargo_toml_path = plugin_dir.join("Cargo.toml");
        let contents = fs::read_to_string(&cargo_toml_path)
            .map_err(|e| LlaError::Plugin(format!("Failed to read Cargo.toml: {e}")))?;
        let cargo_toml: Value = toml::from_str(&contents)
            .map_err(|e| LlaError::Plugin(format!("Failed to parse Cargo.toml: {e}")))?;
        cargo_toml
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
            .ok_or_else(|| LlaError::Plugin("No package name found in Cargo.toml".to_string()))
    }

    fn load_metadata_store(&self) -> Result<MetadataStore> {
        let metadata_path = self.plugins_dir.join("metadata.toml");
        if !metadata_path.exists() {
            return Ok(MetadataStore::default());
        }

        let contents = fs::read_to_string(&metadata_path)
            .map_err(|e| LlaError::Plugin(format!("Failed to read metadata.toml: {}", e)))?;

        toml::from_str(&contents)
            .map_err(|e| LlaError::Plugin(format!("Failed to parse metadata.toml: {}", e)))
    }

    #[cfg(feature = "dynamic-plugins")]
    fn save_metadata_store(&self, store: &MetadataStore) -> Result<()> {
        let metadata_path = self.plugins_dir.join("metadata.toml");
        fs::create_dir_all(&self.plugins_dir)?;

        let toml_string = toml::to_string_pretty(store)
            .map_err(|e| LlaError::Plugin(format!("Failed to serialize metadata: {}", e)))?;

        let mut temp = tempfile::NamedTempFile::new_in(&self.plugins_dir)?;
        temp.write_all(toml_string.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(&metadata_path)
            .map_err(|e| LlaError::Plugin(format!("Failed to write metadata.toml: {}", e)))?;
        Ok(())
    }

    #[cfg(feature = "dynamic-plugins")]
    fn update_plugin_metadata(
        &self,
        plugin_name: &str,
        mut metadata: PluginMetadata,
    ) -> Result<()> {
        let mut store = self.load_metadata_store()?;
        if let Some(prior) = store.plugins.get(plugin_name) {
            metadata.installed_at.clone_from(&prior.installed_at);
            metadata.update_timestamp();
        }
        store.plugins.insert(plugin_name.to_string(), metadata);
        self.save_metadata_store(&store)
    }

    fn create_progress_style(&self) -> ProgressStyle {
        self.ui().progress_style()
    }

    fn progress_draw_target(&self) -> ProgressDrawTarget {
        if self.no_progress {
            ProgressDrawTarget::hidden()
        } else {
            ProgressDrawTarget::stderr_with_hz(16)
        }
    }

    fn create_status_spinner(&self, message: &str) -> ProgressBar {
        // Always visible single-line status spinner
        let pb = ProgressBar::new_spinner();
        pb.set_draw_target(ProgressDrawTarget::stderr_with_hz(16));
        pb.set_style(self.create_progress_style());
        pb.set_message(message.to_string());
        pb.enable_steady_tick(Duration::from_millis(120));
        pb
    }

    fn create_spinner(&self, message: &str) -> ProgressBar {
        let pb = ProgressBar::new_spinner();
        pb.set_draw_target(self.progress_draw_target());
        pb.set_style(self.create_progress_style());
        pb.set_message(message.to_string());
        if !self.no_progress {
            pb.enable_steady_tick(Duration::from_millis(120));
        }
        pb
    }

    fn create_download_progress(&self, message: &str, total_size: Option<u64>) -> ProgressBar {
        let pb = if let Some(size) = total_size {
            ProgressBar::new(size)
        } else {
            ProgressBar::new_spinner()
        };

        let ui = self.ui();
        pb.set_draw_target(self.progress_draw_target());
        pb.set_style(ui.download_progress_style());
        pb.set_message(message.to_string());
        if !self.no_progress {
            pb.enable_steady_tick(Duration::from_millis(120));
        }
        pb
    }

    fn create_build_progress(&self, message: &str) -> ProgressBar {
        let pb = ProgressBar::new_spinner();
        let ui = self.ui();
        pb.set_draw_target(self.progress_draw_target());
        pb.set_style(ui.build_progress_style());
        pb.set_message(message.to_string());
        if !self.no_progress {
            pb.enable_steady_tick(Duration::from_millis(120));
        }
        pb
    }

    fn github_agent() -> Agent {
        // Bound connection setup and each stalled read, not the whole transfer,
        // so large assets on slow links still complete.
        AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(60))
            .build()
    }

    fn github_request(agent: &Agent, url: &str) -> Request {
        let mut request = agent.get(url).set("User-Agent", PREBUILT_USER_AGENT);
        if let Ok(token) = std::env::var("GITHUB_TOKEN") {
            if !token.trim().is_empty() {
                request = request.set("Authorization", &format!("Bearer {}", token));
            }
        }
        request
    }

    fn map_http_error(context: &str, err: UreqError) -> LlaError {
        match err {
            UreqError::Status(code, response) => {
                let body = response
                    .into_string()
                    .unwrap_or_else(|_| "<no body>".to_string());
                LlaError::Plugin(format!("{} (status {}): {}", context, code, body.trim()))
            }
            UreqError::Transport(transport) => {
                LlaError::Plugin(format!("{}: {}", context, transport))
            }
        }
    }

    fn fetch_release(request: &ReleaseRequest) -> Result<GithubRelease> {
        let agent = Self::github_agent();
        let response = Self::github_request(&agent, &request.url())
            .call()
            .map_err(|err| Self::map_http_error("Failed to fetch release metadata", err))?;

        // The preview index includes up to 100 releases with their asset lists.
        let reader = std::io::BufReader::new(response.into_reader().take(32 * 1024 * 1024));
        request.resolve(reader, env!("CARGO_PKG_VERSION"))
    }

    /// Fetches the release's SHA-256 for `asset_name`. Fails closed: a release
    /// without a checksum manifest, or a manifest that does not list the asset,
    /// is an error rather than an unverified install.
    fn fetch_asset_checksum(
        agent: &Agent,
        release: &GithubRelease,
        asset_name: &str,
    ) -> Result<String> {
        let asset = release
            .assets
            .iter()
            .find(|asset| asset.name.eq_ignore_ascii_case("SHA256SUMS"))
            .ok_or_else(|| {
                LlaError::Plugin(format!(
                    "Release {} does not publish a SHA256SUMS manifest; refusing to install unverified asset '{}'",
                    release.tag_name, asset_name
                ))
            })?;

        let response = Self::github_request(agent, &asset.browser_download_url)
            .call()
            .map_err(|err| Self::map_http_error("Failed to download checksum file", err))?;

        let content = response
            .into_string()
            .map_err(|err| LlaError::Plugin(format!("Failed to read checksum file: {}", err)))?;

        parse_checksum_manifest(&content, asset_name).ok_or_else(|| {
            LlaError::Plugin(format!(
                "SHA256SUMS for release {} requires one valid checksum for '{}'; refusing to install unverified asset",
                release.tag_name, asset_name
            ))
        })
    }

    fn download_to_path(
        &self,
        agent: &Agent,
        url: &str,
        destination: &Path,
        ui: &InstallerUi,
    ) -> Result<u64> {
        let response = Self::github_request(agent, url)
            .call()
            .map_err(|err| Self::map_http_error("Failed to download archive", err))?;

        let content_length = response
            .header("content-length")
            .and_then(|h| h.parse::<u64>().ok());

        let asset_name = destination
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("archive");

        let download_message = ui.progress_message("Downloading", asset_name);
        let progress = self.create_download_progress(&download_message, content_length);

        let mut reader = response.into_reader();
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut file = fs::File::create(destination)?;

        let mut buffer = [0u8; 8192];
        let mut total_bytes = 0u64;
        let start_time = Instant::now();

        loop {
            let bytes_read = reader.read(&mut buffer)?;
            if bytes_read == 0 {
                break;
            }

            file.write_all(&buffer[..bytes_read])?;
            total_bytes += bytes_read as u64;

            if let Some(total) = content_length {
                progress.set_position(total_bytes);
                let speed = if start_time.elapsed().as_secs_f64() > 0.0 {
                    total_bytes as f64 / start_time.elapsed().as_secs_f64()
                } else {
                    0.0
                };

                let eta_text = if total_bytes < total && speed > 0.0 {
                    let remaining_bytes = total - total_bytes;
                    let eta_secs = remaining_bytes as f64 / speed;
                    format!(
                        " - {}",
                        InstallerUi::format_duration(Duration::from_secs(eta_secs as u64))
                    )
                } else {
                    String::new()
                };

                progress.set_message(format!(
                    "{} ({}){}",
                    download_message,
                    InstallerUi::format_speed(speed),
                    eta_text
                ));
            } else {
                progress.set_message(format!(
                    "{} ({})",
                    download_message,
                    InstallerUi::format_size(total_bytes)
                ));
            }
        }

        file.flush()?;

        let size_text = InstallerUi::format_size(total_bytes);
        let elapsed = start_time.elapsed();
        let speed_text = if elapsed.as_secs_f64() > 0.0 {
            format!(
                " at {}",
                InstallerUi::format_speed(total_bytes as f64 / elapsed.as_secs_f64())
            )
        } else {
            String::new()
        };

        let success_message = format!(
            "Downloaded {} {}{}",
            ui.highlight_text(asset_name),
            ui.muted_text(&size_text),
            ui.muted_text(&speed_text)
        );

        ui.complete_progress_standalone(&progress, StatusKind::Success, success_message);
        Ok(total_bytes)
    }

    fn calculate_sha256(path: &Path) -> Result<String> {
        let mut file = fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 8192];

        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }

        let digest = hasher.finalize();
        Ok(format!("{:x}", digest))
    }

    fn write_package_checksums(package_dir: &Path) -> Result<()> {
        let manifest_path = package_dir.join("plugin.toml");
        let manifest_source = fs::read_to_string(&manifest_path).map_err(|error| {
            LlaError::Plugin(format!(
                "Failed to read plugin manifest {}: {error}",
                manifest_path.display()
            ))
        })?;
        let manifest: Value = toml::from_str(&manifest_source).map_err(|error| {
            LlaError::Plugin(format!(
                "Failed to parse plugin manifest {}: {error}",
                manifest_path.display()
            ))
        })?;
        let entrypoint = manifest
            .get("plugin")
            .and_then(|plugin| plugin.get("entrypoint"))
            .and_then(Value::as_str)
            .ok_or_else(|| {
                LlaError::Plugin(format!(
                    "Plugin manifest {} is missing plugin.entrypoint",
                    manifest_path.display()
                ))
            })?;
        let logical_entrypoint = Path::new(entrypoint);
        if logical_entrypoint.is_absolute()
            || !matches!(
                logical_entrypoint
                    .components()
                    .collect::<Vec<_>>()
                    .as_slice(),
                [std::path::Component::Normal(_)]
            )
        {
            return Err(LlaError::Plugin(format!(
                "Plugin manifest {} has an invalid package entrypoint '{}'",
                manifest_path.display(),
                entrypoint
            )));
        }

        let platform_entrypoint = format!(
            "{}{}{}",
            std::env::consts::DLL_PREFIX,
            entrypoint,
            std::env::consts::DLL_SUFFIX
        );
        let entrypoint_without_prefix = format!("{}{}", entrypoint, std::env::consts::DLL_SUFFIX);
        let entrypoint_path = [
            package_dir.join(entrypoint),
            package_dir.join(platform_entrypoint),
            package_dir.join(entrypoint_without_prefix),
        ]
        .into_iter()
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| {
            LlaError::Plugin(format!(
                "Cannot find runtime entrypoint '{}' in plugin package {}",
                entrypoint,
                package_dir.display()
            ))
        })?;
        let entrypoint_name = entrypoint_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                LlaError::Plugin(format!(
                    "Plugin package entrypoint {} has an invalid file name",
                    entrypoint_path.display()
                ))
            })?;

        let mut files = BTreeMap::new();
        for (name, path) in [
            ("plugin.toml", manifest_path.as_path()),
            (entrypoint_name, entrypoint_path.as_path()),
        ] {
            if !path.is_file() {
                return Err(LlaError::Plugin(format!(
                    "Cannot checksum missing plugin package file {}",
                    path.display()
                )));
            }
            files.insert(name.to_string(), Self::calculate_sha256(path)?);
        }

        #[derive(Serialize)]
        struct Inventory {
            files: BTreeMap<String, String>,
        }

        let document = toml::to_string_pretty(&Inventory { files }).map_err(|error| {
            LlaError::Plugin(format!("Failed to serialize plugin checksums: {error}"))
        })?;
        let temporary = package_dir.join("checksums.toml.tmp");
        fs::write(&temporary, document)?;
        fs::rename(temporary, package_dir.join("checksums.toml"))?;
        Ok(())
    }

    fn extract_archive(archive_path: &Path, destination: &Path) -> Result<()> {
        fs::create_dir_all(destination)?;
        let extension = archive_path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("");

        if extension.eq_ignore_ascii_case("zip") {
            let file = fs::File::open(archive_path)?;
            let mut archive = ZipArchive::new(file).map_err(|err| {
                LlaError::Plugin(format!(
                    "Failed to read zip archive {:?}: {}",
                    archive_path, err
                ))
            })?;

            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).map_err(|err| {
                    LlaError::Plugin(format!("Failed to read zip entry: {}", err))
                })?;

                let relative = entry.enclosed_name().ok_or_else(|| {
                    LlaError::Plugin(format!("Invalid plugin archive path at entry {index}"))
                })?;
                if entry.is_symlink() {
                    return Err(LlaError::Plugin(format!(
                        "Unexpected symlink in plugin archive at entry {index}"
                    )));
                }
                let out_path = destination.join(relative);

                if entry.is_dir() {
                    fs::create_dir_all(&out_path)?;
                    continue;
                }

                if let Some(parent) = out_path.parent() {
                    fs::create_dir_all(parent)?;
                }

                let mut outfile = fs::File::create_new(&out_path)?;
                std::io::copy(&mut entry, &mut outfile)?;

                #[cfg(unix)]
                if let Some(mode) = entry.unix_mode() {
                    // Keep only rwx bits; never honour setuid/setgid/sticky from archives.
                    fs::set_permissions(&out_path, fs::Permissions::from_mode(mode & 0o777))?;
                }
            }
        } else {
            let file = fs::File::open(archive_path)?;
            let decoder = GzDecoder::new(file);
            let mut archive = Archive::new(decoder);
            archive.unpack(destination)?;
        }

        Ok(())
    }

    fn collect_prebuilt_plugin_files(target_dir: &Path, extension: &str) -> Result<Vec<PathBuf>> {
        let mut plugins = Vec::new();
        for entry in WalkDir::new(target_dir)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .map(|ext| {
                        ext.eq_ignore_ascii_case(extension) || ext.eq_ignore_ascii_case("wasm")
                    })
                    .unwrap_or(false)
            {
                plugins.push(path.to_path_buf());
            }
        }
        plugins.sort();
        Ok(plugins)
    }

    #[cfg(feature = "dynamic-plugins")]
    fn load_prebuilt_plugin(path: &Path) -> Result<PrebuiltPlugin> {
        Self::verify_plugin_package(path)?;
        let manifest_path = path
            .parent()
            .map(|directory| directory.join("plugin.toml"))
            .unwrap_or_default();
        if manifest_path.is_file() {
            let manifest = PluginManifest::from_path(&manifest_path).map_err(LlaError::Plugin)?;
            if manifest.plugin.runtime == PluginRuntime::WasmComponent {
                crate::plugin::ensure_wasm_runtime_available(&manifest.plugin.name)?;
            } else {
                crate::plugin::catalog::ensure_native_runtime()?;
            }
            if !manifest.supports_host_api(PLUGIN_API_VERSION) {
                return Err(LlaError::Plugin(format!(
                    "Plugin '{}' supports API {}..={} but lla uses API {}",
                    manifest.plugin.name,
                    manifest.plugin.api_min,
                    manifest.plugin.api_max,
                    PLUGIN_API_VERSION
                )));
            }
            // Permission expansion is checked before any package files are installed.
            // Native plugins remain trusted and therefore skip this prompt.
            // WASM grants are persisted atomically in plugin-grants.toml.
            //
            // This also makes unattended installs fail closed.
            //
            // `self` is not available in this associated loader, so the caller
            // performs the prompt immediately before copying the package.
            return Ok(PrebuiltPlugin {
                path: path.to_path_buf(),
                name: manifest.plugin.name,
                version: manifest.plugin.version,
                description: manifest.plugin.description,
            });
        }

        Err(LlaError::Plugin(format!(
            "Plugin package {:?} has no API v3 plugin.toml",
            path
        )))
    }

    #[cfg(feature = "dynamic-plugins")]
    fn verify_plugin_package(entrypoint: &Path) -> Result<()> {
        crate::plugin::package::verify_read_only(entrypoint)
            .and_then(|present| {
                present
                    .then_some(())
                    .ok_or_else(|| "API v3 package is missing checksums.toml".to_string())
            })
            .map_err(LlaError::Plugin)
    }

    #[cfg(not(feature = "dynamic-plugins"))]
    fn load_prebuilt_plugin(_path: &Path) -> Result<PrebuiltPlugin> {
        Err(LlaError::Plugin(
            crate::plugin::DYNAMIC_PLUGINS_UNAVAILABLE.to_string(),
        ))
    }

    fn select_prebuilt_plugins(
        &self,
        plugins: &[PrebuiltPlugin],
        selection: &InstallSelection,
    ) -> Result<Vec<PrebuiltPlugin>> {
        if let Some(chosen) = selection.choose(plugins, |p| p.name.clone())? {
            return Ok(chosen);
        }
        if plugins.is_empty() {
            return Err(LlaError::Plugin("No plugins found in archive".to_string()));
        }
        let ui = self.ui();

        let max_name_width = plugins.iter().map(|p| p.name.len()).max().unwrap_or(0);
        let max_ver_width = plugins
            .iter()
            .map(|p| p.version.len() + 1)
            .max()
            .unwrap_or(0);

        ui.section("Select Plugins");

        let tw = terminal_size::terminal_size()
            .map(|(w, _)| w.0 as usize)
            .unwrap_or(80);
        // multiselect prefix (~8) + name + ver + separators
        let fixed_cols = 8 + max_name_width + 2 + max_ver_width + 2 + 1 + 2;
        let desc_budget = tw.saturating_sub(fixed_cols);

        let theme = LlaDialoguerTheme::default();
        let items: Vec<String> = plugins
            .iter()
            .map(|plugin| {
                let padded_name = format!("{:<width$}", plugin.name, width = max_name_width);
                let padded_ver = format!("v{:<width$}", plugin.version, width = max_ver_width - 1);
                let desc = Self::truncate_desc(&plugin.description, desc_budget);
                format!(
                    "{}  {}  {}  {}",
                    ui.accent_text(&padded_name),
                    ui.muted_text(&padded_ver),
                    ui.muted_text("│"),
                    desc
                )
            })
            .collect();

        let selections = MultiSelect::with_theme(&theme)
            .with_prompt("Select plugins to install")
            .items(&items)
            .defaults(&vec![true; items.len()])
            .interact_on(&Term::stderr())?;

        if selections.is_empty() {
            return Err(LlaError::Plugin("No plugins selected".to_string()));
        }

        Ok(selections
            .into_iter()
            .map(|index| plugins[index].clone())
            .collect())
    }

    fn install_prebuilt_plugin(
        &self,
        plugin: &PrebuiltPlugin,
        release_tag: &str,
        asset_name: &str,
        checksum: Option<&str>,
        progress: Option<&ProgressBar>,
    ) -> Result<()> {
        let stage = plugin
            .path
            .parent()
            .ok_or_else(|| LlaError::Plugin("Missing package directory".into()))?;
        let manifest =
            PluginManifest::from_path(&stage.join("plugin.toml")).map_err(LlaError::Plugin)?;
        let metadata = PluginMetadata::new(
            plugin.name.clone(),
            plugin.version.clone(),
            PluginSource::Prebuilt {
                release_tag: release_tag.to_string(),
                asset: asset_name.to_string(),
                checksum: checksum.map(|value| value.to_string()),
            },
            None,
        );

        self.activate(&manifest, stage, metadata, progress)
    }

    #[cfg(feature = "dynamic-plugins")]
    fn activate(
        &self,
        manifest: &PluginManifest,
        stage: &Path,
        metadata: PluginMetadata,
        progress: Option<&ProgressBar>,
    ) -> Result<()> {
        if metadata.name != manifest.plugin.name || metadata.version != manifest.plugin.version {
            return Err(LlaError::Plugin(
                "Plugin name or version changed during installation".into(),
            ));
        }
        crate::plugin::install::recover(&self.plugins_dir)?;
        self.ensure_wasm_permissions(manifest, progress)?;
        crate::plugin::install::switch(&self.plugins_dir, manifest, Some(stage), || {
            if manifest.plugin.runtime == PluginRuntime::WasmComponent {
                // Persist the current scope even after a reduction. A later
                // expansion must be approved again.
                use crate::plugin::grants::GrantStore;
                let path = GrantStore::path(&self.plugins_dir);
                let mut grants = GrantStore::load(&path).map_err(LlaError::Plugin)?;
                grants.record(manifest);
                grants.save(&path).map_err(LlaError::Plugin)?;
            }
            self.update_plugin_metadata(&manifest.plugin.name, metadata)
        })
    }

    #[cfg(not(feature = "dynamic-plugins"))]
    fn activate(
        &self,
        _manifest: &PluginManifest,
        _stage: &Path,
        _metadata: PluginMetadata,
        _progress: Option<&ProgressBar>,
    ) -> Result<()> {
        Err(LlaError::Plugin(
            crate::plugin::DYNAMIC_PLUGINS_UNAVAILABLE.into(),
        ))
    }

    #[cfg(feature = "dynamic-plugins")]
    pub fn remove_plugin(&self, name: &str, config: &crate::config::Config) -> Result<()> {
        use crate::plugin::grants::GrantStore;
        crate::plugin::install::recover(&self.plugins_dir)?;
        if !self.load_metadata_store()?.plugins.contains_key(name) {
            return Err(LlaError::Plugin(format!("'{name}' is not managed in {}. Remove system packages through their package manager.",self.plugins_dir.display())));
        }
        let manifest =
            crate::plugin::catalog::inspect(std::slice::from_ref(&self.plugins_dir), name)?;
        crate::plugin::install::switch(&self.plugins_dir, &manifest, None, || {
            let mut store = self.load_metadata_store()?;
            store.plugins.remove(name);
            self.save_metadata_store(&store)?;
            let grants_path = GrantStore::path(&self.plugins_dir);
            let mut grants = GrantStore::load(&grants_path).map_err(LlaError::Plugin)?;
            if grants.plugins.remove(&manifest.plugin.id).is_some() {
                grants.save(&grants_path).map_err(LlaError::Plugin)?;
            }
            Ok(())
        })?;
        println!("Removed {name}. Plugin settings and user data were retained.");
        if config
            .enabled_plugins
            .iter()
            .any(|n| config.resolve_plugin_alias(n) == name)
        {
            eprintln!(
                "'{name}' is still enabled in your configuration. Remove it from enabled_plugins."
            );
        }
        for (shortcut, command) in &config.shortcuts {
            if config.resolve_plugin_alias(&command.plugin_name) == name {
                eprintln!("Shortcut '{shortcut}' references '{name}'. Use 'lla shortcut remove {shortcut}' to remove it.");
            }
        }
        for (alias, target) in &config.plugin_aliases {
            if target == name {
                eprintln!("Alias '{alias}' references '{name}'. Remove it from plugin_aliases if no longer needed.");
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "dynamic-plugins"))]
    pub fn remove_plugin(&self, _name: &str, _config: &crate::config::Config) -> Result<()> {
        Err(LlaError::Plugin(
            crate::plugin::DYNAMIC_PLUGINS_UNAVAILABLE.into(),
        ))
    }

    fn select_plugins(&self, plugin_dirs: &[PathBuf]) -> Result<Vec<PathBuf>> {
        if let Some(chosen) = self
            .selection
            .choose(plugin_dirs, |p| Self::source_name(p))?
        {
            return Ok(chosen);
        }

        let ui = self.ui();

        let plugins_info: Vec<(String, String)> = plugin_dirs
            .iter()
            .map(|p| {
                let name = Self::source_name(p);
                let version = self
                    .get_plugin_version(p)
                    .unwrap_or_else(|_| "unknown".to_string());
                (name, version)
            })
            .collect();

        if plugins_info.is_empty() {
            return Err(LlaError::Plugin("No plugins found".to_string()));
        }

        let max_name_width = plugins_info.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
        let max_ver_width = plugins_info
            .iter()
            .map(|(_, v)| v.len() + 1)
            .max()
            .unwrap_or(0);

        ui.section("Select Plugins");

        let theme = LlaDialoguerTheme::default();
        let plugin_names: Vec<String> = plugins_info
            .iter()
            .map(|(name, version)| {
                let padded_name = format!("{:<width$}", name, width = max_name_width);
                let padded_ver = format!("v{:<width$}", version, width = max_ver_width - 1);
                format!(
                    "{}  {}",
                    ui.accent_text(&padded_name),
                    ui.muted_text(&padded_ver),
                )
            })
            .collect();

        let selections = MultiSelect::with_theme(&theme)
            .with_prompt("Select plugins to install")
            .items(&plugin_names)
            .defaults(&vec![false; plugin_names.len()])
            .interact_on(&Term::stderr())?;

        if selections.is_empty() {
            return Err(LlaError::Plugin("No plugins selected".to_string()));
        }

        Ok(selections
            .into_iter()
            .map(|i| plugin_dirs[i].clone())
            .collect())
    }

    pub fn install_from_prebuilt(&self) -> Result<()> {
        self.install_prebuilt_selection(&self.selection)
    }

    fn install_prebuilt_selection(&self, selection: &InstallSelection) -> Result<()> {
        selection.check_terminal()?;
        let ui = self.ui();
        ui.banner("Prebuilt Plugin Installation");

        let host = HostTarget::detect()?;
        let agent = Self::github_agent();
        let release = Self::fetch_release(&ReleaseRequest::plugins(env!("CARGO_PKG_VERSION")))?;

        let asset_candidates = host.asset_candidates();
        let asset = release
            .assets
            .iter()
            .find(|asset| {
                asset_candidates
                    .iter()
                    .any(|candidate| candidate == &asset.name)
            })
            .cloned()
            .ok_or_else(|| {
                LlaError::Plugin(format!(
                    "No prebuilt plugins available for {}-{}",
                    host.os_label, host.arch_label
                ))
            })?;

        let checksum = Self::fetch_asset_checksum(&agent, &release, &asset.name)?;

        let mut detail_lines = vec![
            format!(
                "  {}  {}  {}",
                ui.muted_text("Release "),
                ui.muted_text("│"),
                ui.highlight_text(&release.tag_name)
            ),
            format!(
                "  {}  {}  {}",
                ui.muted_text("Asset   "),
                ui.muted_text("│"),
                ui.highlight_text(&asset.name)
            ),
        ];
        detail_lines.push(format!(
            "  {}  {}  {}",
            ui.muted_text("Checksum"),
            ui.muted_text("│"),
            ui.muted_text(&checksum)
        ));
        let detail_box = BoxComponent::new(detail_lines.join("\n"))
            .style(BoxStyle::Rounded)
            .title(ui.accent_text("Release"))
            .padding(1)
            .render();
        ui.write_stdout(detail_box);

        let temp_dir = tempfile::tempdir()?;
        let archive_path = temp_dir.path().join(&asset.name);
        let extracted_dir = temp_dir.path().join("plugins");

        self.download_to_path(&agent, &asset.browser_download_url, &archive_path, &ui)?;

        let expected = checksum.as_str();
        let verify_message = ui.progress_message("Verifying", "checksum");
        let verify_pb = self.create_spinner(&verify_message);
        let actual = Self::calculate_sha256(&archive_path)?;
        if actual.eq_ignore_ascii_case(expected) {
            let verified_msg = ui.muted_text("Checksum verified");
            ui.complete_progress_standalone(&verify_pb, StatusKind::Success, verified_msg);
        } else {
            let mismatch = format!(
                "Checksum mismatch (expected {}, got {})",
                ui.muted_text(expected),
                ui.error_text(&actual)
            );
            ui.complete_progress_standalone(&verify_pb, StatusKind::Error, mismatch);
            return Err(LlaError::Plugin(format!(
                "Checksum verification failed: expected {}, got {}",
                expected, actual
            )));
        }

        let extract_message = ui.progress_message("Extracting", &asset.name);
        let extract_pb = self.create_spinner(&extract_message);
        Self::extract_archive(&archive_path, &extracted_dir)?;
        let extracted_msg = ui.muted_text("Archive extracted");
        ui.complete_progress_standalone(&extract_pb, StatusKind::Success, extracted_msg);

        // Show a short, single-line spinner while discovering plugins in the extracted archive
        let discover_pb =
            self.create_status_spinner(&ui.progress_message("Discovering", "plugins"));
        let plugin_paths =
            Self::collect_prebuilt_plugin_files(&extracted_dir, host.library_extension)?;
        ui.complete_progress(&discover_pb);

        if plugin_paths.is_empty() {
            return Err(LlaError::Plugin(
                "Archive did not contain any plugins".to_string(),
            ));
        }

        let plugin_count = plugin_paths.len();
        ui.print_status(
            StatusKind::Info,
            format!(
                "Found {} {}",
                plugin_count,
                if plugin_count == 1 {
                    "plugin binary"
                } else {
                    "plugin binaries"
                }
            ),
        );

        let mut plugins = Vec::new();
        let mut summary = InstallSummary::default();
        for path in plugin_paths {
            // Only the selected packages can affect a named installation.
            // A host without Wasmtime can still use the interactive native list.
            let dir = path.parent().expect("collected package file");
            let name = PluginManifest::from_path(&dir.join("plugin.toml"))
                .map(|m| m.plugin.name)
                .unwrap_or_else(|_| Self::get_display_name(dir));
            if let InstallSelection::Named(names) = selection {
                if !names.contains(&name) {
                    continue;
                }
            }
            match Self::load_prebuilt_plugin(&path) {
                Ok(plugin) => plugins.push(plugin),
                Err(err) if matches!(selection, InstallSelection::Interactive) => {
                    eprintln!("Skipping unavailable plugin '{name}': {err}");
                }
                Err(err) => summary.add_failure(name, err.to_string()),
            }
        }
        let selected_plugins = if let InstallSelection::Named(names) = selection {
            let mut selected = Vec::new();
            for name in names {
                if summary.failed.iter().any(|(n, _)| n == name)
                    || selected.iter().any(|p: &PrebuiltPlugin| p.name == *name)
                {
                    continue;
                }
                let one = InstallSelection::Named(vec![name.clone()]);
                match self.select_prebuilt_plugins(&plugins, &one) {
                    Ok(items) => selected.extend(items),
                    Err(error) => summary.add_failure(name.clone(), error.to_string()),
                }
            }
            selected
        } else {
            self.select_prebuilt_plugins(&plugins, selection)?
        };
        let selected_count = selected_plugins.len();
        ui.blank_line();
        ui.print_status(
            StatusKind::Info,
            format!(
                "Selected {} {}",
                selected_count,
                if selected_count == 1 {
                    "plugin"
                } else {
                    "plugins"
                }
            ),
        );

        for plugin in selected_plugins.into_iter() {
            let spinner = if self.no_progress {
                None
            } else {
                let initial = ui.progress_message("Installing", &plugin.name);
                Some(self.create_build_progress(&initial))
            };

            match self.install_prebuilt_plugin(
                &plugin,
                &release.tag_name,
                &asset.name,
                Some(checksum.as_str()),
                spinner.as_ref(),
            ) {
                Ok(_) => {
                    if let Some(ref pb) = spinner {
                        let msg = format!(
                            "Installed {}",
                            ui.name_with_version(&plugin.name, &plugin.version)
                        );
                        ui.complete_progress_standalone(pb, StatusKind::Success, msg);
                    } else {
                        ui.print_status(
                            StatusKind::Success,
                            format!(
                                "Installed {}",
                                ui.name_with_version(&plugin.name, &plugin.version)
                            ),
                        );
                    }
                    summary.add_success(plugin.name.clone(), plugin.version.clone());
                }
                Err(err) => {
                    let error_text = err.to_string();
                    if let Some(ref pb) = spinner {
                        let msg = format!(
                            "{} {}",
                            ui.highlight_text(&plugin.name),
                            ui.error_text("install failed")
                        );
                        ui.complete_progress_standalone(pb, StatusKind::Error, msg);
                    } else {
                        ui.print_status(
                            StatusKind::Error,
                            format!(
                                "{} {}",
                                ui.highlight_text(&plugin.name),
                                ui.error_text("install failed")
                            ),
                        );
                    }
                    summary.add_failure(plugin.name.clone(), error_text);
                }
            }
        }

        ui.blank_line();
        summary.display(&ui);

        if summary.failed.is_empty() {
            Ok(())
        } else {
            Err(LlaError::Plugin(format!(
                "{}/{} plugins failed to install",
                summary.failed.len(),
                summary.failed.len() + summary.successful.len()
            )))
        }
    }

    pub fn migrate_prebuilt(&self) -> Result<()> {
        fs::create_dir_all(&self.plugins_dir)?;
        let metadata_path = self.plugins_dir.join("metadata.toml");
        let grants_path = self.plugins_dir.join("plugin-grants.toml");
        let metadata_snapshot = fs::read(&metadata_path).ok();
        let grants_snapshot = fs::read(&grants_path).ok();
        let metadata = self.load_metadata_store()?;
        let official = metadata
            .plugins
            .iter()
            .filter_map(|(name, metadata)| {
                matches!(metadata.source, PluginSource::Prebuilt { .. }).then_some(name.as_str())
            })
            .collect::<std::collections::HashSet<_>>();
        let timestamp = jiff::ZonedDateTime::now()
            .strftime("%Y%m%d-%H%M%S")
            .to_string();
        let backup_dir = self.plugins_dir.join(".legacy").join(timestamp);
        let mut backups = Vec::<(PathBuf, PathBuf)>::new();
        let mut unmatched = Vec::new();

        let mut entries = fs::read_dir(&self.plugins_dir)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<std::io::Result<Vec<_>>>()?;
        entries.sort();
        let original_paths = entries
            .iter()
            .cloned()
            .collect::<std::collections::HashSet<_>>();
        for path in entries {
            let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if matches!(
                file_name,
                "metadata.toml" | "plugin-grants.toml" | ".legacy"
            ) {
                continue;
            }
            let candidate = if path.is_dir() {
                file_name.to_string()
            } else {
                path.file_stem()
                    .and_then(|name| name.to_str())
                    .map(|name| name.strip_prefix("lib").unwrap_or(name).to_string())
                    .unwrap_or_default()
            };
            if official.contains(candidate.as_str()) {
                fs::create_dir_all(&backup_dir)?;
                let destination = backup_dir.join(file_name);
                fs::rename(&path, &destination)?;
                backups.push((path, destination));
            } else {
                unmatched.push(candidate);
            }
        }

        let names = official.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        if names.is_empty() {
            return Err(LlaError::Plugin("No official plugins to migrate".into()));
        }
        match self.install_prebuilt_selection(&InstallSelection::Named(names)) {
            Ok(()) => {
                println!(
                    "Migrated {} official plugin artifact(s); legacy files are preserved in {}",
                    backups.len(),
                    backup_dir.display()
                );
                unmatched.sort();
                unmatched.dedup();
                if !unmatched.is_empty() {
                    println!(
                        "Unmatched third-party plugins left untouched: {}",
                        unmatched.join(", ")
                    );
                }
                Ok(())
            }
            Err(error) => {
                let failed_dir = backup_dir.join("failed-v3-install");
                for (original, backup) in backups.iter().rev() {
                    if original.exists() {
                        fs::create_dir_all(&failed_dir)?;
                        let name = original.file_name().unwrap();
                        fs::rename(original, failed_dir.join(name))?;
                    }
                    if backup.exists() {
                        fs::rename(backup, original)?;
                    }
                }
                for entry in fs::read_dir(&self.plugins_dir)? {
                    let path = entry?.path();
                    let name = path.file_name().and_then(|name| name.to_str());
                    if matches!(
                        name,
                        Some("metadata.toml" | "plugin-grants.toml" | ".legacy")
                    ) || original_paths.contains(&path)
                    {
                        continue;
                    }
                    fs::create_dir_all(&failed_dir)?;
                    let file_name = path.file_name().ok_or_else(|| {
                        LlaError::Plugin("partial migration artifact has no file name".to_string())
                    })?;
                    fs::rename(&path, failed_dir.join(file_name))?;
                }
                for (path, snapshot) in [
                    (&metadata_path, metadata_snapshot.as_deref()),
                    (&grants_path, grants_snapshot.as_deref()),
                ] {
                    if let Some(snapshot) = snapshot {
                        fs::write(path, snapshot)?;
                    } else if path.exists() {
                        fs::remove_file(path)?;
                    }
                }
                Err(LlaError::Plugin(format!(
                    "Plugin migration failed and legacy artifacts were restored: {error}"
                )))
            }
        }
    }

    pub fn install_from_git(&self, url: &str) -> Result<()> {
        let ui = self.ui();
        ui.banner("Git Installation");

        let repo_line = format!(
            "  {}  {}  {}",
            ui.muted_text("Repository"),
            ui.muted_text("│"),
            ui.highlight_text(url)
        );
        let repo_box = BoxComponent::new(repo_line)
            .style(BoxStyle::Rounded)
            .title(ui.accent_text("Source"))
            .padding(1)
            .render();
        ui.write_stdout(repo_box);

        let repo_name = url
            .split('/')
            .next_back()
            .ok_or_else(|| LlaError::Plugin(format!("Invalid GitHub URL: {}", url)))?
            .trim_end_matches(".git");

        let clone_message = ui.progress_message("Cloning", repo_name);
        let clone_pb = self.create_status_spinner(&clone_message);

        let temp_dir = tempfile::tempdir()?;
        let start_time = Instant::now();

        // Capture stderr for diagnostics; `output()` drains the pipe while
        // waiting, so a chatty clone cannot fill it and deadlock.
        let output = Command::new("git")
            .args(["clone", "--quiet", "--", url])
            .current_dir(&temp_dir)
            .stdin(std::process::Stdio::null())
            .output()?;
        let status = output.status;
        let elapsed = start_time.elapsed();

        if !status.success() {
            let message = format!(
                "{} {}",
                ui.highlight_text(repo_name),
                ui.error_text("Clone failed")
            );
            ui.complete_progress_standalone(&clone_pb, StatusKind::Error, message);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = stderr.trim();
            return Err(LlaError::Plugin(if detail.is_empty() {
                "Failed to clone repository".to_string()
            } else {
                format!("Failed to clone repository: {detail}")
            }));
        }

        let cloned_msg = format!(
            "Cloned {} {}",
            ui.highlight_text(repo_name),
            ui.muted_text(&format!("in {}", InstallerUi::format_duration(elapsed)))
        );
        ui.complete_progress_standalone(&clone_pb, StatusKind::Success, cloned_msg);

        self.install_plugins(&temp_dir.path().join(repo_name), Some((repo_name, url)))
    }

    pub fn install_from_directory(&self, dir: &str) -> Result<()> {
        let ui = self.ui();
        ui.banner("Local Installation");

        let dir_line = format!(
            "  {}  {}  {}",
            ui.muted_text("Directory"),
            ui.muted_text("│"),
            ui.highlight_text(dir)
        );
        let dir_box = BoxComponent::new(dir_line)
            .style(BoxStyle::Rounded)
            .title(ui.accent_text("Source"))
            .padding(1)
            .render();
        ui.write_stdout(dir_box);

        let source_dir = PathBuf::from(dir.trim_end_matches('/'))
            .canonicalize()
            .map_err(|_| LlaError::Plugin(format!("Directory not found: {}", dir)))?;

        if !source_dir.exists() || !source_dir.is_dir() {
            return Err(LlaError::Plugin(format!("Not a valid directory: {}", dir)));
        }

        self.install_plugins(&source_dir, None)
    }

    fn is_workspace_member(&self, plugin_dir: &Path, silent: bool) -> Result<Option<PathBuf>> {
        let mut current_dir = plugin_dir.to_path_buf();
        let plugin_name = Self::get_display_name(plugin_dir);
        let ui = self.ui();

        while let Some(parent) = current_dir.parent() {
            let workspace_cargo = parent.join("Cargo.toml");
            if workspace_cargo.exists() {
                if let Ok(contents) = fs::read_to_string(&workspace_cargo) {
                    if contents.contains("[workspace]") {
                        if let Ok(rel_path) = plugin_dir.strip_prefix(parent) {
                            let rel_path_str = rel_path.to_string_lossy();

                            if contents.contains(&format!("\"{}\"", rel_path_str))
                                || contents.contains(&format!("'{}'", rel_path_str))
                            {
                                if !silent {
                                    ui.print_status(
                                        StatusKind::Info,
                                        ui.muted_text("Workspace member detected"),
                                    );
                                    ui.print_status(
                                        StatusKind::Success,
                                        format!(
                                            "{} in {}",
                                            ui.highlight_text(&plugin_name),
                                            ui.muted_text(&parent.display().to_string())
                                        ),
                                    );
                                }
                                return Ok(Some(parent.to_path_buf()));
                            }
                            if contents.contains("members = [") {
                                let patterns = [
                                    format!(
                                        "\"{}/*\"",
                                        rel_path_str.split('/').next().unwrap_or("")
                                    ),
                                    format!("'{}/*'", rel_path_str.split('/').next().unwrap_or("")),
                                    format!(
                                        "\"{}/\"",
                                        rel_path_str.split('/').next().unwrap_or("")
                                    ),
                                    format!("'{}/", rel_path_str.split('/').next().unwrap_or("")),
                                ];

                                for pattern in patterns {
                                    if contents.contains(&pattern) {
                                        if !silent {
                                            ui.print_status(
                                                StatusKind::Info,
                                                ui.muted_text("Workspace member detected"),
                                            );
                                            ui.print_status(
                                                StatusKind::Success,
                                                format!(
                                                    "{} matches {}",
                                                    ui.highlight_text(&plugin_name),
                                                    ui.muted_text(&pattern)
                                                ),
                                            );
                                        }
                                        return Ok(Some(parent.to_path_buf()));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            current_dir = parent.to_path_buf();
        }
        if !silent {
            ui.print_status(
                StatusKind::Info,
                format!(
                    "{} will be built independently",
                    ui.highlight_text(&plugin_name)
                ),
            );
        }
        Ok(None)
    }

    fn source_name(path: &Path) -> String {
        #[cfg(feature = "dynamic-plugins")]
        if let Ok(manifest) = PluginManifest::from_path(&path.join("plugin.toml")) {
            return manifest.plugin.name;
        }
        Self::get_display_name(path)
    }

    fn get_display_name(path: &Path) -> String {
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string()
    }

    fn find_plugin_directories(&self, root_dir: &Path) -> Result<Vec<PathBuf>> {
        if root_dir.join("Cargo.toml").is_file() && root_dir.join("plugin.toml").is_file() {
            return Ok(vec![root_dir.to_path_buf()]);
        }
        let mut dirs = Vec::new();
        let plugins = root_dir.join("plugins");
        let root = if plugins.is_dir() {
            plugins.as_path()
        } else {
            root_dir
        };
        for entry in WalkDir::new(root)
            .follow_links(false)
            .max_depth(5)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !matches!(
                        e.file_name().to_str(),
                        Some("target" | ".git" | "node_modules")
                    )
            })
        {
            let entry =
                entry.map_err(|e| LlaError::Plugin(format!("Cannot list plugin sources: {e}")))?;
            let path = entry.path();
            if entry.file_type().is_dir()
                && path.join("Cargo.toml").is_file()
                && path.join("plugin.toml").is_file()
            {
                dirs.push(path.to_owned());
            }
        }
        dirs.sort();
        Ok(dirs)
    }

    fn build_and_install_plugin(
        &self,
        plugin_dir: &Path,
        pb: Option<&ProgressBar>,
        metadata: PluginMetadata,
    ) -> Result<()> {
        let manifest_source = plugin_dir.join("plugin.toml");
        let manifest = PluginManifest::from_path(&manifest_source).map_err(LlaError::Plugin)?;
        let wasm_component = manifest.plugin.runtime == PluginRuntime::WasmComponent;
        let plugin_name = manifest.plugin.name.clone();
        if plugin_name != metadata.name {
            return Err(LlaError::Plugin(format!(
                "Expected package '{}', found '{plugin_name}'",
                metadata.name
            )));
        }
        if wasm_component {
            crate::plugin::ensure_wasm_runtime_available(&plugin_name)?;
        } else {
            crate::plugin::catalog::ensure_native_runtime()?;
        }
        let package_name = self.get_plugin_package_name(plugin_dir)?;

        // Silent mode when using progress bars to avoid stdout interference
        let silent = pb.is_some();
        let workspace_info = self.is_workspace_member(plugin_dir, silent)?;
        let ui = self.ui();

        let (build_dir, mut build_args) = match workspace_info {
            Some(workspace_root) => {
                if let Some(pb) = pb {
                    let message = format!(
                        "{} {}",
                        ui.progress_message("Building", &plugin_name),
                        ui.muted_text("(workspace)")
                    );
                    pb.set_message(message);
                }
                (
                    workspace_root,
                    vec![
                        "build".to_string(),
                        "--release".to_string(),
                        "-p".to_string(),
                        package_name.clone(),
                    ],
                )
            }
            None => {
                if let Some(pb) = pb {
                    pb.set_message(ui.progress_message("Building", &plugin_name));
                }
                (
                    plugin_dir.to_path_buf(),
                    vec!["build".to_string(), "--release".to_string()],
                )
            }
        };
        if wasm_component {
            build_args.extend(["--target".to_string(), "wasm32-wasip2".to_string()]);
        }

        let start_time = Instant::now();
        let mut build_command = if wasm_component {
            let target_status = Command::new("rustup")
                .args(["target", "add", "wasm32-wasip2", "--toolchain", "stable"])
                .status()
                .map_err(|error| {
                    LlaError::Plugin(format!(
                        "rustup is required to build WASM component plugins: {error}"
                    ))
                })?;
            if !target_status.success() {
                return Err(LlaError::Plugin(
                    "failed to install the wasm32-wasip2 Rust target".to_string(),
                ));
            }
            let rustc = Command::new("rustup")
                .args(["which", "rustc", "--toolchain", "stable"])
                .output()
                .map_err(|error| {
                    LlaError::Plugin(format!("failed to locate rustup's stable rustc: {error}"))
                })?;
            if !rustc.status.success() {
                return Err(LlaError::Plugin(
                    "failed to locate rustup's stable rustc".to_string(),
                ));
            }
            let rustc = String::from_utf8(rustc.stdout)
                .map_err(|error| LlaError::Plugin(error.to_string()))?;
            let mut command = Command::new("rustup");
            command
                .args(["run", "stable", "cargo"])
                .env("RUSTC", rustc.trim());
            command
        } else {
            Command::new("cargo")
        };
        #[cfg(target_os = "macos")]
        if !wasm_component {
            // rustc's Mach-O stripping can produce malformed LINKEDIT string pools
            // for cdylibs. This matches the release packaging path.
            build_command.env("CARGO_PROFILE_RELEASE_STRIP", "none");
        }
        let mut child = build_command
            .args(&build_args)
            .current_dir(&build_dir)
            .stderr(std::process::Stdio::piped())
            .spawn()?;

        if let Some(pb) = pb {
            if let Some(stderr) = child.stderr.take() {
                let reader = std::io::BufReader::new(stderr);
                for line in reader.lines().map_while(std::result::Result::ok) {
                    if line.trim().starts_with("Compiling") {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 2 {
                            let package_info = parts[1..].join(" ");
                            pb.set_message(format!(
                                "{} {}",
                                ui.progress_message("Building", &plugin_name),
                                ui.muted_text(&format!("({})", package_info))
                            ));
                        }
                    } else if line.trim().starts_with("Finished") {
                        pb.set_message(ui.progress_message("Finalizing", &plugin_name));
                    }
                }
            }
        }

        let status = child.wait()?;
        let build_elapsed = start_time.elapsed();

        if !status.success() {
            if pb.is_none() {
                ui.print_status(
                    StatusKind::Error,
                    format!(
                        "{} {}",
                        ui.highlight_text(&plugin_name),
                        ui.error_text("Build failed")
                    ),
                );
            }
            return Err(LlaError::Plugin(format!(
                "Build failed for plugin '{}'",
                plugin_name
            )));
        }

        let target_dir = if wasm_component {
            build_dir
                .join("target")
                .join("wasm32-wasip2")
                .join("release")
        } else {
            build_dir.join("target").join("release")
        };
        if let Some(pb) = pb {
            pb.set_message(ui.progress_message("Installing", &plugin_name));
        }
        let entrypoint = if wasm_component {
            target_dir.join(&manifest.plugin.entrypoint)
        } else {
            target_dir.join(format!(
                "{}{}{}",
                std::env::consts::DLL_PREFIX,
                package_name.replace('-', "_"),
                std::env::consts::DLL_SUFFIX
            ))
        };
        if !entrypoint.is_file() {
            return Err(LlaError::Plugin(format!(
                "Missing build artifact {}",
                entrypoint.display()
            )));
        }
        let stage = tempfile::tempdir()?;
        fs::copy(&manifest_source, stage.path().join("plugin.toml"))?;
        fs::copy(
            &entrypoint,
            stage.path().join(entrypoint.file_name().unwrap()),
        )?;
        Self::write_package_checksums(stage.path())?;
        self.activate(&manifest, stage.path(), metadata, pb)?;

        // When progress bar is provided, leave it active for the caller to complete
        // with appropriate status. When no progress bar, print success directly.
        if pb.is_none() {
            ui.print_status(
                StatusKind::Success,
                format!(
                    "Built and installed {} {}",
                    ui.highlight_text(&plugin_name),
                    ui.muted_text(&format!(
                        "in {}",
                        InstallerUi::format_duration(build_elapsed)
                    ))
                ),
            );
        }
        Ok(())
    }

    fn install_plugins(&self, root_dir: &Path, repo_info: Option<(&str, &str)>) -> Result<()> {
        let plugin_dirs = self.find_plugin_directories(root_dir)?;
        if plugin_dirs.is_empty() {
            return Err(LlaError::Plugin(format!(
                "No plugins found in {:?}",
                root_dir
            )));
        }

        let selected_plugins = self.select_plugins(&plugin_dirs)?;
        let mut summary = InstallSummary::default();
        let total_plugins = selected_plugins.len();
        let ui = self.ui();

        ui.blank_line();
        ui.print_status(
            StatusKind::Info,
            format!(
                "Selected {} {}",
                total_plugins,
                if total_plugins == 1 {
                    "plugin"
                } else {
                    "plugins"
                }
            ),
        );

        for plugin_dir in &selected_plugins {
            let name = Self::source_name(plugin_dir);
            let version = self.get_plugin_version(plugin_dir)?;
            let metadata = if let Some((repo_name, url)) = repo_info {
                PluginMetadata::new(
                    name.clone(),
                    version.clone(),
                    PluginSource::Git { url: url.into() },
                    Some(repo_name.into()),
                )
            } else {
                PluginMetadata::new(
                    name.clone(),
                    version.clone(),
                    PluginSource::Local {
                        directory: plugin_dir.canonicalize()?.to_string_lossy().into_owned(),
                    },
                    None,
                )
            };
            let spinner = (!self.no_progress)
                .then(|| self.create_build_progress(&ui.progress_message("Building", &name)));
            let result = self.build_and_install_plugin(plugin_dir, spinner.as_ref(), metadata);
            if let Some(pb) = &spinner {
                ui.complete_progress(pb);
            }
            match result {
                Ok(()) => summary.add_success(name, version),
                Err(error) => summary.add_failure(name, error.to_string()),
            }
        }

        ui.blank_line();
        summary.display(&ui);

        if !summary.failed.is_empty() {
            Err(LlaError::Plugin(format!(
                "{}/{} plugins failed to install",
                summary.failed.len(),
                total_plugins
            )))
        } else {
            Ok(())
        }
    }

    fn update_source(&self, name: &str, metadata: &PluginMetadata) -> Result<String> {
        let temp;
        let plugin_dir = match &metadata.source {
            PluginSource::Git { url } => {
                temp = tempfile::tempdir()?;
                let output = Command::new("git")
                    .args(["clone", "--quiet", "--", url, "."])
                    .current_dir(&temp)
                    .stdin(std::process::Stdio::null())
                    .output()?;
                if !output.status.success() {
                    return Err(LlaError::Plugin("Failed to clone plugin repository".into()));
                }
                let dirs = self.find_plugin_directories(temp.path())?;
                InstallSelection::Named(vec![name.into()])
                    .choose(&dirs, |dir| Self::source_name(dir))?
                    .and_then(|mut found| found.pop())
                    .ok_or_else(|| {
                        LlaError::Plugin(format!("Plugin '{name}' not found in repository"))
                    })?
            }
            PluginSource::Local { directory } => PathBuf::from(directory),
            PluginSource::Prebuilt { .. } => {
                unreachable!("Prebuilt updates are grouped by archive")
            }
        };
        let mut updated = metadata.clone();
        updated.version = self.get_plugin_version(&plugin_dir)?;
        let version = updated.version.clone();
        self.build_and_install_plugin(&plugin_dir, None, updated)?;
        Ok(version)
    }

    pub fn update_plugins(&self, plugin_name: Option<&str>) -> Result<()> {
        #[cfg(feature = "dynamic-plugins")]
        crate::plugin::install::recover(&self.plugins_dir)?;
        let store = self.load_metadata_store()?;
        let mut plugins = store
            .plugins
            .iter()
            .filter(|(name, _)| plugin_name.is_none_or(|p| name.as_str() == p))
            .collect::<Vec<_>>();
        plugins.sort_by_key(|(name, _)| *name);
        if plugins.is_empty() {
            return Err(LlaError::Plugin(plugin_name.map_or_else(
                || "No plugins are currently installed".into(),
                |name| format!("Plugin '{name}' not found"),
            )));
        }
        let mut prebuilt = Vec::new();
        let mut failures = Vec::new();
        for (name, metadata) in plugins {
            if matches!(metadata.source, PluginSource::Prebuilt { .. }) {
                prebuilt.push(name.clone());
                continue;
            }
            match self.update_source(name, metadata) {
                Ok(version) => println!("{name}  v{} → v{version}", metadata.version),
                Err(error) => failures.push(format!("{name}: {error}")),
            }
        }
        if !prebuilt.is_empty() {
            if let Err(error) = self.install_prebuilt_selection(&InstallSelection::Named(prebuilt))
            {
                failures.push(format!("Prebuilt update: {error}"));
            }
        }
        if !failures.is_empty() {
            return Err(LlaError::Plugin(failures.join("\n")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_checksum_manifest, CliBinaryTarget, PluginInstaller};
    use std::fs;
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn plugin_zip(root: &Path, populate: impl FnOnce(&mut ZipWriter<fs::File>)) -> PathBuf {
        let path = root.join("plugins.zip");
        let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
        populate(&mut zip);
        zip.finish().unwrap();
        path
    }

    #[test]
    fn plugin_zip_extracts_nested_files_without_overwriting_existing_files() {
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("extracted");
        let manifest = b"schema_version = 3\n";
        let component = b"\0asm\x0d\0\x01\0";
        let archive = plugin_zip(root.path(), |zip| {
            let options =
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("demo/plugin.toml", options).unwrap();
            zip.write_all(manifest).unwrap();
            zip.start_file("demo/demo.wasm", options).unwrap();
            zip.write_all(component).unwrap();
        });
        PluginInstaller::extract_archive(&archive, &out).unwrap();
        let path = out.join("demo/plugin.toml");
        assert_eq!(fs::read(&path).unwrap(), manifest);
        assert_eq!(fs::read(out.join("demo/demo.wasm")).unwrap(), component);

        fs::write(&path, b"keep").unwrap();
        assert!(PluginInstaller::extract_archive(&archive, &out).is_err());
        assert_eq!(fs::read(path).unwrap(), b"keep");
    }

    #[test]
    fn plugin_zip_rejects_paths_outside_destination() {
        let root = tempfile::tempdir().unwrap();
        let archive = plugin_zip(root.path(), |zip| {
            zip.start_file("../outside.txt", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"outside").unwrap();
        });
        let out = root.path().join("extracted");
        let error = PluginInstaller::extract_archive(&archive, &out).unwrap_err();
        assert!(error.to_string().contains("Invalid plugin archive path"));
        assert!(!root.path().join("outside.txt").exists());
        assert_eq!(fs::read_dir(out).unwrap().count(), 0);
    }

    #[test]
    fn plugin_zip_rejects_symlink_entries() {
        let root = tempfile::tempdir().unwrap();
        let archive = plugin_zip(root.path(), |zip| {
            zip.add_symlink("demo/link", "plugin.toml", SimpleFileOptions::default())
                .unwrap();
        });
        let out = root.path().join("extracted");
        let error = PluginInstaller::extract_archive(&archive, &out).unwrap_err();
        assert!(error.to_string().contains("Unexpected symlink"));
        assert!(fs::symlink_metadata(out.join("demo/link")).is_err());
    }

    #[cfg(feature = "dynamic-plugins")]
    #[test]
    fn named_prebuilt_update_keeps_other_packages_and_previous_version_on_error() {
        use super::{ColorState, InstallSelection, PluginSource};
        let root = tempfile::tempdir().unwrap();
        let installer = PluginInstaller {
            plugins_dir: root.path().join("plugins"),
            color_state: ColorState { no_color: true },
            selection: InstallSelection::Named(vec!["demo".into()]),
            no_progress: true,
        };
        let stage = |name: &str, version: &str| {
            let dir = root.path().join(format!("{name}-{version}"));
            fs::create_dir(&dir).unwrap();
            let binary = dir.join(format!("{name}.so"));
            fs::write(&binary, version).unwrap();
            fs::write(
                dir.join("plugin.toml"),
                format!(
                    r#"schema_version = 3
[plugin]
id = "dev.lla.{name}"
name = "{name}"
runtime = "native"
entrypoint = "{name}.so"
version = "{version}"
api_min = 3
api_max = 3"#
                ),
            )
            .unwrap();
            PluginInstaller::write_package_checksums(&dir).unwrap();
            PluginInstaller::load_prebuilt_plugin(&binary).unwrap()
        };
        let choices = [stage("other", "1"), stage("demo", "1")];
        let selected = installer
            .select_prebuilt_plugins(&choices, &installer.selection)
            .unwrap();
        assert_eq!(selected.len(), 1);
        installer
            .install_prebuilt_plugin(&selected[0], "v1", "bundle.zip", None, None)
            .unwrap();
        let updated = stage("demo", "2");
        installer
            .install_prebuilt_plugin(&updated, "v2", "bundle.zip", None, None)
            .unwrap();
        let store = installer.load_metadata_store().unwrap();
        assert_eq!(store.plugins.len(), 1);
        assert_eq!(store.plugins["demo"].version, "2");
        assert!(
            matches!(&store.plugins["demo"].source, PluginSource::Prebuilt{release_tag,..} if release_tag=="v2")
        );
        assert!(!installer.plugins_dir.join("other").exists());
        let bad = stage("demo", "3");
        fs::write(&bad.path, "bad archive").unwrap();
        assert!(installer
            .install_prebuilt_plugin(&bad, "v3", "bundle.zip", None, None)
            .is_err());
        assert_eq!(
            fs::read_to_string(installer.plugins_dir.join("demo/demo.so")).unwrap(),
            "2"
        );
        assert_eq!(
            installer.load_metadata_store().unwrap().plugins["demo"].version,
            "2"
        );
    }

    #[test]
    fn checksum_manifest_requires_exact_filename() {
        let hash = "a".repeat(64);
        let other = "b".repeat(64);
        let manifest = format!(
            "{other}  evil-lla-macos-arm64\n{hash} *lla-macos-arm64\nsha256:{other}  lla-macos-arm64.zip\n"
        );
        assert_eq!(
            parse_checksum_manifest(&manifest, "lla-macos-arm64"),
            Some(hash.clone())
        );
        assert_eq!(
            parse_checksum_manifest(&manifest, "lla-macos-arm64.zip"),
            Some(other.clone())
        );
        assert_eq!(parse_checksum_manifest(&manifest, "arm64"), None);
        assert_eq!(parse_checksum_manifest("nothex  lla", "lla"), None);
        assert_eq!(
            parse_checksum_manifest(&format!("{hash}  lla\n{other} *lla"), "lla"),
            None
        );
        assert_eq!(
            parse_checksum_manifest(&format!("other:{hash}  lla"), "lla"),
            None
        );
    }

    #[test]
    fn cli_asset_names_distinguish_gnu_and_musl() {
        let gnu = CliBinaryTarget::for_platform("linux", "aarch64", false).unwrap();
        let musl = CliBinaryTarget::for_platform("linux", "aarch64", true).unwrap();
        let musl_amd64 = CliBinaryTarget::for_platform("linux", "x86_64", true).unwrap();

        assert_eq!(gnu.asset_name(), "lla-linux-arm64");
        assert_eq!(musl.asset_name(), "lla-linux-arm64-musl");
        assert_eq!(musl_amd64.asset_name(), "lla-linux-amd64-musl");
        assert_eq!(musl.human_label(), "Linux musl (arm64)");
    }

    #[test]
    fn cli_asset_names_preserve_macos_i686_gnu_netbsd_and_windows() {
        let macos = CliBinaryTarget::for_platform("macos", "aarch64", false).unwrap();
        let i686 = CliBinaryTarget::for_platform("linux", "i686", false).unwrap();
        let netbsd = CliBinaryTarget::for_platform("netbsd", "x86_64", false).unwrap();
        let windows_amd64 = CliBinaryTarget::for_platform("windows", "x86_64", false).unwrap();
        let windows_arm64 = CliBinaryTarget::for_platform("windows", "aarch64", false).unwrap();

        assert_eq!(macos.asset_name(), "lla-macos-arm64");
        assert_eq!(i686.asset_name(), "lla-linux-i686");
        assert_eq!(netbsd.asset_name(), "lla-netbsd-amd64");
        assert_eq!(windows_amd64.asset_name(), "lla-windows-amd64.exe");
        assert_eq!(windows_arm64.asset_name(), "lla-windows-arm64.exe");
        assert_eq!(netbsd.human_label(), "NetBSD (amd64)");
        assert_eq!(windows_arm64.human_label(), "Windows (arm64)");
    }

    #[test]
    fn netbsd_plugin_install_explains_source_fallback() {
        let error = super::HostTarget::for_platform("netbsd", "x86_64")
            .unwrap_err()
            .to_string();
        assert!(error.contains("Unsupported platform for prebuilt plugins: netbsd-x86_64"));
        assert!(error.contains("lla install --dir"));
        assert!(error.contains("lla install --git"));
    }

    #[test]
    fn prebuilt_windows_plugins_use_zip_archives() {
        let amd64 = super::HostTarget {
            os_label: "windows",
            arch_label: "amd64",
            library_extension: "dll",
        };
        assert_eq!(amd64.asset_candidates(), vec!["plugins-windows-amd64.zip"]);
    }

    #[test]
    fn static_musl_upgrade_rejects_i686() {
        let error = CliBinaryTarget::for_platform("linux", "i686", true).unwrap_err();
        assert!(error.to_string().contains("static musl CLI upgrades"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_self_replace_helper() {
        let Ok(source) = std::env::var("LLA_TEST_SELF_REPLACE_SOURCE") else {
            return;
        };
        self_replace::self_replace(source).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_self_replace_updates_a_running_temporary_copy() {
        use std::fs::OpenOptions;
        use std::process::Command;

        const MARKER: &[u8] = b"lla-self-replace-test-marker";
        let directory = tempfile::tempdir().unwrap();
        let current = std::env::current_exe().unwrap();
        let installed = directory.path().join("lla-upgrade-test.exe");
        let replacement = directory.path().join("replacement.exe");
        fs::copy(&current, &installed).unwrap();
        fs::copy(&current, &replacement).unwrap();
        OpenOptions::new()
            .append(true)
            .open(&replacement)
            .unwrap()
            .write_all(MARKER)
            .unwrap();

        let status = Command::new(&installed)
            .args([
                "--exact",
                "installer::tests::windows_self_replace_helper",
                "--nocapture",
            ])
            .env("LLA_TEST_SELF_REPLACE_SOURCE", &replacement)
            .status()
            .unwrap();
        assert!(status.success());

        let installed_bytes = fs::read(&installed).unwrap();
        assert!(installed_bytes.ends_with(MARKER));
    }

    #[test]
    fn cli_checksum_calculation_remains_available_without_plugins() {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(b"abc").unwrap();

        assert_eq!(
            PluginInstaller::calculate_sha256(file.path()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    #[cfg(feature = "dynamic-plugins")]
    fn v3_package_checksums_detect_tampering() {
        let root = tempfile::tempdir().unwrap();
        let entrypoint = root.path().join("libexample.so");
        fs::write(&entrypoint, b"plugin").unwrap();
        let checksum = PluginInstaller::calculate_sha256(&entrypoint).unwrap();
        fs::write(
            root.path().join("checksums.toml"),
            format!("[files]\n\"libexample.so\" = \"{}\"\n", checksum),
        )
        .unwrap();

        PluginInstaller::verify_plugin_package(&entrypoint).unwrap();
        fs::write(&entrypoint, b"tampered").unwrap();
        assert!(PluginInstaller::verify_plugin_package(&entrypoint).is_err());
    }

    #[test]
    #[cfg(feature = "dynamic-plugins")]
    fn source_packages_receive_checksum_inventories() {
        let root = tempfile::tempdir().unwrap();
        fs::write(
            root.path().join("plugin.toml"),
            b"[plugin]\nentrypoint = \"example\"\n",
        )
        .unwrap();
        let entrypoint_name = format!(
            "{}example{}",
            std::env::consts::DLL_PREFIX,
            std::env::consts::DLL_SUFFIX
        );
        let entrypoint = root.path().join(&entrypoint_name);
        fs::write(&entrypoint, b"plugin").unwrap();
        fs::write(root.path().join("config.toml"), b"first_run = false").unwrap();
        fs::write(root.path().join("cache.toml"), b"entries = []").unwrap();

        PluginInstaller::write_package_checksums(root.path()).unwrap();

        let inventory = fs::read_to_string(root.path().join("checksums.toml")).unwrap();
        let inventory: toml::Value = toml::from_str(&inventory).unwrap();
        let files = inventory
            .get("files")
            .and_then(toml::Value::as_table)
            .unwrap();
        assert_eq!(files.len(), 2);
        assert!(files.contains_key("plugin.toml"));
        assert!(files.contains_key(&entrypoint_name));
        assert!(!files.contains_key("config.toml"));
        assert!(!files.contains_key("cache.toml"));

        fs::write(root.path().join("config.toml"), b"first_run = true").unwrap();
        fs::write(root.path().join("cache.toml"), b"entries = [1]").unwrap();
        assert_eq!(
            PluginInstaller::verify_plugin_package(&entrypoint).unwrap(),
            ()
        );
    }

    #[test]
    #[cfg(feature = "dynamic-plugins")]
    fn prebuilt_v3_packages_require_checksum_inventories() {
        let root = tempfile::tempdir().unwrap();
        let entrypoint = root.path().join("libexample.so");
        fs::write(&entrypoint, b"plugin").unwrap();

        assert!(PluginInstaller::verify_plugin_package(&entrypoint).is_err());
    }

    #[test]
    #[cfg(all(feature = "dynamic-plugins", not(feature = "wasm-plugins")))]
    fn prebuilt_wasm_packages_report_when_runtime_support_is_disabled() {
        let root = tempfile::tempdir().unwrap();
        let entrypoint = root.path().join("example.wasm");
        let manifest = root.path().join("plugin.toml");
        fs::write(&entrypoint, b"component").unwrap();
        fs::write(
            &manifest,
            r#"schema_version = 3

[plugin]
id = "dev.lla.example"
name = "example"
version = "1.0.0"
api_min = 3
api_max = 3
runtime = "wasm-component"
entrypoint = "example.wasm"

[capabilities]
decorates_entries = true
formats = ["default"]
"#,
        )
        .unwrap();
        let entrypoint_hash = PluginInstaller::calculate_sha256(&entrypoint).unwrap();
        let manifest_hash = PluginInstaller::calculate_sha256(&manifest).unwrap();
        fs::write(
            root.path().join("checksums.toml"),
            format!(
                "[files]\n\"example.wasm\" = \"{entrypoint_hash}\"\n\"plugin.toml\" = \"{manifest_hash}\"\n"
            ),
        )
        .unwrap();

        let error = PluginInstaller::load_prebuilt_plugin(&entrypoint).unwrap_err();
        assert!(error.to_string().contains("--features wasm-plugins"));
    }
}
