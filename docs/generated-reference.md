# Built-in commands and options

Generated from the built-in help. Run `lla --help` to check the installed version.

## lla

```text
USAGE:
    lla [OPTIONS] [directory]... [SUBCOMMAND]

ARGS:
    <directory>...    The directories or files to list [default: .]

OPTIONS:
    -@, --extended
            Show extended attribute names and sizes in long format

    -a, --all
            Show all files including dotfiles (overrides no_dotfiles config)

    -A, --almost-all
            Show all files including dotfiles except . and .. (overrides no_dotfiles config)

        --absolute-dates
            Show absolute dates in long format (overrides config setting)

        --allocated-size
            Show allocated filesystem size in long format

        --builtin
            Use a built-in command instead of a shortcut

    -c, --case-sensitive
            Enable case-sensitive filtering (overrides config setting)

        --changed
            Select Git changes, including untracked files

        --color <WHEN>
            Control ANSI colors. Use always for pipes and previews [default: auto] [possible values:
            auto, always, never]

        --contents
            Open the fuzzy finder searching inside files (implies -F)

        --created <created>
            Filter by creation time using the same syntax as --modified

        --csv
            Output CSV with header row

    -d, --depth <depth>
            Set the depth for tree listing (default from config)

        --date-format <date-format>
            Format absolute dates in long format using strftime syntax (e.g., '%Y-%m-%d %H:%M')

        --dirs
            Open the fuzzy finder on folders instead of files (implies -F)

        --dirs-only
            Show only directories

        --disable-plugin <disable-plugin>
            Disable a plugin for this invocation (repeatable)

        --dotfiles-only
            Show only dot files and directories (those starting with a dot)

        --enable-plugin <enable-plugin>
            Enable a plugin for this invocation (repeatable)

        --explore
            Browse folders, preview and manage files interactively

    -f, --filter <filter>
            Filter files by name or extension

    -F, --fuzzy
            Use interactive fuzzy finder

        --files-only
            Show only regular files

    -g, --grid
            Use grid listing format (overrides config format)

    -G, --git
            Show git status and information (overrides config format)

        --grid-ignore
            Use grid view ignoring terminal width (Warning: output may extend beyond screen width)

    -h, --help
            Print help information

    -H, --links
            Show hard-link counts in long format

        --hide-group
            Hide group column in long format

        --hyperlink [<WHEN>...]
            Emit OSC 8 file hyperlinks (always, auto, never) [possible values: always, auto,
            automatic, never]

    -i, --inode
            Show inode numbers in long format

        --icons
            Show icons for files and directories (overrides config setting)

        --ignore-case
            Match filters case-insensitively (overrides config setting)

        --include-dirs
            Include directory sizes in metadata (recursive and potentially expensive)

        --json
            List as one JSON array. With --search, stream ripgrep events

    -l, --long
            Use long listing format (overrides config format)

        --license
            Print the MIT license

    -M, --mounts
            Show source, mount point, and filesystem in long format

        --modified <modified>
            Filter by modified time (e.g., '<7d', '2023-01-01..2023-12-31')

        --ndjson
            Output newline-delimited JSON (one object per line)

        --no-color
            Disable colors (same as --color never)

        --no-dirs
            Hide directories

        --no-dotfiles
            Hide files starting with a dot (overrides config setting)

        --no-files
            Hide regular files

        --no-gitignore
            Disable .gitignore filtering even if enabled in config

        --no-icons
            Hide icons for files and directories (overrides config setting)

        --no-sort-case-sensitive
            Sort case-insensitively (overrides config setting)

        --no-sort-dirs-first
            Do not list directories before files (overrides config setting)

        --no-sort-natural
            Disable natural number ordering (overrides config setting)

        --no-symlink-target
            Do not display symbolic-link targets after file names

        --no-symlinks
            Hide symbolic links

        --permission-format <permission-format>
            Format for displaying permissions (symbolic, octal, binary, verbose, compact) [default:
            symbolic] [possible values: symbolic, octal, binary, verbose, compact]

        --plugins-dir <plugins-dir>
            Specify the plugins directory

        --preset <preset>
            Apply a named filter preset defined in your config

        --pretty
            Pretty print JSON (only applies to --json)

        --print0
            Write selected paths separated by NUL

    -r, --sort-reverse
            Reverse the sort order

    -R, --recursive
            Use recursive listing format

        --refine <refine>
            Apply an additional filter to this listing

        --relative-dates
            Show relative dates (e.g., '2h ago') in long format

        --respect-gitignore
            Hide files that match .gitignore (and git exclude) rules

    -s, --sort <sort>
            Sort files by name, size, date or a sortable plugin field [default: name]

    -S, --sizemap
            Show visual representation of file sizes (overrides config format)

        --search <search>
            Search file contents with ripgrep for the given pattern

        --search-context <search-context>
            Number of context lines to show before and after matches (default: 2)

        --search-pipe <search-pipe>
            After --search finishes, run plugin action(s) on matching files (syntax:
            plugin:action[:arg...])

        --show-group
            Show the group column in long format (overrides config setting)

        --show-symlinks
            Include symlinks whose targets match --dirs-only or --files-only

        --since <since>
            Compare changes against a Git reference

        --size <size>
            Filter by file size (e.g., '>10M', '5K..2G')

        --sort-case-sensitive
            Enable case-sensitive sorting (overrides config setting)

        --sort-dirs-first
            List directories before files (overrides config setting)

        --sort-natural
            Use natural sorting for numbers (overrides config setting)

        --strict
            Fail on incomplete traversal, including safety limits

        --symlinks-only
            Show only symbolic links

    -t, --tree
            Use tree listing format (overrides config format)

    -T, --table
            Use table listing format (overrides config format)

        --timeline
            Group files by time periods (overrides config format)

    -V, --version
            Print version information

        --watch
            Refresh listings on changes, or stream --ndjson events

        --where <EXPR>
            Filter by a plugin field, e.g. 'change_risk_score >= 70'

    -X, --dereference
            Display metadata from symbolic-link targets

    -Z, --context
            Show ACL or SELinux security context in long format

SUBCOMMANDS:
    clean           This command will clean up invalid plugins
    completion      Generate shell completion scripts
    config          View or modify configuration
    diff            Compare two directories or a directory against a git reference
    doctor          Inspect setup and dependencies without changing settings
    help            Print this message or the help of the given subcommand(s)
    init            Initialize the configuration file
    install         Install a plugin
    jump            Jump to a bookmarked or recent directory
    list-plugins    List all available plugins
    plugin          Run actions or inspect Plugin Platform v3 packages
    project         Summarize dependencies, toolchains, Git and storage
    scan            See what is filling your disk and clean it up
    shell-init      Print shell functions: j (jump) and lcd (pick a folder and cd into it)
    shortcut        Manage command shortcuts
    snapshot        Save or compare directory inventories outside Git
    theme           Interactive theme manager
    update          Update installed plugins
    upgrade         Upgrade lla or switch between stable and preview releases
    use             Interactive plugin manager
```

## lla clean

```text
USAGE:
    lla clean

OPTIONS:
    -h, --help    Print help information
```

## lla completion

```text
USAGE:
    lla completion [OPTIONS] <shell>

ARGS:
    <shell>    Target shell [possible values: bash, fish, zsh, powershell, elvish]

OPTIONS:
    -h, --help               Print help information
    -o, --output <output>    Output path for the completion script (prints to stdout if not
                             specified)
    -p, --path <path>        Custom installation path for the completion script
```

## lla config

```text
USAGE:
    lla config [OPTIONS] [SUBCOMMAND]

OPTIONS:
    -h, --help                 Print help information
        --set <KEY> <VALUE>    Set a configuration value (e.g., --set plugins_dir /new/path)

SUBCOMMANDS:
    diff              Compare config overrides against defaults
    help              Print this message or the help of the given subcommand(s)
    show-effective    Show the merged config (global + nearest .lla.toml)
```

## lla config diff

```text
USAGE:
    lla config diff [OPTIONS] --default

OPTIONS:
        --default    Diff against the built-in defaults
        --exact      Compare contents of equal-sized files
    -h, --help       Print help information
```

## lla config show-effective

```text
USAGE:
    lla config show-effective

OPTIONS:
    -h, --help    Print help information
```

## lla diff

```text
USAGE:
    lla diff [OPTIONS] <left> [right]

ARGS:
    <left>     Base directory to compare
    <right>    Directory to compare against

OPTIONS:
        --exact                Compare contents of equal-sized files
        --git                  Compare the directory against a git reference instead of another
                               directory
        --git-ref <git-ref>    Git reference to compare against (default: HEAD)
    -h, --help                 Print help information
```

## lla doctor

```text
USAGE:
    lla doctor [OPTIONS]

OPTIONS:
    -h, --help    Print help information
        --json    Print diagnostic records as JSON
```

## lla init

```text
USAGE:
    lla init [OPTIONS]

OPTIONS:
        --default    Write the default config without launching the wizard
    -h, --help       Print help information
```

## lla install

```text
USAGE:
    lla install [OPTIONS] [plugin]...

ARGS:
    <plugin>...    Install only the named plugins

OPTIONS:
        --all          Explicitly install every plugin in the selected source
        --dir <dir>    Install a plugin from a local directory
        --git <git>    Install a plugin from a GitHub repository URL
    -h, --help         Print help information
        --prebuilt     Install prebuilt plugins for this release channel (default)
```

## lla jump

```text
USAGE:
    lla jump [OPTIONS] [query]

ARGS:
    <query>    Filter bookmarks and history

OPTIONS:
        --add <add>          Add a directory to bookmarks
        --clear-history      Clear directory history
    -h, --help               Print help information
        --list               List bookmarks and history
        --remove <remove>    Remove a directory from bookmarks
        --setup              Setup shell integration for seamless directory jumping
        --shell <shell>      Override shell detection for setup (bash|zsh|fish) [possible values:
                             bash, zsh, fish]
```

## lla list-plugins

```text
USAGE:
    lla list-plugins

OPTIONS:
    -h, --help    Print help information
```

## lla plugin

```text
USAGE:
    lla plugin [OPTIONS] [ARGS] [SUBCOMMAND]

ARGS:
    <plugin_name>       Plugin name, or doctor/info/permissions
    <plugin_action>     Action to perform
    <plugin_args>...    Arguments for the plugin action

OPTIONS:
    -a, --action <action>    Action to perform (alternative to positional)
    -h, --help               Print help information
    -n, --name <name>        Name of the plugin (alternative to positional)
    -r, --args <args>...     Arguments for the plugin action (alternative to positional)

SUBCOMMANDS:
    doctor         Load plugins and check their runtime contracts
    fields         List typed plugin fields available for --sort and --where
    help           Print this message or the help of the given subcommand(s)
    info           Inspect an installed package without running plugin code
    migrate        Migrate official v1/v2 plugins to API v3
    permissions    Show declared permissions without running plugin code
    remove         Remove a managed plugin package and retain its data
    run            Run a typed plugin action
    search         Search the bundled and installed plugin catalogs offline
```

## lla plugin doctor

```text
USAGE:
    lla plugin doctor

OPTIONS:
    -h, --help    Print help information
```

## lla plugin fields

```text
USAGE:
    lla plugin fields

OPTIONS:
    -h, --help    Print help information
```

## lla plugin info

```text
USAGE:
    lla plugin info <plugin>

ARGS:
    <plugin>

OPTIONS:
    -h, --help    Print help information
```

## lla plugin migrate

```text
USAGE:
    lla plugin migrate --prebuilt

OPTIONS:
    -h, --help        Print help information
        --prebuilt    Use the official prebuilt plugin bundle
```

## lla plugin permissions

```text
USAGE:
    lla plugin permissions <plugin>

ARGS:
    <plugin>

OPTIONS:
    -h, --help    Print help information
```

## lla plugin remove

```text
USAGE:
    lla plugin remove <plugin>

ARGS:
    <plugin>

OPTIONS:
    -h, --help    Print help information
```

## lla plugin run

```text
USAGE:
    lla plugin run [OPTIONS] <plugin> <action> [-- <action_arguments>...]

ARGS:
    <plugin>
    <action>
    <action_arguments>...

OPTIONS:
    -h, --help               Print help information
        --output <output>    [default: human] [possible values: human, json, ndjson, csv]
```

## lla plugin search

```text
USAGE:
    lla plugin search [term]

ARGS:
    <term>

OPTIONS:
    -h, --help    Print help information
```

## lla project

```text
USAGE:
    lla project [OPTIONS] [path]

ARGS:
    <path>    [default: .]

OPTIONS:
    -h, --help    Print help information
        --json    Show project data as JSON
```

## lla scan

```text
USAGE:
    lla scan [OPTIONS] [path]

ARGS:
    <path>
            Folder to scan instead of your home folder

OPTIONS:
        --baselines
            List local disk usage baselines

        --clear-baselines
            Clear managed usage baselines, keeping recovery data

        --compare <ID_OR_FILE>
            Compare this scan with a saved usage baseline

    -h, --help
            Print help information

        --history
            Show cleanup results and available restore IDs

        --json
            Print the results as JSON

        --no-duplicates
            Skip duplicate verification

        --pin <PATH>
            Protect a path during this scan (repeatable)

        --pins
            List persistent protections

        --protect <PATH>
            Persistently protect a file or folder

        --quarantine
            Use managed quarantine instead of system Trash for d

        --remember
            Save a managed baseline for this scan

        --report
            Print a summary instead of opening the interactive view

        --restore <ID>
            Restore a managed quarantine item without overwriting

        --retain <N>
            Keep the newest N managed baselines (default: 10)

        --save <FILE>
            Save uncapped usage totals to a new file

        --top <N>
            Limit each summary section (default: 10)

        --unprotect <PATH>
            Remove a persistent pin
```

## lla shell-init

```text
USAGE:
    lla shell-init <shell>

ARGS:
    <shell>    Target shell [possible values: bash, zsh, fish, powershell]

OPTIONS:
    -h, --help    Print help information
```

## lla shortcut

```text
USAGE:
    lla shortcut [SUBCOMMAND]

OPTIONS:
    -h, --help    Print help information

SUBCOMMANDS:
    add       Add a new shortcut
    create    Interactively create a new shortcut
    export    Export shortcuts to a file
    help      Print this message or the help of the given subcommand(s)
    import    Import shortcuts from a file
    list      List all shortcuts
    remove    Remove a shortcut
```

## lla shortcut add

```text
USAGE:
    lla shortcut add [OPTIONS] <name> <plugin> <action>

ARGS:
    <name>      Name of the shortcut
    <plugin>    Plugin name
    <action>    Plugin action

OPTIONS:
    -d, --description <description>    Optional description of the shortcut
    -h, --help                         Print help information
```

## lla shortcut create

```text
USAGE:
    lla shortcut create

OPTIONS:
    -h, --help    Print help information
```

## lla shortcut export

```text
USAGE:
    lla shortcut export [output]

ARGS:
    <output>    Output file path (defaults to stdout)

OPTIONS:
    -h, --help    Print help information
```

## lla shortcut import

```text
USAGE:
    lla shortcut import [OPTIONS] <file>

ARGS:
    <file>    File path to import from

OPTIONS:
    -h, --help     Print help information
        --merge    Merge with existing shortcuts (skip conflicts)
```

## lla shortcut list

```text
USAGE:
    lla shortcut list

OPTIONS:
    -h, --help    Print help information
```

## lla shortcut remove

```text
USAGE:
    lla shortcut remove <name>

ARGS:
    <name>    Name of the shortcut to remove

OPTIONS:
    -h, --help    Print help information
```

## lla snapshot

```text
USAGE:
    lla snapshot <SUBCOMMAND>

OPTIONS:
    -h, --help    Print help information

SUBCOMMANDS:
    diff    Compare an inventory with a directory or another snapshot
    help    Print this message or the help of the given subcommand(s)
    save    Save metadata, optionally including content hashes
```

## lla snapshot diff

```text
USAGE:
    lla snapshot diff [OPTIONS] <before> [after]

ARGS:
    <before>
    <after>     [default: .]

OPTIONS:
    -h, --help    Print help information
        --json    Print a JSON summary
```

## lla snapshot save

```text
USAGE:
    lla snapshot save [OPTIONS] --output <output> [root]

ARGS:
    <root>    [default: .]

OPTIONS:
    -h, --help               Print help information
        --hash               Read and hash regular files
        --json               Print a JSON summary
    -o, --output <output>
```

## lla theme

```text
USAGE:
    lla theme [SUBCOMMAND]

OPTIONS:
    -h, --help    Print help information

SUBCOMMANDS:
    help       Print this message or the help of the given subcommand(s)
    install    Install theme(s) from a file or directory
    preview    Preview a theme using sample output
    pull       Pull and install themes from the official repository
```

## lla theme install

```text
USAGE:
    lla theme install <path>

ARGS:
    <path>    Path to theme file or directory containing themes

OPTIONS:
    -h, --help    Print help information
```

## lla theme preview

```text
USAGE:
    lla theme preview <name>

ARGS:
    <name>    Name of the theme to preview

OPTIONS:
    -h, --help    Print help information
```

## lla theme pull

```text
USAGE:
    lla theme pull

OPTIONS:
    -h, --help    Print help information
```

## lla update

```text
USAGE:
    lla update [name]

ARGS:
    <name>    Name of the plugin to update (updates all if not specified)

OPTIONS:
    -h, --help    Print help information
```

## lla upgrade

```text
USAGE:
    lla upgrade [OPTIONS]

OPTIONS:
        --channel <channel>    Choose a channel (defaults to the running build's channel) [possible
                               values: stable, preview]
    -h, --help                 Print help information
        --path <path>          Install location for the lla binary (defaults to the current
                               executable path)
    -v, --version <version>    Install an exact release tag instead of selecting a channel
```

## lla use

```text
USAGE:
    lla use

OPTIONS:
    -h, --help    Print help information
```

## Bundled providers

| Package | Runtime | Purpose | Query fields |
| --- | --- | --- | --- |
| `activity_history` | native | Add Git-backed file activity history to timeline listings | `activity_commits`, `activity_last_commit`, `activity_author`, `activity_commit`, `activity_days_since` |
| `brew` | native | Manage Homebrew packages | — |
| `categorizer` | native | Categorize files from extensions and metadata | `category`, `subcategory` |
| `change_risk` | native | Estimate per-file change risk from size, complexity, Git churn, and worktree state | `change_risk_level`, `change_risk_score`, `change_churn`, `change_commits`, `change_risk_reasons` |
| `code_complexity` | native | Analyze source-code complexity | `complexity_metrics`, `cyclomatic_complexity` |
| `code_snippet_extractor` | native | Extract and manage tagged code snippets | `snippet_count` |
| `dirs_meta` | native | Calculate directory counts and sizes | `dir_file_count`, `dir_subdir_count`, `dir_total_size` |
| `duplicate_file_detector` | native | Detect files with identical content | `has_duplicates`, `is_duplicate`, `original_path` |
| `file_copier` | native | Interactively copy files and directories | — |
| `file_hash` | native | Calculate file hashes | `sha1`, `sha256` |
| `file_meta` | native | Expose detailed filesystem metadata | `size`, `modified`, `permissions` |
| `file_mover` | native | Interactively move files and directories | — |
| `file_organizer` | native | Organize files using configurable strategies | — |
| `file_remover` | native | Interactively trash files by default with explicit permanent deletion | — |
| `file_tagger` | native | Attach and query user-defined file tags | `tags` |
| `flush_dns` | native | Flush the operating system DNS cache | — |
| `folder_cleaner` | native | Plan, quarantine and restore generated-folder cleanup | — |
| `git_status` | native | Expose repository and per-entry Git status | `git_status`, `git_branch`, `git_staged`, `git_modified` |
| `google_meet` | native | Create and manage Google Meet links | — |
| `google_search` | native | Search Google with suggestions and history | — |
| `hackernews` | native | Browse Hacker News stories and discussions | — |
| `jwt` | native | Decode and inspect JSON Web Tokens | — |
| `keyword_search` | native | Search selected file contents for keywords | `keyword_matches` |
| `kill_process` | native | Inspect and terminate operating-system processes | — |
| `last_git_commit` | native | Expose the last Git commit for each entry | `commit_hash`, `commit_author`, `commit_time` |
| `media_inspector` | native | Inspect MIME, dimensions, EXIF, duration, codecs, and bitrate | `mime_type`, `media_kind`, `media_width`, `media_height`, `duration_ms`, `codecs`, `bitrate_bps`, `exif` |
| `npm` | native | Search npm packages and inspect bundle size | — |
| `preview` | native | Preview source text, Markdown, images, and archives in the terminal | `preview_kind`, `preview_backend` |
| `project_context` | native | Detect project type, toolchains, dependency locks, artifacts, and repository health | `project_type`, `project_root`, `project_health`, `project_issues`, `lockfile_state`, `build_artifacts`, `toolchains`, `repository_state`, `git_branch` |
| `reclaimable_space` | native | Identify generated, cached, and temporary files that can be reclaimed | `reclaimable_bytes`, `reclaim_reason`, `reclaim_confidence` |
| `remove_paywall` | native | Create archival and reader links for URLs | — |
| `security_audit` | native | Audit unsafe permissions, privileged bits, risky symlinks, and exposed secrets | `security_risk`, `security_score`, `security_findings`, `suspicious_symlink`, `secret_exposed` |
| `sizeviz` | native | Visualize file sizes | `size` |
| `speed_test` | native | Measure network latency and throughput | — |
| `trash` | native | Cross-platform recoverable deletion with restore support | `trashable`, `trash_state` |
| `tree_summary` | native | Add recursive directory totals to tree listings | `tree_file_count`, `tree_directory_count`, `tree_total_bytes` |
| `youtube` | native | Search and open YouTube videos | — |
