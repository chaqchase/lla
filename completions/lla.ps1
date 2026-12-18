
using namespace System.Management.Automation
using namespace System.Management.Automation.Language

Register-ArgumentCompleter -Native -CommandName 'lla' -ScriptBlock {
    param($wordToComplete, $commandAst, $cursorPosition)

    $commandElements = $commandAst.CommandElements
    $command = @(
        'lla'
        for ($i = 1; $i -lt $commandElements.Count; $i++) {
            $element = $commandElements[$i]
            if ($element -isnot [StringConstantExpressionAst] -or
                $element.StringConstantType -ne [StringConstantType]::BareWord -or
                $element.Value.StartsWith('-') -or
                $element.Value -eq $wordToComplete) {
                break
        }
        $element.Value
    }) -join ';'

    $completions = @(switch ($command) {
        'lla' {
            [CompletionResult]::new('--search', 'search', [CompletionResultType]::ParameterName, 'Search file contents with ripgrep for the given pattern')
            [CompletionResult]::new('--search-context', 'search-context', [CompletionResultType]::ParameterName, 'Number of context lines to show before and after matches (default: 2)')
            [CompletionResult]::new('-d', 'd', [CompletionResultType]::ParameterName, 'Set the depth for tree listing (default from config)')
            [CompletionResult]::new('--depth', 'depth', [CompletionResultType]::ParameterName, 'Set the depth for tree listing (default from config)')
            [CompletionResult]::new('--hyperlink', 'hyperlink', [CompletionResultType]::ParameterName, 'Emit OSC 8 file hyperlinks (always, auto, never)')
            [CompletionResult]::new('--color', 'color', [CompletionResultType]::ParameterName, 'Control ANSI colors. Use always for pipes and previews')
            [CompletionResult]::new('-s', 's', [CompletionResultType]::ParameterName, 'Sort files by name, size, or date')
            [CompletionResult]::new('--sort', 'sort', [CompletionResultType]::ParameterName, 'Sort files by name, size, or date')
            [CompletionResult]::new('-f', 'f', [CompletionResultType]::ParameterName, 'Filter files by name or extension')
            [CompletionResult]::new('--filter', 'filter', [CompletionResultType]::ParameterName, 'Filter files by name or extension')
            [CompletionResult]::new('--preset', 'preset', [CompletionResultType]::ParameterName, 'Apply a named filter preset defined in your config')
            [CompletionResult]::new('--size', 'size', [CompletionResultType]::ParameterName, 'Filter by file size (e.g., ''>10M'', ''5K..2G'')')
            [CompletionResult]::new('--modified', 'modified', [CompletionResultType]::ParameterName, 'Filter by modified time (e.g., ''<7d'', ''2023-01-01..2023-12-31'')')
            [CompletionResult]::new('--created', 'created', [CompletionResultType]::ParameterName, 'Filter by creation time using the same syntax as --modified')
            [CompletionResult]::new('--refine', 'refine', [CompletionResultType]::ParameterName, 'Refine a previous listing (or cache) without re-walking the filesystem using additional filters')
            [CompletionResult]::new('--enable-plugin', 'enable-plugin', [CompletionResultType]::ParameterName, 'Enable specific plugins')
            [CompletionResult]::new('--search-pipe', 'search-pipe', [CompletionResultType]::ParameterName, 'After --search finishes, run plugin action(s) on matching files (syntax: plugin:action[:arg...])')
            [CompletionResult]::new('--disable-plugin', 'disable-plugin', [CompletionResultType]::ParameterName, 'Disable specific plugins')
            [CompletionResult]::new('--plugins-dir', 'plugins-dir', [CompletionResultType]::ParameterName, 'Specify the plugins directory')
            [CompletionResult]::new('--permission-format', 'permission-format', [CompletionResultType]::ParameterName, 'Format for displaying permissions (symbolic, octal, binary, verbose, compact)')
            [CompletionResult]::new('--date-format', 'date-format', [CompletionResultType]::ParameterName, 'Format absolute dates in long format using chrono strftime syntax (e.g., ''%Y-%m-%d %H:%M'')')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('-V', 'V', [CompletionResultType]::ParameterName, 'Print version information')
            [CompletionResult]::new('--version', 'version', [CompletionResultType]::ParameterName, 'Print version information')
            [CompletionResult]::new('--license', 'license', [CompletionResultType]::ParameterName, 'Print the MIT license')
            [CompletionResult]::new('--json', 'json', [CompletionResultType]::ParameterName, 'Output a single JSON array')
            [CompletionResult]::new('--ndjson', 'ndjson', [CompletionResultType]::ParameterName, 'Output newline-delimited JSON (one object per line)')
            [CompletionResult]::new('--csv', 'csv', [CompletionResultType]::ParameterName, 'Output CSV with header row')
            [CompletionResult]::new('--pretty', 'pretty', [CompletionResultType]::ParameterName, 'Pretty print JSON (only applies to --json)')
            [CompletionResult]::new('-l', 'l', [CompletionResultType]::ParameterName, 'Use long listing format (overrides config format)')
            [CompletionResult]::new('--long', 'long', [CompletionResultType]::ParameterName, 'Use long listing format (overrides config format)')
            [CompletionResult]::new('-t', 't', [CompletionResultType]::ParameterName, 'Use tree listing format (overrides config format)')
            [CompletionResult]::new('--tree', 'tree', [CompletionResultType]::ParameterName, 'Use tree listing format (overrides config format)')
            [CompletionResult]::new('-T', 'T', [CompletionResultType]::ParameterName, 'Use table listing format (overrides config format)')
            [CompletionResult]::new('--table', 'table', [CompletionResultType]::ParameterName, 'Use table listing format (overrides config format)')
            [CompletionResult]::new('-g', 'g', [CompletionResultType]::ParameterName, 'Use grid listing format (overrides config format)')
            [CompletionResult]::new('--grid', 'grid', [CompletionResultType]::ParameterName, 'Use grid listing format (overrides config format)')
            [CompletionResult]::new('--grid-ignore', 'grid-ignore', [CompletionResultType]::ParameterName, 'Use grid view ignoring terminal width (Warning: output may extend beyond screen width)')
            [CompletionResult]::new('-S', 'S', [CompletionResultType]::ParameterName, 'Show visual representation of file sizes (overrides config format)')
            [CompletionResult]::new('--sizemap', 'sizemap', [CompletionResultType]::ParameterName, 'Show visual representation of file sizes (overrides config format)')
            [CompletionResult]::new('--timeline', 'timeline', [CompletionResultType]::ParameterName, 'Group files by time periods (overrides config format)')
            [CompletionResult]::new('-G', 'G', [CompletionResultType]::ParameterName, 'Show git status and information (overrides config format)')
            [CompletionResult]::new('--git', 'git', [CompletionResultType]::ParameterName, 'Show git status and information (overrides config format)')
            [CompletionResult]::new('-F', 'F', [CompletionResultType]::ParameterName, 'Use interactive fuzzy finder')
            [CompletionResult]::new('--fuzzy', 'fuzzy', [CompletionResultType]::ParameterName, 'Use interactive fuzzy finder')
            [CompletionResult]::new('--dirs', 'dirs', [CompletionResultType]::ParameterName, 'Open the fuzzy finder on folders instead of files (implies -F)')
            [CompletionResult]::new('--contents', 'contents', [CompletionResultType]::ParameterName, 'Open the fuzzy finder searching inside files (implies -F)')
            [CompletionResult]::new('--icons', 'icons', [CompletionResultType]::ParameterName, 'Show icons for files and directories (overrides config setting)')
            [CompletionResult]::new('--no-icons', 'no-icons', [CompletionResultType]::ParameterName, 'Hide icons for files and directories (overrides config setting)')
            [CompletionResult]::new('--no-color', 'no-color', [CompletionResultType]::ParameterName, 'Disable colors (same as --color never)')
            [CompletionResult]::new('-r', 'r', [CompletionResultType]::ParameterName, 'Reverse the sort order')
            [CompletionResult]::new('--sort-reverse', 'sort-reverse', [CompletionResultType]::ParameterName, 'Reverse the sort order')
            [CompletionResult]::new('--sort-dirs-first', 'sort-dirs-first', [CompletionResultType]::ParameterName, 'List directories before files (overrides config setting)')
            [CompletionResult]::new('--no-sort-dirs-first', 'no-sort-dirs-first', [CompletionResultType]::ParameterName, 'Do not list directories before files (overrides config setting)')
            [CompletionResult]::new('--sort-case-sensitive', 'sort-case-sensitive', [CompletionResultType]::ParameterName, 'Enable case-sensitive sorting (overrides config setting)')
            [CompletionResult]::new('--no-sort-case-sensitive', 'no-sort-case-sensitive', [CompletionResultType]::ParameterName, 'Sort case-insensitively (overrides config setting)')
            [CompletionResult]::new('--sort-natural', 'sort-natural', [CompletionResultType]::ParameterName, 'Use natural sorting for numbers (overrides config setting)')
            [CompletionResult]::new('--no-sort-natural', 'no-sort-natural', [CompletionResultType]::ParameterName, 'Disable natural number ordering (overrides config setting)')
            [CompletionResult]::new('-c', 'c', [CompletionResultType]::ParameterName, 'Enable case-sensitive filtering (overrides config setting)')
            [CompletionResult]::new('--case-sensitive', 'case-sensitive', [CompletionResultType]::ParameterName, 'Enable case-sensitive filtering (overrides config setting)')
            [CompletionResult]::new('--ignore-case', 'ignore-case', [CompletionResultType]::ParameterName, 'Match filters case-insensitively (overrides config setting)')
            [CompletionResult]::new('-R', 'R', [CompletionResultType]::ParameterName, 'Use recursive listing format')
            [CompletionResult]::new('--recursive', 'recursive', [CompletionResultType]::ParameterName, 'Use recursive listing format')
            [CompletionResult]::new('--include-dirs', 'include-dirs', [CompletionResultType]::ParameterName, 'Include directory sizes in metadata (recursive and potentially expensive)')
            [CompletionResult]::new('--dirs-only', 'dirs-only', [CompletionResultType]::ParameterName, 'Show only directories')
            [CompletionResult]::new('--files-only', 'files-only', [CompletionResultType]::ParameterName, 'Show only regular files')
            [CompletionResult]::new('--symlinks-only', 'symlinks-only', [CompletionResultType]::ParameterName, 'Show only symbolic links')
            [CompletionResult]::new('--show-symlinks', 'show-symlinks', [CompletionResultType]::ParameterName, 'Include symlinks whose targets match --dirs-only or --files-only')
            [CompletionResult]::new('--no-dirs', 'no-dirs', [CompletionResultType]::ParameterName, 'Hide directories')
            [CompletionResult]::new('--no-files', 'no-files', [CompletionResultType]::ParameterName, 'Hide regular files')
            [CompletionResult]::new('--no-symlinks', 'no-symlinks', [CompletionResultType]::ParameterName, 'Hide symbolic links')
            [CompletionResult]::new('-X', 'X', [CompletionResultType]::ParameterName, 'Display metadata from symbolic-link targets')
            [CompletionResult]::new('--dereference', 'dereference', [CompletionResultType]::ParameterName, 'Display metadata from symbolic-link targets')
            [CompletionResult]::new('--no-symlink-target', 'no-symlink-target', [CompletionResultType]::ParameterName, 'Do not display symbolic-link targets after file names')
            [CompletionResult]::new('--no-dotfiles', 'no-dotfiles', [CompletionResultType]::ParameterName, 'Hide files starting with a dot (overrides config setting)')
            [CompletionResult]::new('-a', 'a', [CompletionResultType]::ParameterName, 'Show all files including dotfiles (overrides no_dotfiles config)')
            [CompletionResult]::new('--all', 'all', [CompletionResultType]::ParameterName, 'Show all files including dotfiles (overrides no_dotfiles config)')
            [CompletionResult]::new('-A', 'A', [CompletionResultType]::ParameterName, 'Show all files including dotfiles except . and .. (overrides no_dotfiles config)')
            [CompletionResult]::new('--almost-all', 'almost-all', [CompletionResultType]::ParameterName, 'Show all files including dotfiles except . and .. (overrides no_dotfiles config)')
            [CompletionResult]::new('--dotfiles-only', 'dotfiles-only', [CompletionResultType]::ParameterName, 'Show only dot files and directories (those starting with a dot)')
            [CompletionResult]::new('--respect-gitignore', 'respect-gitignore', [CompletionResultType]::ParameterName, 'Hide files that match .gitignore (and git exclude) rules')
            [CompletionResult]::new('--no-gitignore', 'no-gitignore', [CompletionResultType]::ParameterName, 'Disable .gitignore filtering even if enabled in config')
            [CompletionResult]::new('--hide-group', 'hide-group', [CompletionResultType]::ParameterName, 'Hide group column in long format')
            [CompletionResult]::new('--show-group', 'show-group', [CompletionResultType]::ParameterName, 'Show the group column in long format (overrides config setting)')
            [CompletionResult]::new('--relative-dates', 'relative-dates', [CompletionResultType]::ParameterName, 'Show relative dates (e.g., ''2h ago'') in long format')
            [CompletionResult]::new('--absolute-dates', 'absolute-dates', [CompletionResultType]::ParameterName, 'Show absolute dates in long format (overrides config setting)')
            [CompletionResult]::new('-i', 'i', [CompletionResultType]::ParameterName, 'Show inode numbers in long format')
            [CompletionResult]::new('--inode', 'inode', [CompletionResultType]::ParameterName, 'Show inode numbers in long format')
            [CompletionResult]::new('-H', 'H', [CompletionResultType]::ParameterName, 'Show hard-link counts in long format')
            [CompletionResult]::new('--links', 'links', [CompletionResultType]::ParameterName, 'Show hard-link counts in long format')
            [CompletionResult]::new('--allocated-size', 'allocated-size', [CompletionResultType]::ParameterName, 'Show allocated filesystem size in long format')
            [CompletionResult]::new('-@', '@', [CompletionResultType]::ParameterName, 'Show extended attribute names and sizes in long format')
            [CompletionResult]::new('--extended', 'extended', [CompletionResultType]::ParameterName, 'Show extended attribute names and sizes in long format')
            [CompletionResult]::new('-Z', 'Z', [CompletionResultType]::ParameterName, 'Show ACL or SELinux security context in long format')
            [CompletionResult]::new('--context', 'context', [CompletionResultType]::ParameterName, 'Show ACL or SELinux security context in long format')
            [CompletionResult]::new('-M', 'M', [CompletionResultType]::ParameterName, 'Show source, mount point, and filesystem in long format')
            [CompletionResult]::new('--mounts', 'mounts', [CompletionResultType]::ParameterName, 'Show source, mount point, and filesystem in long format')
            [CompletionResult]::new('diff', 'diff', [CompletionResultType]::ParameterValue, 'Compare two directories or a directory against a git reference')
            [CompletionResult]::new('jump', 'jump', [CompletionResultType]::ParameterValue, 'Jump to a bookmarked or recent directory')
            [CompletionResult]::new('scan', 'scan', [CompletionResultType]::ParameterValue, 'See what is filling your disk and clean it up')
            [CompletionResult]::new('install', 'install', [CompletionResultType]::ParameterValue, 'Install a plugin')
            [CompletionResult]::new('plugin', 'plugin', [CompletionResultType]::ParameterValue, 'Run actions or inspect Plugin Platform v3 packages')
            [CompletionResult]::new('list-plugins', 'list-plugins', [CompletionResultType]::ParameterValue, 'List all available plugins')
            [CompletionResult]::new('use', 'use', [CompletionResultType]::ParameterValue, 'Interactive plugin manager')
            [CompletionResult]::new('init', 'init', [CompletionResultType]::ParameterValue, 'Initialize the configuration file')
            [CompletionResult]::new('config', 'config', [CompletionResultType]::ParameterValue, 'View or modify configuration')
            [CompletionResult]::new('update', 'update', [CompletionResultType]::ParameterValue, 'Update installed plugins')
            [CompletionResult]::new('upgrade', 'upgrade', [CompletionResultType]::ParameterValue, 'Upgrade the lla CLI to the latest (or specified) release')
            [CompletionResult]::new('clean', 'clean', [CompletionResultType]::ParameterValue, 'This command will clean up invalid plugins')
            [CompletionResult]::new('shortcut', 'shortcut', [CompletionResultType]::ParameterValue, 'Manage command shortcuts')
            [CompletionResult]::new('completion', 'completion', [CompletionResultType]::ParameterValue, 'Generate shell completion scripts')
            [CompletionResult]::new('shell-init', 'shell-init', [CompletionResultType]::ParameterValue, 'Print shell functions: j (jump) and lcd (pick a folder and cd into it)')
            [CompletionResult]::new('theme', 'theme', [CompletionResultType]::ParameterValue, 'Interactive theme manager')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'lla;diff' {
            [CompletionResult]::new('--git-ref', 'git-ref', [CompletionResultType]::ParameterName, 'Git reference to compare against (default: HEAD)')
            [CompletionResult]::new('--git', 'git', [CompletionResultType]::ParameterName, 'Compare the directory against a git reference instead of another directory')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;jump' {
            [CompletionResult]::new('--add', 'add', [CompletionResultType]::ParameterName, 'Add a directory to bookmarks')
            [CompletionResult]::new('--remove', 'remove', [CompletionResultType]::ParameterName, 'Remove a directory from bookmarks')
            [CompletionResult]::new('--shell', 'shell', [CompletionResultType]::ParameterName, 'Override shell detection for setup (bash|zsh|fish)')
            [CompletionResult]::new('--list', 'list', [CompletionResultType]::ParameterName, 'List bookmarks and history')
            [CompletionResult]::new('--clear-history', 'clear-history', [CompletionResultType]::ParameterName, 'Clear directory history')
            [CompletionResult]::new('--setup', 'setup', [CompletionResultType]::ParameterName, 'Setup shell integration for seamless directory jumping')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;scan' {
            [CompletionResult]::new('--top', 'top', [CompletionResultType]::ParameterName, 'How many items to list per section in the summary (default: 10)')
            [CompletionResult]::new('--report', 'report', [CompletionResultType]::ParameterName, 'Print a summary instead of opening the interactive view')
            [CompletionResult]::new('--json', 'json', [CompletionResultType]::ParameterName, 'Print the results as JSON')
            [CompletionResult]::new('--no-duplicates', 'no-duplicates', [CompletionResultType]::ParameterName, 'Skip looking for duplicate files after the scan')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;install' {
            [CompletionResult]::new('--git', 'git', [CompletionResultType]::ParameterName, 'Install a plugin from a GitHub repository URL')
            [CompletionResult]::new('--dir', 'dir', [CompletionResultType]::ParameterName, 'Install a plugin from a local directory')
            [CompletionResult]::new('--prebuilt', 'prebuilt', [CompletionResultType]::ParameterName, 'Install plugins from the latest prebuilt release (default)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;plugin' {
            [CompletionResult]::new('-n', 'n', [CompletionResultType]::ParameterName, 'Name of the plugin (alternative to positional)')
            [CompletionResult]::new('--name', 'name', [CompletionResultType]::ParameterName, 'Name of the plugin (alternative to positional)')
            [CompletionResult]::new('-a', 'a', [CompletionResultType]::ParameterName, 'Action to perform (alternative to positional)')
            [CompletionResult]::new('--action', 'action', [CompletionResultType]::ParameterName, 'Action to perform (alternative to positional)')
            [CompletionResult]::new('-r', 'r', [CompletionResultType]::ParameterName, 'Arguments for the plugin action (alternative to positional)')
            [CompletionResult]::new('--args', 'args', [CompletionResultType]::ParameterName, 'Arguments for the plugin action (alternative to positional)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('run', 'run', [CompletionResultType]::ParameterValue, 'Run a typed plugin action')
            [CompletionResult]::new('migrate', 'migrate', [CompletionResultType]::ParameterValue, 'Migrate official v1/v2 plugins to API v3')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'lla;plugin;run' {
            [CompletionResult]::new('--output', 'output', [CompletionResultType]::ParameterName, 'output')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;plugin;migrate' {
            [CompletionResult]::new('--prebuilt', 'prebuilt', [CompletionResultType]::ParameterName, 'Use the official 0.6.0 prebuilt plugin bundle')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;plugin;help' {
            break
        }
        'lla;list-plugins' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;use' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;init' {
            [CompletionResult]::new('--default', 'default', [CompletionResultType]::ParameterName, 'Write the default config without launching the wizard')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;config' {
            [CompletionResult]::new('--set', 'set', [CompletionResultType]::ParameterName, 'Set a configuration value (e.g., --set plugins_dir /new/path)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('show-effective', 'show-effective', [CompletionResultType]::ParameterValue, 'Show the merged config (global + nearest .lla.toml)')
            [CompletionResult]::new('diff', 'diff', [CompletionResultType]::ParameterValue, 'Compare config overrides against defaults')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'lla;config;show-effective' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;config;diff' {
            [CompletionResult]::new('--default', 'default', [CompletionResultType]::ParameterName, 'Diff against the built-in defaults')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;config;help' {
            break
        }
        'lla;update' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;upgrade' {
            [CompletionResult]::new('-v', 'v', [CompletionResultType]::ParameterName, 'Upgrade to a specific release tag (defaults to the latest release)')
            [CompletionResult]::new('--version', 'version', [CompletionResultType]::ParameterName, 'Upgrade to a specific release tag (defaults to the latest release)')
            [CompletionResult]::new('--path', 'path', [CompletionResultType]::ParameterName, 'Install location for the lla binary (defaults to the current executable path)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;clean' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('add', 'add', [CompletionResultType]::ParameterValue, 'Add a new shortcut')
            [CompletionResult]::new('create', 'create', [CompletionResultType]::ParameterValue, 'Interactively create a new shortcut')
            [CompletionResult]::new('remove', 'remove', [CompletionResultType]::ParameterValue, 'Remove a shortcut')
            [CompletionResult]::new('export', 'export', [CompletionResultType]::ParameterValue, 'Export shortcuts to a file')
            [CompletionResult]::new('import', 'import', [CompletionResultType]::ParameterValue, 'Import shortcuts from a file')
            [CompletionResult]::new('list', 'list', [CompletionResultType]::ParameterValue, 'List all shortcuts')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'lla;shortcut;add' {
            [CompletionResult]::new('-d', 'd', [CompletionResultType]::ParameterName, 'Optional description of the shortcut')
            [CompletionResult]::new('--description', 'description', [CompletionResultType]::ParameterName, 'Optional description of the shortcut')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;create' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;remove' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;export' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;import' {
            [CompletionResult]::new('--merge', 'merge', [CompletionResultType]::ParameterName, 'Merge with existing shortcuts (skip conflicts)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;list' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shortcut;help' {
            break
        }
        'lla;completion' {
            [CompletionResult]::new('-p', 'p', [CompletionResultType]::ParameterName, 'Custom installation path for the completion script')
            [CompletionResult]::new('--path', 'path', [CompletionResultType]::ParameterName, 'Custom installation path for the completion script')
            [CompletionResult]::new('-o', 'o', [CompletionResultType]::ParameterName, 'Output path for the completion script (prints to stdout if not specified)')
            [CompletionResult]::new('--output', 'output', [CompletionResultType]::ParameterName, 'Output path for the completion script (prints to stdout if not specified)')
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;shell-init' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;theme' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('pull', 'pull', [CompletionResultType]::ParameterValue, 'Pull and install themes from the official repository')
            [CompletionResult]::new('install', 'install', [CompletionResultType]::ParameterValue, 'Install theme(s) from a file or directory')
            [CompletionResult]::new('preview', 'preview', [CompletionResultType]::ParameterValue, 'Preview a theme using sample output')
            [CompletionResult]::new('help', 'help', [CompletionResultType]::ParameterValue, 'Print this message or the help of the given subcommand(s)')
            break
        }
        'lla;theme;pull' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;theme;install' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;theme;preview' {
            [CompletionResult]::new('-h', 'h', [CompletionResultType]::ParameterName, 'Print help information')
            [CompletionResult]::new('--help', 'help', [CompletionResultType]::ParameterName, 'Print help information')
            break
        }
        'lla;theme;help' {
            break
        }
        'lla;help' {
            break
        }
    })

    $completions.Where{ $_.CompletionText -like "$wordToComplete*" } |
        Sort-Object -Property ListItemText
}
