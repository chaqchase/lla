use crate::config::{validate_long_date_format, Config, ShortcutCommand};
use crate::error::{LlaError, Result};
use crate::filter::{parse_size_range, parse_time_range, NumericRange, TimeRange};
use crate::theme::report;
use clap::{App, Arg, ArgGroup, ArgMatches, SubCommand, ValueHint};
use clap_complete::Shell;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::SystemTime;

pub struct Args {
    pub changed: bool,
    pub watch: bool,
    pub explore: bool,
    pub strict: bool,
    pub print0: bool,
    pub since: Option<String>,
    pub where_filters: Vec<String>,
    pub explicit_depth: Option<usize>,
    /// The path currently being listed. When several paths are given, the
    /// listing loop sets this to each entry of `directories` in turn.
    pub directory: String,
    pub directories: Vec<String>,
    pub depth: Option<usize>,
    pub long_format: bool,
    pub tree_format: bool,
    pub table_format: bool,
    pub grid_format: bool,
    pub grid_ignore: bool,
    pub sizemap_format: bool,
    pub timeline_format: bool,
    pub git_format: bool,
    pub fuzzy_format: bool,
    /// What the finder starts out listing.
    pub fuzzy_mode: crate::lister::SearchMode,
    pub recursive_format: bool,
    pub show_icons: bool,
    pub hyperlinks: bool,
    /// None leaves terminal and environment detection to the colored crate.
    pub color_override: Option<bool>,
    pub sort_by: String,
    pub sort_reverse: bool,
    pub sort_dirs_first: bool,
    pub sort_case_sensitive: bool,
    pub sort_natural: bool,
    pub filter: Option<String>,
    pub size_filter: Option<NumericRange>,
    pub modified_filter: Option<TimeRange>,
    pub created_filter: Option<TimeRange>,
    pub case_sensitive: bool,
    pub refine_filters: Vec<String>,
    pub enable_plugin: Vec<String>,
    pub disable_plugin: Vec<String>,
    pub plugins_dir: PathBuf,
    pub include_dirs: bool,
    pub dirs_only: bool,
    pub files_only: bool,
    pub symlinks_only: bool,
    pub show_symlinks: bool,
    pub no_dirs: bool,
    pub no_files: bool,
    pub no_symlinks: bool,
    pub dereference_symlinks: bool,
    pub show_symlink_target: bool,
    pub no_dotfiles: bool,
    pub dotfiles_only: bool,
    pub respect_gitignore: bool,
    pub permission_format: String,
    pub hide_group: bool,
    pub relative_dates: bool,
    pub date_format: String,
    pub show_inode: bool,
    pub show_hard_links: bool,
    pub show_allocated_size: bool,
    pub show_xattrs: bool,
    pub show_context: bool,
    pub show_mounts: bool,
    pub output_mode: OutputMode,
    pub command: Option<Command>,
    pub search: Option<String>,
    pub search_context: usize,
    pub search_pipelines: Vec<SearchPipelineSpec>,
}

#[derive(Clone, Debug)]
pub struct SearchPipelineSpec {
    pub plugin: String,
    pub action: String,
    pub args: Vec<String>,
}

pub enum Command {
    Project(String, bool),
    Doctor(bool),
    Snapshot(super::snapshot::Action),
    PrintLicense,
    Install(InstallSource, InstallSelection),
    ListPlugins,
    Use,
    Diff(DiffCommand),
    InitConfig { defaults_only: bool },
    Config(Option<ConfigAction>),
    PluginAction(String, String, Vec<String>),
    PluginRun(String, String, PluginOutputFormat, Vec<String>),
    PluginMigratePrebuilt,
    PluginDoctor,
    PluginInfo(String),
    PluginPermissions(String),
    PluginSearch(String),
    PluginFields,
    PluginRemove(String),
    Update(Option<String>),
    Clean,
    Shortcut(ShortcutAction),
    Jump(JumpAction),
    Scan(crate::scan::ScanOptions),
    GenerateCompletion(Shell, Option<String>, Option<String>),
    ShellInit(String),
    Theme,
    ThemePull,
    ThemeInstall(String),
    ThemePreview(String),
    Upgrade(UpgradeCommand),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluginOutputFormat {
    Human,
    Json,
    Ndjson,
    Csv,
}

impl PluginOutputFormat {
    fn parse(value: &str) -> Self {
        match value {
            "json" => Self::Json,
            "ndjson" => Self::Ndjson,
            "csv" => Self::Csv,
            _ => Self::Human,
        }
    }
}

pub enum InstallSource {
    Prebuilt,
    GitHub(String),
    LocalDir(String),
}

#[derive(Clone, Default)]
pub enum InstallSelection {
    #[default]
    Interactive,
    Named(Vec<String>),
    All,
}

#[derive(Clone)]
pub struct UpgradeCommand {
    pub release: crate::installer::ReleaseRequest,
    pub install_path: Option<PathBuf>,
}

pub enum ShortcutAction {
    Add(String, ShortcutCommand),
    Remove(String),
    List,
    Create,
    Export(Option<String>),
    Import(String, bool),
    Run(String, Vec<String>),
}

#[derive(Clone)]
pub struct DiffCommand {
    pub exact: bool,
    pub left: String,
    pub target: DiffTarget,
}

#[derive(Clone)]
pub enum DiffTarget {
    Directory(String),
    Git { reference: String },
}

#[derive(Clone, Debug)]
pub enum JumpAction {
    Query(String),
    Prompt,
    Add(String),
    Remove(String),
    List,
    ClearHistory,
    Setup(Option<String>),
}

#[derive(Clone)]
pub enum ConfigAction {
    View,
    Set(String, String),
    ShowEffective,
    DiffDefault,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputMode {
    Human,
    Json { pretty: bool },
    Ndjson,
    Csv,
}

impl Args {
    fn build_cli(config: &Config) -> App<'_> {
        App::new(env!("CARGO_PKG_NAME"))
            .version(env!("CARGO_PKG_VERSION"))
            .author(env!("CARGO_PKG_AUTHORS"))
            .about(env!("CARGO_PKG_DESCRIPTION"))
            .arg(
                Arg::with_name("license")
                    .long("license")
                    .exclusive(true)
                    .help("Print the MIT license"),
            )
            .arg(
                Arg::with_name("directory")
                    .help("The directories or files to list")
                    .index(1)
                    .multiple_values(true)
                    .value_hint(ValueHint::AnyPath)
                    .default_value("."),
            )
            .subcommand(
                SubCommand::with_name("diff").arg(Arg::new("exact").long("exact").help("Compare contents of equal-sized files"))
                    .about("Compare two directories or a directory against a git reference")
                    .arg(
                        Arg::with_name("left")
                            .help("Base directory to compare")
                            .required(true)
                            .index(1),
                    )
                    .arg(
                        Arg::with_name("right")
                            .help("Directory to compare against")
                            .index(2),
                    )
                    .arg(
                        Arg::with_name("git")
                            .long("git")
                            .help("Compare the directory against a git reference instead of another directory"),
                    )
                    .arg(
                        Arg::with_name("git-ref")
                            .long("git-ref")
                            .takes_value(true)
                            .requires("git")
                            .help("Git reference to compare against (default: HEAD)"),
                    ),
            )
            .subcommand(
                SubCommand::with_name("jump").arg(Arg::new("query").index(1).help("Filter bookmarks and history").conflicts_with_all(&["setup","list","add","remove","clear-history"]))
                    .about("Jump to a bookmarked or recent directory")
                    .arg(
                        Arg::with_name("add")
                            .long("add")
                            .takes_value(true)
                            .help("Add a directory to bookmarks"),
                    )
                    .arg(
                        Arg::with_name("remove")
                            .long("remove")
                            .takes_value(true)
                            .help("Remove a directory from bookmarks"),
                    )
                    .arg(
                        Arg::with_name("list")
                            .long("list")
                            .help("List bookmarks and history"),
                    )
                    .arg(
                        Arg::with_name("clear-history")
                            .long("clear-history")
                            .help("Clear directory history"),
                    )
                    .arg(
                        Arg::with_name("setup")
                            .long("setup")
                            .help("Setup shell integration for seamless directory jumping"),
                    )
                    .arg(
                        Arg::with_name("shell")
                            .long("shell")
                            .takes_value(true)
                            .possible_values(["bash", "zsh", "fish"])
                            .help("Override shell detection for setup (bash|zsh|fish)"),
                    ),
            )
            .subcommand(crate::scan::command())
            .subcommand(super::snapshot::command())
            .subcommand(SubCommand::with_name("project").about("Summarize dependencies, toolchains, Git and storage")
             .arg(Arg::new("path").default_value(".")).arg(Arg::new("json").long("json").help("Show project data as JSON")))
            .subcommand(SubCommand::with_name("doctor").about("Inspect setup and dependencies without changing settings")
             .arg(Arg::new("json").long("json").help("Print diagnostic records as JSON")))
            .arg(Arg::new("changed").long("changed").help("Select Git changes, including untracked files"))
            .arg(Arg::new("since").long("since").takes_value(true).requires("changed").help("Compare changes against a Git reference"))
            .arg(Arg::new("explore").long("explore").conflicts_with_all(&["changed","search","fuzzy","fuzzy-dirs","fuzzy-contents","watch","machine_output"]).help("Browse folders, preview and manage files interactively"))
            .arg(Arg::new("watch").long("watch").conflicts_with_all(&["search","search-pipe","fuzzy","fuzzy-dirs","fuzzy-contents","csv","json","print0"]).help("Refresh listings on changes, or stream --ndjson events"))
            .arg(Arg::new("strict").long("strict").help("Fail on incomplete traversal, including safety limits"))
            .arg(Arg::new("print0").long("print0").conflicts_with("search").help("Write selected paths separated by NUL"))
            .arg(Arg::new("where").long("where").value_name("EXPR").takes_value(true).multiple_occurrences(true).help("Filter by a plugin field, e.g. 'change_risk_score >= 70'"))
            .arg(Arg::new("builtin").long("builtin").help("Use a built-in command instead of a shortcut"))
            .arg(
                Arg::with_name("json")
                    .long("json")
                    .help("List as one JSON array. With --search, stream ripgrep events"),
            )
            .arg(
                Arg::with_name("ndjson")
                    .long("ndjson")
                    .help("Output newline-delimited JSON (one object per line)"),
            )
            .arg(
                Arg::with_name("csv")
                    .long("csv")
                    .help("Output CSV with header row"),
            )
            .arg(
                Arg::with_name("pretty")
                    .long("pretty")
                    .help("Pretty print JSON (only applies to --json)"),
            )
            .group(
                ArgGroup::new("machine_output")
                    .args(&["json", "ndjson", "csv","print0"]) // mutually exclusive
                    .multiple(false),
            )
            .arg(
                Arg::with_name("search")
                    .long("search").allow_hyphen_values(true).conflicts_with_all(&["fuzzy","fuzzy-dirs","fuzzy-contents"])
                    .takes_value(true)
                    .help("Search file contents with ripgrep for the given pattern"),
            )
            .arg(
                Arg::with_name("search-context")
                    .long("search-context")
                    .takes_value(true)
                    .help("Number of context lines to show before and after matches (default: 2)"),
            )
            .arg(
                Arg::with_name("depth")
                    .short('d')
                    .long("depth")
                    .takes_value(true)
                    .validator(|value| {
                        value
                            .parse::<usize>()
                            .map(|_| ())
                            .map_err(|_| format!("'{}' is not a non-negative integer", value))
                    })
                    .help("Set the depth for tree listing (default from config)"),
            )
            .arg(
                Arg::with_name("long")
                    .short('l')
                    .long("long")
                    .help("Use long listing format (overrides config format)"),
            )
            .arg(
                Arg::with_name("tree")
                    .short('t')
                    .long("tree")
                    .help("Use tree listing format (overrides config format)"),
            )
            .arg(
                Arg::with_name("table")
                    .short('T')
                    .long("table")
                    .help("Use table listing format (overrides config format)"),
            )
            .arg(
                Arg::with_name("grid")
                    .short('g')
                    .long("grid")
                    .help("Use grid listing format (overrides config format)"),
            )
            .arg(
                Arg::with_name("grid-ignore")
                    .long("grid-ignore")
                    .help("Use grid view ignoring terminal width (Warning: output may extend beyond screen width)"),
            )
            .arg(
                Arg::with_name("sizemap")
                    .short('S')
                    .long("sizemap")
                    .help("Show visual representation of file sizes (overrides config format)"),
            )
            .arg(
                Arg::with_name("timeline")
                    .long("timeline")
                    .help("Group files by time periods (overrides config format)"),
            )
            .arg(
                Arg::with_name("git")
                    .short('G')
                    .long("git")
                    .help("Show git status and information (overrides config format)"),
            )
            .arg(
                Arg::with_name("fuzzy")
                    .short('F')
                    .long("fuzzy")
                    .help("Use interactive fuzzy finder"),
            )
            .arg(
                Arg::with_name("fuzzy-dirs")
                    .long("dirs")
                    .help("Open the fuzzy finder on folders instead of files (implies -F)"),
            )
            .arg(
                Arg::with_name("fuzzy-contents")
                    .long("contents")
                    .conflicts_with("fuzzy-dirs")
                    .help("Open the fuzzy finder searching inside files (implies -F)"),
            )
            .arg(
                Arg::with_name("icons")
                    .long("icons")
                    .help("Show icons for files and directories (overrides config setting)"),
            )
            .arg(
                Arg::with_name("no-icons")
                    .long("no-icons")
                    .help("Hide icons for files and directories (overrides config setting)"),
            )
            .arg(
                Arg::with_name("hyperlink")
                    .long("hyperlink")
                    .takes_value(true)
                    .min_values(0)
                    .max_values(1)
                    .default_missing_value("auto")
                    .value_name("WHEN")
                    .possible_values(["always", "auto", "automatic", "never"])
                    .help("Emit OSC 8 file hyperlinks (always, auto, never)"),
            )
            .arg(
                Arg::with_name("color")
                    .long("color")
                    .takes_value(true)
                    .value_name("WHEN")
                    .possible_values(["auto", "always", "never"])
                    .default_value("auto")
                    .overrides_with("color")
                    .help("Control ANSI colors. Use always for pipes and previews"),
            )
            .arg(
                Arg::with_name("no-color")
                    .long("no-color")
                    .overrides_with("color")
                    .help("Disable colors (same as --color never)"),
            )
            .arg(
                Arg::with_name("sort")
                    .short('s')
                    .long("sort")
                    .help("Sort files by name, size, date or a sortable plugin field")
                    .takes_value(true)

                    .default_value(&config.default_sort),
            )
            .arg(
                Arg::with_name("sort-reverse")
                    .short('r')
                    .long("sort-reverse")
                    .help("Reverse the sort order"),
            )
            .arg(
                Arg::with_name("sort-dirs-first")
                    .long("sort-dirs-first")
                    .help("List directories before files (overrides config setting)"),
            )
            .arg(
                Arg::with_name("no-sort-dirs-first")
                    .long("no-sort-dirs-first")
                    .overrides_with("sort-dirs-first")
                    .help("Do not list directories before files (overrides config setting)"),
            )
            .arg(
                Arg::with_name("sort-case-sensitive")
                    .long("sort-case-sensitive")
                    .help("Enable case-sensitive sorting (overrides config setting)"),
            )
            .arg(
                Arg::with_name("no-sort-case-sensitive")
                    .long("no-sort-case-sensitive")
                    .overrides_with("sort-case-sensitive")
                    .help("Sort case-insensitively (overrides config setting)"),
            )
            .arg(
                Arg::with_name("sort-natural")
                    .long("sort-natural")
                    .help("Use natural sorting for numbers (overrides config setting)"),
            )
            .arg(
                Arg::with_name("no-sort-natural")
                    .long("no-sort-natural")
                    .overrides_with("sort-natural")
                    .help("Disable natural number ordering (overrides config setting)"),
            )
            .arg(
                Arg::with_name("filter")
                    .short('f')
                    .long("filter")
                    .takes_value(true)
                    .help("Filter files by name or extension"),
            )
            .arg(
                Arg::with_name("preset")
                    .long("preset")
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help("Apply a named filter preset defined in your config"),
            )
            .arg(
                Arg::with_name("size")
                    .long("size")
                    .takes_value(true)
                    .help("Filter by file size (e.g., '>10M', '5K..2G')"),
            )
            .arg(
                Arg::with_name("modified")
                    .long("modified")
                    .takes_value(true)
                    .help("Filter by modified time (e.g., '<7d', '2023-01-01..2023-12-31')"),
            )
            .arg(
                Arg::with_name("created")
                    .long("created")
                    .takes_value(true)
                    .help("Filter by creation time using the same syntax as --modified"),
            )
            .arg(
                Arg::with_name("case-sensitive")
                    .short('c')
                    .long("case-sensitive")
                    .help("Enable case-sensitive filtering (overrides config setting)"),
            )
            .arg(
                Arg::with_name("ignore-case")
                    .long("ignore-case")
                    .overrides_with("case-sensitive")
                    .help("Match filters case-insensitively (overrides config setting)"),
            )
            .arg(
                Arg::with_name("refine")
                    .long("refine")
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help("Apply an additional filter to this listing"),
            )
            .arg(
                Arg::with_name("enable-plugin")
                    .long("enable-plugin")
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help("Enable a plugin for this invocation (repeatable)"),
            )
            .arg(
                Arg::with_name("search-pipe")
                    .long("search-pipe").requires("search").conflicts_with("machine_output")
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help("After --search finishes, run plugin action(s) on matching files (syntax: plugin:action[:arg...])"),
            )
            .arg(
                Arg::with_name("disable-plugin")
                    .long("disable-plugin")
                    .takes_value(true)
                    .multiple_occurrences(true)
                    .help("Disable a plugin for this invocation (repeatable)"),
            )
            .arg(
                Arg::with_name("plugins-dir")
                    .long("plugins-dir")
                    .takes_value(true)
                    .help("Specify the plugins directory"),
            )
            .arg(
                Arg::with_name("recursive")
                    .short('R')
                    .long("recursive")
                    .help("Use recursive listing format"),
            )
            .arg(
                Arg::with_name("include-dirs")
                    .long("include-dirs")
                    .help("Include directory sizes in metadata (recursive and potentially expensive)"),
            )
            .arg(
                Arg::with_name("dirs-only")
                    .long("dirs-only")
                    .help("Show only directories"),
            )
            .arg(
                Arg::with_name("files-only")
                    .long("files-only")
                    .help("Show only regular files"),
            )
            .arg(
                Arg::with_name("symlinks-only")
                    .long("symlinks-only")
                    .help("Show only symbolic links"),
            )
            .arg(
                Arg::with_name("show-symlinks")
                    .long("show-symlinks")
                    .conflicts_with("no-symlinks")
                    .help("Include symlinks whose targets match --dirs-only or --files-only"),
            )
            .arg(
                Arg::with_name("no-dirs")
                    .long("no-dirs")
                    .help("Hide directories"),
            )
            .arg(
                Arg::with_name("no-files")
                    .long("no-files")
                    .help("Hide regular files"),
            )
            .arg(
                Arg::with_name("no-symlinks")
                    .long("no-symlinks")
                    .help("Hide symbolic links"),
            )
            .arg(
                Arg::with_name("dereference")
                    .short('X')
                    .long("dereference")
                    .help("Display metadata from symbolic-link targets"),
            )
            .arg(
                Arg::with_name("no-symlink-target")
                    .long("no-symlink-target")
                    .help("Do not display symbolic-link targets after file names"),
            )
            .arg(
                Arg::with_name("no-dotfiles")
                    .long("no-dotfiles")
                    .help("Hide files starting with a dot (overrides config setting)"),
            )
            .arg(
                Arg::with_name("all")
                    .short('a')
                    .long("all")
                    .help("Show all files including dotfiles (overrides no_dotfiles config)"),
            )
            .arg(
                Arg::with_name("almost-all")
                    .short('A')
                    .long("almost-all")
                    .help("Show all files including dotfiles except . and .. (overrides no_dotfiles config)"),
            )
            .arg(
                Arg::with_name("dotfiles-only")
                    .long("dotfiles-only")
                    .help("Show only dot files and directories (those starting with a dot)"),
            )
            .arg(
                Arg::with_name("respect-gitignore")
                    .long("respect-gitignore")
                    .help("Hide files that match .gitignore (and git exclude) rules"),
            )
            .arg(
                Arg::with_name("no-gitignore")
                    .long("no-gitignore")
                    .help("Disable .gitignore filtering even if enabled in config"),
            )
            .group(
                ArgGroup::with_name("gitignore_handling")
                    .args(&["respect-gitignore", "no-gitignore"])
                    .multiple(false),
            )
            .arg(
                Arg::with_name("permission-format")
                    .long("permission-format")
                    .help("Format for displaying permissions (symbolic, octal, binary, verbose, compact)")
                    .takes_value(true)
                    .possible_values(["symbolic", "octal", "binary",  "verbose", "compact"])
                    .default_value(&config.permission_format),
            )
            .arg(
                Arg::with_name("hide-group")
                    .long("hide-group")
                    .help("Hide group column in long format"),
            )
            .arg(
                Arg::with_name("show-group")
                    .long("show-group")
                    .overrides_with("hide-group")
                    .help("Show the group column in long format (overrides config setting)"),
            )
            .arg(
                Arg::with_name("relative-dates")
                    .long("relative-dates")
                    .help("Show relative dates (e.g., '2h ago') in long format"),
            )
            .arg(
                Arg::with_name("absolute-dates")
                    .long("absolute-dates")
                    .overrides_with("relative-dates")
                    .help("Show absolute dates in long format (overrides config setting)"),
            )
            .arg(
                Arg::with_name("date-format")
                    .long("date-format")
                    .takes_value(true)
                    .help("Format absolute dates in long format using strftime syntax (e.g., '%Y-%m-%d %H:%M')"),
            )
            .arg(
                Arg::with_name("inode")
                    .short('i')
                    .long("inode")
                    .help("Show inode numbers in long format"),
            )
            .arg(
                Arg::with_name("links")
                    .short('H')
                    .long("links")
                    .help("Show hard-link counts in long format"),
            )
            .arg(
                Arg::with_name("allocated-size")
                    .long("allocated-size")
                    .alias("blocksize")
                    .help("Show allocated filesystem size in long format"),
            )
            .arg(
                Arg::with_name("extended")
                    .short('@')
                    .long("extended")
                    .help("Show extended attribute names and sizes in long format"),
            )
            .arg(
                Arg::with_name("context")
                    .short('Z')
                    .long("context")
                    .help("Show ACL or SELinux security context in long format"),
            )
            .arg(
                Arg::with_name("mounts")
                    .short('M')
                    .long("mounts")
                    .help("Show source, mount point, and filesystem in long format"),
            )
            .subcommand(
                SubCommand::with_name("install")
                    .about("Install a plugin")
                    .arg(
                        Arg::with_name("names")
                            .value_name("plugin")
                            .index(1)
                            .multiple_values(true)
                            .help("Install only the named plugins"),
                    )
                    .arg(
                        Arg::with_name("all")
                            .long("all")
                            .conflicts_with("names")
                            .help("Explicitly install every plugin in the selected source"),
                    )
                    .arg(
                        Arg::with_name("prebuilt")
                            .long("prebuilt")
                            .help("Install prebuilt plugins for this release channel (default)"),
                    )
                    .arg(
                        Arg::with_name("git")
                            .long("git")
                            .takes_value(true)
                            .help("Install a plugin from a GitHub repository URL"),
                    )
                    .arg(
                        Arg::with_name("dir")
                            .long("dir")
                            .takes_value(true)
                            .help("Install a plugin from a local directory"),
                    )
                    .group(
                        ArgGroup::with_name("install-source")
                            .args(&["prebuilt", "git", "dir"])
                            .multiple(false),
                    ),
            )
            .subcommand(
                SubCommand::with_name("plugin")
                    .about("Run actions or inspect Plugin Platform v3 packages")
                    .subcommand(
                        SubCommand::with_name("search")
                            .about("Search the bundled and installed plugin catalogs offline")
                            .arg(Arg::with_name("term").index(1)),
                    )
                    .subcommand(
                        SubCommand::with_name("fields")
                            .about("List typed plugin fields available for --sort and --where"),
                    )
                    .subcommand(
                        SubCommand::with_name("doctor")
                            .about("Load plugins and check their runtime contracts"),
                    )
                    .subcommand(
                        SubCommand::with_name("remove")
                            .about("Remove a managed plugin package and retain its data")
                            .arg(Arg::with_name("plugin").required(true).index(1)),
                    )
                    .subcommand(
                        SubCommand::with_name("info")
                            .about("Inspect an installed package without running plugin code")
                            .arg(Arg::with_name("plugin").required(true).index(1)),
                    )
                    .subcommand(
                        SubCommand::with_name("permissions")
                            .about("Show declared permissions without running plugin code")
                            .arg(Arg::with_name("plugin").required(true).index(1)),
                    )
                    .subcommand(
                        SubCommand::with_name("run")
                            .about("Run a typed plugin action")
                            .arg(Arg::with_name("plugin").required(true).index(1))
                            .arg(Arg::with_name("action").required(true).index(2))
                            .arg(
                                Arg::with_name("output")
                                    .long("output")
                                    .takes_value(true)
                                    .possible_values(["human", "json", "ndjson", "csv"])
                                    .default_value("human"),
                            )
                            .arg(
                                Arg::with_name("action_arguments")
                                    .index(3)
                                    .multiple(true)
                                    .allow_hyphen_values(true)
                                    .last(true),
                            ),
                    )
                    .subcommand(
                        SubCommand::with_name("migrate")
                            .about("Migrate official v1/v2 plugins to API v3")
                            .arg(
                                Arg::with_name("prebuilt")
                                    .long("prebuilt")
                                    .required(true)
                                    .help("Use the official prebuilt plugin bundle"),
                            ),
                    )
                    .arg(
                        Arg::with_name("plugin_name")
                            .help("Plugin name, or doctor/info/permissions")
                            .index(1),
                    )
                    .arg(
                        Arg::with_name("plugin_action")
                            .help("Action to perform")
                            .index(2),
                    )
                    .arg(
                        Arg::with_name("plugin_args")
                            .help("Arguments for the plugin action")
                            .index(3)
                            .multiple(true),
                    )
                    .arg(
                        Arg::with_name("name")
                            .long("name")
                            .short('n')
                            .takes_value(true)
                            .help("Name of the plugin (alternative to positional)"),
                    )
                    .arg(
                        Arg::with_name("action")
                            .long("action")
                            .short('a')
                            .takes_value(true)
                            .help("Action to perform (alternative to positional)"),
                    )
                    .arg(
                        Arg::with_name("args")
                            .long("args")
                            .short('r')
                            .takes_value(true)
                            .multiple(true)
                            .help("Arguments for the plugin action (alternative to positional)"),
                    ),
            )
            .subcommand(SubCommand::with_name("list-plugins").about("List all available plugins"))
            .subcommand(SubCommand::with_name("use").about("Interactive plugin manager"))
            .subcommand(
                SubCommand::with_name("init")
                    .about("Initialize the configuration file")
                    .arg(
                    Arg::with_name("default")
                        .long("default")
                        .help("Write the default config without launching the wizard"),
                    ),
            )
            .subcommand(
                SubCommand::with_name("config")
                    .about("View or modify configuration")
                    .arg(
                        Arg::with_name("set")
                            .long("set")
                            .takes_value(true)
                            .number_of_values(2)
                            .value_names(&["KEY", "VALUE"])
                            .help("Set a configuration value (e.g., --set plugins_dir /new/path)"),
                    )
                    .subcommand(
                        SubCommand::with_name("show-effective")
                            .about("Show the merged config (global + nearest .lla.toml)"),
                    )
                    .subcommand(
                        SubCommand::with_name("diff").arg(Arg::new("exact").long("exact").help("Compare contents of equal-sized files"))
                            .about("Compare config overrides against defaults")
                            .arg(
                                Arg::with_name("default")
                                    .long("default")
                                    .help("Diff against the built-in defaults")
                                    .required(true),
                            ),
                    ),
            )
            .subcommand(
                SubCommand::with_name("update")
                    .about("Update installed plugins")
                    .arg(
                        Arg::with_name("name")
                            .help("Name of the plugin to update (updates all if not specified)")
                            .index(1),
                    ),
            )
            .subcommand(
                SubCommand::with_name("upgrade")
                    .about("Upgrade lla or switch between stable and preview releases")
                    .arg(
                        Arg::with_name("channel")
                            .long("channel")
                            .takes_value(true)
                            .possible_values(["stable", "preview"])
                            .conflicts_with("version")
                            .help("Choose a channel (defaults to the running build's channel)"),
                    )
                    .arg(
                        Arg::with_name("version")
                            .long("version")
                            .short('v')
                            .takes_value(true)
                            .help("Install an exact release tag instead of selecting a channel"),
                    )
                    .arg(
                        Arg::with_name("path")
                            .long("path")
                            .takes_value(true)
                            .help("Install location for the lla binary (defaults to the current executable path)"),
                    ),
            )
            .subcommand(
                SubCommand::with_name("clean").about("This command will clean up invalid plugins"),
            )
            .subcommand(
                SubCommand::with_name("shortcut")
                    .about("Manage command shortcuts")
                    .subcommand(
                        SubCommand::with_name("add")
                            .about("Add a new shortcut")
                            .arg(
                                Arg::with_name("name")
                                    .help("Name of the shortcut")
                                    .required(true)
                                    .index(1),
                            )
                            .arg(
                                Arg::with_name("plugin")
                                    .help("Plugin name")
                                    .required(true)
                                    .index(2),
                            )
                            .arg(
                                Arg::with_name("action")
                                    .help("Plugin action")
                                    .required(true)
                                    .index(3),
                            )
                            .arg(
                                Arg::with_name("description")
                                    .help("Optional description of the shortcut")
                                    .long("description")
                                    .short('d')
                                    .takes_value(true),
                            ),
                    )
                    .subcommand(
                        SubCommand::with_name("create")
                            .about("Interactively create a new shortcut"),
                    )
                    .subcommand(
                        SubCommand::with_name("remove")
                            .about("Remove a shortcut")
                            .arg(
                                Arg::with_name("name")
                                    .help("Name of the shortcut to remove")
                                    .required(true)
                                    .index(1),
                            ),
                    )
                    .subcommand(
                        SubCommand::with_name("export")
                            .about("Export shortcuts to a file")
                            .arg(
                                Arg::with_name("output")
                                    .help("Output file path (defaults to stdout)")
                                    .index(1),
                            ),
                    )
                    .subcommand(
                        SubCommand::with_name("import")
                            .about("Import shortcuts from a file")
                            .arg(
                                Arg::with_name("file")
                                    .help("File path to import from")
                                    .required(true)
                                    .index(1),
                            )
                            .arg(
                                Arg::with_name("merge")
                                    .long("merge")
                                    .help("Merge with existing shortcuts (skip conflicts)"),
                            ),
                    )
                    .subcommand(SubCommand::with_name("list").about("List all shortcuts")),
            )
            .subcommand(
                SubCommand::with_name("completion")
                    .about("Generate shell completion scripts")
                    .arg(
                        Arg::with_name("shell")
                            .help("Target shell")
                            .required(true)
                            .possible_values(["bash", "fish", "zsh", "powershell", "elvish"])
                            .index(1),
                    )
                    .arg(
                        Arg::with_name("path")
                            .long("path")
                            .short('p')
                            .help("Custom installation path for the completion script")
                            .takes_value(true),
                    )
                    .arg(
                        Arg::with_name("output")
                            .long("output")
                            .short('o')
                            .help("Output path for the completion script (prints to stdout if not specified)")
                            .takes_value(true),
                    ),
            )
            .subcommand(
                SubCommand::with_name("shell-init")
                    .about("Print shell functions: j (jump) and lcd (pick a folder and cd into it)")
                    .arg(
                        Arg::with_name("shell")
                            .help("Target shell")
                            .required(true)
                            .possible_values(crate::commands::shell_init::SHELLS)
                            .index(1),
                    ),
            )
            .subcommand(
                SubCommand::with_name("theme")
                    .about("Interactive theme manager")
                    .subcommand(
                        SubCommand::with_name("pull")
                            .about("Pull and install themes from the official repository")
                    )
                    .subcommand(
                        SubCommand::with_name("install")
                            .about("Install theme(s) from a file or directory")
                            .arg(
                                Arg::with_name("path")
                                    .help("Path to theme file or directory containing themes")
                                    .required(true)
                                    .index(1),
                            )
                    )
                    .subcommand(
                        SubCommand::with_name("preview")
                            .about("Preview a theme using sample output")
                            .arg(
                                Arg::with_name("name")
                                    .help("Name of the theme to preview")
                                    .required(true)
                                    .index(1),
                            ),
                    ),
            )
    }

    pub fn parse(config: &Config) -> Result<Self> {
        let args: Vec<String> = std::env::args().collect();
        if args.len() > 1 {
            let potential_shortcut = &args[1];
            if potential_shortcut != "--builtin"
                && config.get_shortcut(potential_shortcut).is_some()
            {
                warn_if_shadowing_path(potential_shortcut, "shortcut");
                if Self::build_cli(config)
                    .get_subcommands()
                    .any(|c| c.get_name() == potential_shortcut)
                {
                    eprintln!("{} shortcut {potential_shortcut} shadows a command. Use lla --builtin {potential_shortcut} to reach it.", report::warning("note:"));
                }
                return Ok(Self {
                    changed: false,
                    watch: false,
                    explore: false,
                    strict: false,
                    print0: false,
                    since: None,
                    where_filters: vec![],
                    explicit_depth: None,
                    directory: ".".to_string(),
                    directories: vec![".".to_string()],
                    depth: config.default_depth,
                    long_format: config.default_format == "long",
                    tree_format: config.default_format == "tree",
                    table_format: config.default_format == "table",
                    grid_format: config.default_format == "grid",
                    grid_ignore: false,
                    sizemap_format: config.default_format == "sizemap",
                    timeline_format: config.default_format == "timeline",
                    git_format: config.default_format == "git",
                    fuzzy_format: false,
                    fuzzy_mode: Default::default(),
                    recursive_format: false,
                    show_icons: config.show_icons,
                    hyperlinks: false,
                    color_override: None,
                    sort_by: config.default_sort.clone(),
                    sort_reverse: false,
                    sort_dirs_first: config.sort.dirs_first,
                    sort_case_sensitive: config.sort.case_sensitive,
                    sort_natural: config.sort.natural,
                    filter: None,
                    size_filter: None,
                    modified_filter: None,
                    created_filter: None,
                    case_sensitive: config.filter.case_sensitive,
                    refine_filters: Vec::new(),
                    enable_plugin: Vec::new(),
                    disable_plugin: Vec::new(),
                    plugins_dir: config.plugins_dir.clone(),
                    include_dirs: false,
                    dirs_only: false,
                    files_only: false,
                    symlinks_only: false,
                    show_symlinks: false,
                    no_dirs: false,
                    no_files: false,
                    no_symlinks: false,
                    dereference_symlinks: false,
                    show_symlink_target: true,
                    no_dotfiles: config.filter.no_dotfiles,
                    dotfiles_only: false,
                    respect_gitignore: config.filter.respect_gitignore,
                    permission_format: config.permission_format.clone(),
                    hide_group: config.formatters.long.hide_group,
                    relative_dates: config.formatters.long.relative_dates,
                    date_format: config.formatters.long.date_format.clone(),
                    show_inode: configured_column(config, &["inode", "ino"]),
                    show_hard_links: configured_column(
                        config,
                        &["links", "hard_links", "hard-links"],
                    ),
                    show_allocated_size: configured_column(
                        config,
                        &[
                            "allocated",
                            "allocated_size",
                            "allocated-size",
                            "blocks",
                            "blocksize",
                        ],
                    ),
                    show_xattrs: configured_column(config, &["xattrs", "extended"]),
                    show_context: configured_column(
                        config,
                        &["context", "security_context", "security-context", "acl"],
                    ),
                    show_mounts: configured_column(config, &["mount", "mounts"]),
                    output_mode: OutputMode::Human,
                    command: Some(Command::Shortcut(ShortcutAction::Run(
                        potential_shortcut.clone(),
                        args[2..].to_vec(),
                    ))),
                    search: None,
                    search_context: 2,
                    search_pipelines: Vec::new(),
                });
            }
        }

        // Clap finishes help and usage errors before a normal Args exists.
        // Keep its generated layout, flags, exit codes and destination stream.
        let matches = Self::build_cli(config)
            .color(clap::ColorChoice::Never)
            .try_get_matches()
            .unwrap_or_else(|error| report::cli_exit(error, &args, &config.theme));
        if let Some(name) = matches.subcommand_name() {
            if args.get(1).map(String::as_str) == Some(name) {
                warn_if_shadowing_path(name, "command");
            }
        }
        Self::from_matches(&matches, config)
    }

    pub fn get_cli(config: &Config) -> App<'_> {
        Self::build_cli(config)
    }

    fn from_matches(matches: &ArgMatches, config: &Config) -> Result<Self> {
        let command = if let Some(sub) = matches.subcommand_matches("doctor") {
            Some(Command::Doctor(sub.is_present("json")))
        } else if let Some(sub) = matches.subcommand_matches("project") {
            Some(Command::Project(
                sub.value_of("path").unwrap_or(".").into(),
                sub.is_present("json"),
            ))
        } else if let Some(sub) = matches.subcommand_matches("snapshot") {
            Some(Command::Snapshot(super::snapshot::parse(sub)?))
        } else if matches.is_present("license") {
            Some(Command::PrintLicense)
        } else if let Some(completion_matches) = matches.subcommand_matches("completion") {
            let shell = match completion_matches.value_of("shell").unwrap() {
                "bash" => Shell::Bash,
                "fish" => Shell::Fish,
                "zsh" => Shell::Zsh,
                "powershell" => Shell::PowerShell,
                "elvish" => Shell::Elvish,
                _ => unreachable!(),
            };
            Some(Command::GenerateCompletion(
                shell,
                completion_matches.value_of("path").map(String::from),
                completion_matches.value_of("output").map(String::from),
            ))
        } else if let Some(init_matches) = matches.subcommand_matches("shell-init") {
            Some(Command::ShellInit(
                init_matches.value_of("shell").unwrap().to_string(),
            ))
        } else if let Some(theme_matches) = matches.subcommand_matches("theme") {
            if theme_matches.subcommand_matches("pull").is_some() {
                Some(Command::ThemePull)
            } else if let Some(install_matches) = theme_matches.subcommand_matches("install") {
                Some(Command::ThemeInstall(
                    install_matches.value_of("path").unwrap().to_string(),
                ))
            } else if let Some(preview_matches) = theme_matches.subcommand_matches("preview") {
                Some(Command::ThemePreview(
                    preview_matches.value_of("name").unwrap().to_string(),
                ))
            } else {
                Some(Command::Theme)
            }
        } else if let Some(matches) = matches.subcommand_matches("shortcut") {
            if let Some(add_matches) = matches.subcommand_matches("add") {
                Some(Command::Shortcut(ShortcutAction::Add(
                    add_matches.value_of("name").unwrap().to_string(),
                    ShortcutCommand {
                        plugin_name: add_matches.value_of("plugin").unwrap().to_string(),
                        action: add_matches.value_of("action").unwrap().to_string(),
                        description: add_matches.value_of("description").map(String::from),
                    },
                )))
            } else if matches.subcommand_matches("create").is_some() {
                Some(Command::Shortcut(ShortcutAction::Create))
            } else if let Some(remove_matches) = matches.subcommand_matches("remove") {
                Some(Command::Shortcut(ShortcutAction::Remove(
                    remove_matches.value_of("name").unwrap().to_string(),
                )))
            } else if let Some(export_matches) = matches.subcommand_matches("export") {
                Some(Command::Shortcut(ShortcutAction::Export(
                    export_matches.value_of("output").map(String::from),
                )))
            } else if let Some(import_matches) = matches.subcommand_matches("import") {
                Some(Command::Shortcut(ShortcutAction::Import(
                    import_matches.value_of("file").unwrap().to_string(),
                    import_matches.is_present("merge"),
                )))
            } else if matches.subcommand_matches("list").is_some() {
                Some(Command::Shortcut(ShortcutAction::List))
            } else {
                None
            }
        } else if matches.subcommand_matches("clean").is_some() {
            Some(Command::Clean)
        } else if let Some(diff_matches) = matches.subcommand_matches("diff") {
            let left = diff_matches
                .value_of("left")
                .ok_or_else(|| {
                    LlaError::Parse(
                        "Missing required argument: <left>\n\n\
                    Usage: lla diff <left> <right>\n       \
                    lla diff <left> --git [--git-ref <ref>]\n\n\
                    Examples:\n  \
                    lla diff src ../backup/src\n  \
                    lla diff . --git\n  \
                    lla diff src --git --git-ref HEAD~1"
                            .to_string(),
                    )
                })?
                .to_string();
            if diff_matches.is_present("git") {
                if diff_matches.value_of("right").is_some() {
                    return Err(LlaError::Other(
                        "Cannot specify a second directory when using --git".into(),
                    ));
                }
                let reference = diff_matches
                    .value_of("git-ref")
                    .unwrap_or("HEAD")
                    .to_string();
                Some(Command::Diff(DiffCommand {
                    exact: diff_matches.is_present("exact"),
                    left,
                    target: DiffTarget::Git { reference },
                }))
            } else {
                let right = diff_matches.value_of("right").ok_or_else(|| {
                    LlaError::Other(
                        "Provide a second directory (e.g. `lla diff src ../backup/src`) or pass --git to compare against git state".into(),
                    )
                })?;
                Some(Command::Diff(DiffCommand {
                    exact: diff_matches.is_present("exact"),
                    left,
                    target: DiffTarget::Directory(right.to_string()),
                }))
            }
        } else if let Some(install_matches) = matches.subcommand_matches("install") {
            let source = if let Some(github_url) = install_matches.value_of("git") {
                InstallSource::GitHub(github_url.to_string())
            } else if let Some(local_dir) = install_matches.value_of("dir") {
                InstallSource::LocalDir(local_dir.to_string())
            } else {
                InstallSource::Prebuilt
            };
            let selection = if let Some(names) = install_matches.values_of("names") {
                InstallSelection::Named(names.map(String::from).collect())
            } else if install_matches.is_present("all") {
                InstallSelection::All
            } else {
                InstallSelection::Interactive
            };
            Some(Command::Install(source, selection))
        } else if matches.subcommand_matches("list-plugins").is_some() {
            Some(Command::ListPlugins)
        } else if matches.subcommand_matches("use").is_some() {
            Some(Command::Use)
        } else if let Some(init_matches) = matches.subcommand_matches("init") {
            Some(Command::InitConfig {
                defaults_only: init_matches.is_present("default"),
            })
        } else if let Some(config_matches) = matches.subcommand_matches("config") {
            if let Some(values) = config_matches.values_of("set") {
                let values: Vec<_> = values.collect();
                Some(Command::Config(Some(ConfigAction::Set(
                    values[0].to_string(),
                    values[1].to_string(),
                ))))
            } else if config_matches
                .subcommand_matches("show-effective")
                .is_some()
            {
                Some(Command::Config(Some(ConfigAction::ShowEffective)))
            } else if config_matches.subcommand_matches("diff").is_some() {
                Some(Command::Config(Some(ConfigAction::DiffDefault)))
            } else {
                Some(Command::Config(Some(ConfigAction::View)))
            }
        } else if let Some(upgrade_matches) = matches.subcommand_matches("upgrade") {
            let release = crate::installer::ReleaseRequest::upgrade(
                upgrade_matches.value_of("channel"),
                upgrade_matches.value_of("version"),
                env!("CARGO_PKG_VERSION"),
            )?;
            let install_path = upgrade_matches.value_of("path").map(PathBuf::from);
            Some(Command::Upgrade(UpgradeCommand {
                release,
                install_path,
            }))
        } else if let Some(plugin_matches) = matches.subcommand_matches("plugin") {
            if let Some(run) = plugin_matches.subcommand_matches("run") {
                let plugin = run.value_of("plugin").unwrap().to_string();
                let action = run.value_of("action").unwrap().to_string();
                let output = PluginOutputFormat::parse(run.value_of("output").unwrap_or("human"));
                let arguments = run
                    .values_of("action_arguments")
                    .map(|values| values.map(String::from).collect())
                    .unwrap_or_default();
                Some(Command::PluginRun(plugin, action, output, arguments))
            } else if let Some(search) = plugin_matches.subcommand_matches("search") {
                Some(Command::PluginSearch(
                    search.value_of("term").unwrap_or("").into(),
                ))
            } else if plugin_matches.subcommand_matches("fields").is_some() {
                Some(Command::PluginFields)
            } else if plugin_matches.subcommand_matches("doctor").is_some() {
                Some(Command::PluginDoctor)
            } else if let Some(remove) = plugin_matches.subcommand_matches("remove") {
                Some(Command::PluginRemove(
                    remove.value_of("plugin").unwrap().into(),
                ))
            } else if let Some(info) = plugin_matches.subcommand_matches("info") {
                Some(Command::PluginInfo(info.value_of("plugin").unwrap().into()))
            } else if let Some(permissions) = plugin_matches.subcommand_matches("permissions") {
                Some(Command::PluginPermissions(
                    permissions.value_of("plugin").unwrap().into(),
                ))
            } else if plugin_matches.subcommand_matches("migrate").is_some() {
                Some(Command::PluginMigratePrebuilt)
            } else {
                // Support both positional and flag-based syntax
                let plugin_name = plugin_matches
                    .value_of("plugin_name")
                    .or_else(|| plugin_matches.value_of("name"));

                let action = plugin_matches
                    .value_of("plugin_action")
                    .or_else(|| plugin_matches.value_of("action"));

                match (plugin_name, action) {
                    (Some("info"), Some(name)) => Some(Command::PluginInfo(name.to_string())),
                    (Some("permissions"), Some(name)) => {
                        Some(Command::PluginPermissions(name.to_string()))
                    }
                    (Some(name), Some(act)) => {
                        let args = plugin_matches
                            .values_of("plugin_args")
                            .or_else(|| plugin_matches.values_of("args"))
                            .map(|v| v.map(String::from).collect())
                            .unwrap_or_default();
                        Some(Command::PluginAction(
                            name.to_string(),
                            act.to_string(),
                            args,
                        ))
                    }
                    (Some(name), None) => {
                        if name == "doctor" {
                            Some(Command::PluginDoctor)
                        } else {
                            // No action provided - defer to command handler (menu/help fallback)
                            Some(Command::PluginAction(
                                name.to_string(),
                                "__default__".to_string(),
                                vec![],
                            ))
                        }
                    }
                    (None, _) => {
                        return Err(LlaError::Plugin(
                            "Plugin name is required.\n\n\
                        Usage:\n  \
                        lla plugin <name> <action> [args...]\n  \
                        lla plugin --name <name> --action <action> [--args ...]\n\n\
                        Examples:\n  \
                        lla plugin git_status help\n  \
                        lla plugin file_tagger add-tag README.md important\n\n\
                        Run 'lla list-plugins' to see available plugins."
                                .to_string(),
                        ));
                    }
                }
            }
        } else if let Some(jump_matches) = matches.subcommand_matches("jump") {
            let action = if let Some(q) = jump_matches.value_of("query") {
                JumpAction::Query(q.into())
            } else if let Some(path) = jump_matches.value_of("add") {
                JumpAction::Add(path.to_string())
            } else if let Some(path) = jump_matches.value_of("remove") {
                JumpAction::Remove(path.to_string())
            } else if jump_matches.is_present("list") {
                JumpAction::List
            } else if jump_matches.is_present("clear-history") {
                JumpAction::ClearHistory
            } else if jump_matches.is_present("setup") {
                JumpAction::Setup(jump_matches.value_of("shell").map(|s| s.to_string()))
            } else {
                JumpAction::Prompt
            };
            Some(Command::Jump(action))
        } else if let Some(scan_matches) = matches.subcommand_matches("scan") {
            Some(Command::Scan(crate::scan::ScanOptions::parse(
                scan_matches,
            )?))
        } else {
            matches.subcommand_matches("update").map(|update_matches| {
                Command::Update(update_matches.value_of("name").map(String::from))
            })
        };

        let has_long_metadata_flag = matches.is_present("inode")
            || matches.is_present("links")
            || matches.is_present("allocated-size")
            || matches.is_present("extended")
            || matches.is_present("context")
            || matches.is_present("mounts");

        let has_view_format_flag = matches.is_present("long")
            || matches.is_present("explore")
            || matches.is_present("tree")
            || matches.is_present("table")
            || matches.is_present("grid")
            || matches.is_present("sizemap")
            || matches.is_present("timeline")
            || matches.is_present("git")
            || matches.is_present("fuzzy")
            || matches.is_present("fuzzy-dirs")
            || matches.is_present("fuzzy-contents")
            || matches.is_present("recursive");
        let has_format_flag = has_view_format_flag || has_long_metadata_flag;

        let preset_names: Vec<String> = matches
            .values_of("preset")
            .map(|vals| vals.map(String::from).collect())
            .unwrap_or_default();

        let mut pattern_filters: Vec<String> = Vec::new();
        let mut size_raw = matches.value_of("size").map(String::from);
        let mut modified_raw = matches.value_of("modified").map(String::from);
        let mut created_raw = matches.value_of("created").map(String::from);
        let mut preset_refinements: Vec<String> = Vec::new();

        for preset in &preset_names {
            let preset_cfg = config
                .filter
                .presets
                .get(preset)
                .ok_or_else(|| LlaError::Filter(format!("Unknown preset '{}'", preset)))?;

            if let Some(pattern) = &preset_cfg.filter {
                pattern_filters.push(pattern.clone());
            }

            if size_raw.is_none() {
                size_raw = preset_cfg.size.clone();
            }
            if modified_raw.is_none() {
                modified_raw = preset_cfg.modified.clone();
            }
            if created_raw.is_none() {
                created_raw = preset_cfg.created.clone();
            }

            preset_refinements.extend(preset_cfg.refine.clone());
        }

        if let Some(cli_filter) = matches.value_of("filter") {
            pattern_filters.push(cli_filter.to_string());
        }

        let filter = pattern_filters.pop();
        preset_refinements.extend(pattern_filters);
        let refine_filters = {
            let mut refinements = preset_refinements;
            if let Some(values) = matches.values_of("refine") {
                refinements.extend(values.map(String::from));
            }
            refinements
        };
        let size_filter = match &size_raw {
            Some(raw) => Some(parse_size_range(raw)?),
            None => None,
        };
        let now = SystemTime::now();
        let modified_filter = match &modified_raw {
            Some(raw) => Some(parse_time_range(raw, now)?),
            None => None,
        };
        let created_filter = match &created_raw {
            Some(raw) => Some(parse_time_range(raw, now)?),
            None => None,
        };

        let search_pipelines = matches
            .values_of("search-pipe")
            .map(|vals| {
                vals.map(parse_search_pipeline_spec)
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
            .unwrap_or_default();

        let date_format = matches
            .value_of("date-format")
            .unwrap_or(&config.formatters.long.date_format)
            .to_string();
        validate_long_date_format("date-format", &date_format)?;

        let directories: Vec<String> = matches
            .values_of("directory")
            .map(|values| values.map(String::from).collect())
            .filter(|values: &Vec<String>| !values.is_empty())
            .unwrap_or_else(|| vec![".".to_string()]);

        let explicit_depth = matches
            .value_of("depth")
            .map(|v| {
                v.parse::<usize>()
                    .map_err(|_| LlaError::Parse("Depth must be a number".into()))
            })
            .transpose()?;
        if matches.is_present("search")
            && (matches.is_present("tree")
                || matches.is_present("recursive")
                || matches.is_present("git"))
        {
            return Err(LlaError::Parse("Content search has its own view. Try lla --changed --search TODO or lla --changed -t".into()));
        }
        if directories.len() > 1
            && ["explore", "fuzzy", "fuzzy-dirs", "fuzzy-contents", "watch"]
                .iter()
                .any(|n| matches.is_present(n))
        {
            return Err(LlaError::Parse(
                "Interactive and watch views need one root. Try lla --watch src".into(),
            ));
        }
        if matches.is_present("watch")
            && !matches.is_present("ndjson")
            && !std::io::stdout().is_terminal()
        {
            return Err(LlaError::Parse(
                "Use lla --watch --ndjson when piping events".into(),
            ));
        }
        Ok(Args {
            changed: matches.is_present("changed"),
            since: matches.value_of("since").map(String::from),
            explicit_depth,
            watch: matches.is_present("watch"),
            strict: matches.is_present("strict"),
            print0: matches.is_present("print0"),
            explore: matches.is_present("explore"),
            where_filters: matches
                .values_of("where")
                .into_iter()
                .flatten()
                .map(String::from)
                .collect(),
            directory: directories[0].clone(),
            directories,
            depth: matches
                .value_of("depth")
                .and_then(|s| s.parse().ok())
                .or(config.default_depth),
            long_format: matches.is_present("long")
                || (has_long_metadata_flag && !has_view_format_flag)
                || (!has_format_flag && config.default_format == "long"),
            tree_format: matches.is_present("tree")
                || (!has_format_flag && config.default_format == "tree"),
            table_format: matches.is_present("table")
                || (!has_format_flag && config.default_format == "table"),
            grid_format: matches.is_present("grid")
                || (!has_format_flag && config.default_format == "grid"),
            grid_ignore: matches.is_present("grid-ignore"),
            sizemap_format: matches.is_present("sizemap")
                || (!has_format_flag && config.default_format == "sizemap"),
            timeline_format: matches.is_present("timeline")
                || (!has_format_flag && config.default_format == "timeline"),
            git_format: matches.is_present("git")
                || (!has_format_flag && config.default_format == "git"),
            fuzzy_format: matches.is_present("explore")
                || matches.is_present("fuzzy")
                || matches.is_present("fuzzy-dirs")
                || matches.is_present("fuzzy-contents"),
            fuzzy_mode: if matches.is_present("fuzzy-dirs") {
                crate::lister::SearchMode::Folders
            } else if matches.is_present("fuzzy-contents") {
                crate::lister::SearchMode::Text
            } else {
                crate::lister::SearchMode::Files
            },
            recursive_format: matches.is_present("recursive")
                || (!has_format_flag && config.default_format == "recursive"),
            // Configured icons are for terminals; piped output only gets them
            // when --icons is passed explicitly.
            show_icons: matches.is_present("icons")
                || (!matches.is_present("no-icons")
                    && config.show_icons
                    && std::io::stdout().is_terminal()),
            hyperlinks: match matches.value_of("hyperlink") {
                Some("always") => true,
                Some("auto") | Some("automatic") => {
                    std::io::stdout().is_terminal()
                        && std::env::var("TERM").map_or(true, |term| term != "dumb")
                }
                _ => false,
            },
            color_override: match matches.value_of("color") {
                Some("always") => Some(true),
                Some("never") => Some(false),
                _ if matches.is_present("no-color") => Some(false),
                _ => None,
            },
            sort_by: matches
                .value_of("sort")
                .unwrap_or(&config.default_sort)
                .to_string(),
            sort_reverse: matches.is_present("sort-reverse"),
            sort_dirs_first: config_flag(
                matches,
                "sort-dirs-first",
                "no-sort-dirs-first",
                config.sort.dirs_first,
            ),
            sort_case_sensitive: config_flag(
                matches,
                "sort-case-sensitive",
                "no-sort-case-sensitive",
                config.sort.case_sensitive,
            ),
            sort_natural: config_flag(
                matches,
                "sort-natural",
                "no-sort-natural",
                config.sort.natural,
            ),
            filter,
            size_filter,
            modified_filter,
            created_filter,
            case_sensitive: config_flag(
                matches,
                "case-sensitive",
                "ignore-case",
                config.filter.case_sensitive,
            ),
            refine_filters,
            enable_plugin: matches
                .values_of("enable-plugin")
                .map(|v| v.map(String::from).collect())
                .unwrap_or_default(),
            disable_plugin: matches
                .values_of("disable-plugin")
                .map(|v| v.map(String::from).collect())
                .unwrap_or_default(),
            plugins_dir: matches
                .value_of("plugins-dir")
                .map(PathBuf::from)
                .unwrap_or_else(|| config.plugins_dir.clone()),
            include_dirs: matches.is_present("include-dirs") || config.include_dirs,
            dirs_only: matches.is_present("dirs-only"),
            files_only: matches.is_present("files-only"),
            symlinks_only: matches.is_present("symlinks-only"),
            show_symlinks: matches.is_present("show-symlinks"),
            no_dirs: matches.is_present("no-dirs"),
            no_files: matches.is_present("no-files"),
            no_symlinks: matches.is_present("no-symlinks"),
            dereference_symlinks: matches.is_present("dereference"),
            show_symlink_target: !matches.is_present("no-symlink-target"),
            no_dotfiles: (matches.is_present("no-dotfiles") || config.filter.no_dotfiles)
                && !matches.is_present("all")
                && !matches.is_present("almost-all"),
            dotfiles_only: matches.is_present("dotfiles-only"),
            respect_gitignore: if matches.is_present("respect-gitignore") {
                true
            } else if matches.is_present("no-gitignore") {
                false
            } else {
                config.filter.respect_gitignore || matches.is_present("search")
            },
            permission_format: matches
                .value_of("permission-format")
                .unwrap_or(&config.permission_format)
                .to_string(),
            hide_group: config_flag(
                matches,
                "hide-group",
                "show-group",
                config.formatters.long.hide_group,
            ),
            relative_dates: config_flag(
                matches,
                "relative-dates",
                "absolute-dates",
                config.formatters.long.relative_dates,
            ),
            date_format,
            show_inode: matches.is_present("inode") || configured_column(config, &["inode", "ino"]),
            show_hard_links: matches.is_present("links")
                || configured_column(config, &["links", "hard_links", "hard-links"]),
            show_allocated_size: matches.is_present("allocated-size")
                || configured_column(
                    config,
                    &[
                        "allocated",
                        "allocated_size",
                        "allocated-size",
                        "blocks",
                        "blocksize",
                    ],
                ),
            show_xattrs: matches.is_present("extended")
                || configured_column(config, &["xattrs", "extended"]),
            show_context: matches.is_present("context")
                || configured_column(
                    config,
                    &["context", "security_context", "security-context", "acl"],
                ),
            show_mounts: matches.is_present("mounts")
                || configured_column(config, &["mount", "mounts"]),
            output_mode: {
                let pretty = matches.is_present("pretty");
                if matches.is_present("json") {
                    OutputMode::Json { pretty }
                } else if matches.is_present("ndjson") {
                    OutputMode::Ndjson
                } else if matches.is_present("csv") {
                    OutputMode::Csv
                } else {
                    OutputMode::Human
                }
            },
            command,
            search: matches.value_of("search").map(String::from),
            search_context: matches
                .value_of("search-context")
                .and_then(|s| s.parse().ok())
                .unwrap_or(2),
            search_pipelines,
        })
    }
}

/// `lla config` runs the config command even when `./config` exists. Point
/// out how to list the path instead, since that is what `ls` users expect.
fn warn_if_shadowing_path(name: &str, kind: &str) {
    if std::path::Path::new(name).symlink_metadata().is_ok() && std::io::stderr().is_terminal() {
        eprintln!(
            "{} running the `{name}` {kind}. To list the path, run `lla ./{name}`",
            report::warning("note:")
        );
    }
}

/// Resolves a boolean setting that has a config default plus `--flag` and
/// `--no-flag` style overrides; the last one given on the command line wins.
fn config_flag(matches: &ArgMatches, enable: &str, disable: &str, default: bool) -> bool {
    match (matches.index_of(enable), matches.index_of(disable)) {
        (Some(on), Some(off)) => on > off,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => default,
    }
}

fn configured_column(config: &Config, names: &[&str]) -> bool {
    config
        .formatters
        .long
        .columns
        .iter()
        .chain(config.formatters.table.columns.iter())
        .any(|column| names.iter().any(|name| column.eq_ignore_ascii_case(name)))
}

fn parse_search_pipeline_spec(value: &str) -> Result<SearchPipelineSpec> {
    let parts: Vec<&str> = value.split(':').collect();
    if parts.len() < 2 {
        return Err(LlaError::Parse(format!(
            "Invalid search pipeline '{}'. Use plugin:action[:arg...] syntax.",
            value
        )));
    }

    let plugin = parts[0].trim();
    let action = parts[1].trim();
    if plugin.is_empty() || action.is_empty() {
        return Err(LlaError::Parse(
            "Search pipeline requires both plugin and action names".into(),
        ));
    }

    let mut args = Vec::new();
    for extra in parts.iter().skip(2) {
        let trimmed = extra.trim();
        if !trimmed.is_empty() {
            args.push(trimmed.to_string());
        }
    }

    Ok(SearchPipelineSpec {
        plugin: plugin.to_string(),
        action: action.to_string(),
        args,
    })
}

#[cfg(test)]
mod rich_metadata_tests {
    use super::*;

    #[test]
    fn upgrade_channel_options_are_exclusive_and_keep_the_destination() {
        use crate::installer::ReleaseRequest;

        let config = Config::default();
        for args in [
            vec!["lla", "upgrade", "--channel", "nightly"],
            vec![
                "lla",
                "upgrade",
                "--channel",
                "stable",
                "--version",
                "0.9.3",
            ],
            vec!["lla", "upgrade", "-v", "0.9.3", "--channel", "preview"],
        ] {
            assert!(Args::build_cli(&config).try_get_matches_from(args).is_err());
        }
        let matches = Args::build_cli(&config)
            .try_get_matches_from(["lla", "upgrade", "--channel=preview", "--path", "my lla"])
            .unwrap();
        let Some(Command::Upgrade(options)) =
            Args::from_matches(&matches, &config).unwrap().command
        else {
            panic!("Expected upgrade");
        };
        assert_eq!(options.release, ReleaseRequest::Preview);
        assert_eq!(options.install_path, Some(PathBuf::from("my lla")));
    }

    #[test]
    fn metadata_flags_select_long_view_and_hyperlink_mode() {
        let config = Config::default();
        let matches = Args::build_cli(&config)
            .try_get_matches_from([
                "lla",
                "--inode",
                "--links",
                "--allocated-size",
                "--extended",
                "--context",
                "--mounts",
                "--hyperlink=always",
            ])
            .unwrap();
        let args = Args::from_matches(&matches, &config).unwrap();

        assert!(args.long_format);
        assert!(args.show_inode);
        assert!(args.show_hard_links);
        assert!(args.show_allocated_size);
        assert!(args.show_xattrs);
        assert!(args.show_context);
        assert!(args.show_mounts);
        assert!(args.hyperlinks);
    }

    #[test]
    fn symlink_modes_are_independent() {
        let config = Config::default();
        let matches = Args::build_cli(&config)
            .try_get_matches_from([
                "lla",
                "--show-symlinks",
                "--dereference",
                "--no-symlink-target",
            ])
            .unwrap();
        let args = Args::from_matches(&matches, &config).unwrap();

        assert!(args.show_symlinks);
        assert!(args.dereference_symlinks);
        assert!(!args.show_symlink_target);
    }
}
