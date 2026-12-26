
use builtin;
use str;

set edit:completion:arg-completer[lla] = {|@words|
    fn spaces {|n|
        builtin:repeat $n ' ' | str:join ''
    }
    fn cand {|text desc|
        edit:complex-candidate $text &display=$text' '(spaces (- 14 (wcswidth $text)))$desc
    }
    var command = 'lla'
    for word $words[1..-1] {
        if (str:has-prefix $word '-') {
            break
        }
        set command = $command';'$word
    }
    var completions = [
        &'lla'= {
            cand --since 'Compare changes against a Git reference'
            cand --where 'Filter by a plugin field, e.g. ''change_risk_score >= 70'''
            cand --search 'Search file contents with ripgrep for the given pattern'
            cand --search-context 'Number of context lines to show before and after matches (default: 2)'
            cand -d 'Set the depth for tree listing (default from config)'
            cand --depth 'Set the depth for tree listing (default from config)'
            cand --hyperlink 'Emit OSC 8 file hyperlinks (always, auto, never)'
            cand --color 'Control ANSI colors. Use always for pipes and previews'
            cand -s 'Sort files by name, size, date or a sortable plugin field'
            cand --sort 'Sort files by name, size, date or a sortable plugin field'
            cand -f 'Filter files by name or extension'
            cand --filter 'Filter files by name or extension'
            cand --preset 'Apply a named filter preset defined in your config'
            cand --size 'Filter by file size (e.g., ''>10M'', ''5K..2G'')'
            cand --modified 'Filter by modified time (e.g., ''<7d'', ''2023-01-01..2023-12-31'')'
            cand --created 'Filter by creation time using the same syntax as --modified'
            cand --refine 'Apply an additional filter to this listing'
            cand --enable-plugin 'Enable a plugin for this invocation (repeatable)'
            cand --search-pipe 'After --search finishes, run plugin action(s) on matching files (syntax: plugin:action[:arg...])'
            cand --disable-plugin 'Disable a plugin for this invocation (repeatable)'
            cand --plugins-dir 'Specify the plugins directory'
            cand --permission-format 'Format for displaying permissions (symbolic, octal, binary, verbose, compact)'
            cand --date-format 'Format absolute dates in long format using strftime syntax (e.g., ''%Y-%m-%d %H:%M'')'
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand -V 'Print version information'
            cand --version 'Print version information'
            cand --license 'Print the MIT license'
            cand --changed 'Select Git changes, including untracked files'
            cand --explore 'Browse folders, preview and manage files interactively'
            cand --watch 'Refresh listings on changes, or stream --ndjson events'
            cand --strict 'Fail on incomplete traversal, including safety limits'
            cand --print0 'Write selected paths separated by NUL'
            cand --builtin 'Use a built-in command instead of a shortcut'
            cand --json 'List as one JSON array. With --search, stream ripgrep events'
            cand --ndjson 'Output newline-delimited JSON (one object per line)'
            cand --csv 'Output CSV with header row'
            cand --pretty 'Pretty print JSON (only applies to --json)'
            cand -l 'Use long listing format (overrides config format)'
            cand --long 'Use long listing format (overrides config format)'
            cand -t 'Use tree listing format (overrides config format)'
            cand --tree 'Use tree listing format (overrides config format)'
            cand -T 'Use table listing format (overrides config format)'
            cand --table 'Use table listing format (overrides config format)'
            cand -g 'Use grid listing format (overrides config format)'
            cand --grid 'Use grid listing format (overrides config format)'
            cand --grid-ignore 'Use grid view ignoring terminal width (Warning: output may extend beyond screen width)'
            cand -S 'Show visual representation of file sizes (overrides config format)'
            cand --sizemap 'Show visual representation of file sizes (overrides config format)'
            cand --timeline 'Group files by time periods (overrides config format)'
            cand -G 'Show git status and information (overrides config format)'
            cand --git 'Show git status and information (overrides config format)'
            cand -F 'Use interactive fuzzy finder'
            cand --fuzzy 'Use interactive fuzzy finder'
            cand --dirs 'Open the fuzzy finder on folders instead of files (implies -F)'
            cand --contents 'Open the fuzzy finder searching inside files (implies -F)'
            cand --icons 'Show icons for files and directories (overrides config setting)'
            cand --no-icons 'Hide icons for files and directories (overrides config setting)'
            cand --no-color 'Disable colors (same as --color never)'
            cand -r 'Reverse the sort order'
            cand --sort-reverse 'Reverse the sort order'
            cand --sort-dirs-first 'List directories before files (overrides config setting)'
            cand --no-sort-dirs-first 'Do not list directories before files (overrides config setting)'
            cand --sort-case-sensitive 'Enable case-sensitive sorting (overrides config setting)'
            cand --no-sort-case-sensitive 'Sort case-insensitively (overrides config setting)'
            cand --sort-natural 'Use natural sorting for numbers (overrides config setting)'
            cand --no-sort-natural 'Disable natural number ordering (overrides config setting)'
            cand -c 'Enable case-sensitive filtering (overrides config setting)'
            cand --case-sensitive 'Enable case-sensitive filtering (overrides config setting)'
            cand --ignore-case 'Match filters case-insensitively (overrides config setting)'
            cand -R 'Use recursive listing format'
            cand --recursive 'Use recursive listing format'
            cand --include-dirs 'Include directory sizes in metadata (recursive and potentially expensive)'
            cand --dirs-only 'Show only directories'
            cand --files-only 'Show only regular files'
            cand --symlinks-only 'Show only symbolic links'
            cand --show-symlinks 'Include symlinks whose targets match --dirs-only or --files-only'
            cand --no-dirs 'Hide directories'
            cand --no-files 'Hide regular files'
            cand --no-symlinks 'Hide symbolic links'
            cand -X 'Display metadata from symbolic-link targets'
            cand --dereference 'Display metadata from symbolic-link targets'
            cand --no-symlink-target 'Do not display symbolic-link targets after file names'
            cand --no-dotfiles 'Hide files starting with a dot (overrides config setting)'
            cand -a 'Show all files including dotfiles (overrides no_dotfiles config)'
            cand --all 'Show all files including dotfiles (overrides no_dotfiles config)'
            cand -A 'Show all files including dotfiles except . and .. (overrides no_dotfiles config)'
            cand --almost-all 'Show all files including dotfiles except . and .. (overrides no_dotfiles config)'
            cand --dotfiles-only 'Show only dot files and directories (those starting with a dot)'
            cand --respect-gitignore 'Hide files that match .gitignore (and git exclude) rules'
            cand --no-gitignore 'Disable .gitignore filtering even if enabled in config'
            cand --hide-group 'Hide group column in long format'
            cand --show-group 'Show the group column in long format (overrides config setting)'
            cand --relative-dates 'Show relative dates (e.g., ''2h ago'') in long format'
            cand --absolute-dates 'Show absolute dates in long format (overrides config setting)'
            cand -i 'Show inode numbers in long format'
            cand --inode 'Show inode numbers in long format'
            cand -H 'Show hard-link counts in long format'
            cand --links 'Show hard-link counts in long format'
            cand --allocated-size 'Show allocated filesystem size in long format'
            cand -@ 'Show extended attribute names and sizes in long format'
            cand --extended 'Show extended attribute names and sizes in long format'
            cand -Z 'Show ACL or SELinux security context in long format'
            cand --context 'Show ACL or SELinux security context in long format'
            cand -M 'Show source, mount point, and filesystem in long format'
            cand --mounts 'Show source, mount point, and filesystem in long format'
            cand diff 'Compare two directories or a directory against a git reference'
            cand jump 'Jump to a bookmarked or recent directory'
            cand scan 'See what is filling your disk and clean it up'
            cand snapshot 'Save or compare directory inventories outside Git'
            cand project 'Summarize dependencies, toolchains, Git and storage'
            cand doctor 'Inspect setup and dependencies without changing settings'
            cand install 'Install a plugin'
            cand plugin 'Run actions or inspect Plugin Platform v3 packages'
            cand list-plugins 'List all available plugins'
            cand use 'Interactive plugin manager'
            cand init 'Initialize the configuration file'
            cand config 'View or modify configuration'
            cand update 'Update installed plugins'
            cand upgrade 'Upgrade lla or switch between stable and preview releases'
            cand clean 'This command will clean up invalid plugins'
            cand shortcut 'Manage command shortcuts'
            cand completion 'Generate shell completion scripts'
            cand shell-init 'Print shell functions: j (jump) and lcd (pick a folder and cd into it)'
            cand theme 'Interactive theme manager'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;diff'= {
            cand --git-ref 'Git reference to compare against (default: HEAD)'
            cand --exact 'Compare contents of equal-sized files'
            cand --git 'Compare the directory against a git reference instead of another directory'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;jump'= {
            cand --add 'Add a directory to bookmarks'
            cand --remove 'Remove a directory from bookmarks'
            cand --shell 'Override shell detection for setup (bash|zsh|fish)'
            cand --list 'List bookmarks and history'
            cand --clear-history 'Clear directory history'
            cand --setup 'Setup shell integration for seamless directory jumping'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;scan'= {
            cand --top 'Limit each summary section (default: 10)'
            cand --pin 'Protect a path during this scan (repeatable)'
            cand --protect 'Persistently protect a file or folder'
            cand --unprotect 'Remove a persistent pin'
            cand --restore 'Restore a managed quarantine item without overwriting'
            cand --save 'Save uncapped usage totals to a new file'
            cand --compare 'Compare this scan with a saved usage baseline'
            cand --retain 'Keep the newest N managed baselines (default: 10)'
            cand --report 'Print a summary instead of opening the interactive view'
            cand --json 'Print the results as JSON'
            cand --no-duplicates 'Skip duplicate verification'
            cand --quarantine 'Use managed quarantine instead of system Trash for d'
            cand --pins 'List persistent protections'
            cand --history 'Show cleanup results and available restore IDs'
            cand --remember 'Save a managed baseline for this scan'
            cand --baselines 'List local disk usage baselines'
            cand --clear-baselines 'Clear managed usage baselines, keeping recovery data'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;snapshot'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand save 'Save metadata, optionally including content hashes'
            cand diff 'Compare an inventory with a directory or another snapshot'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;snapshot;save'= {
            cand -o 'o'
            cand --output 'output'
            cand --hash 'Read and hash regular files'
            cand --json 'Print a JSON summary'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;snapshot;diff'= {
            cand --json 'Print a JSON summary'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;snapshot;help'= {
        }
        &'lla;project'= {
            cand --json 'Show project data as JSON'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;doctor'= {
            cand --json 'Print diagnostic records as JSON'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;install'= {
            cand --git 'Install a plugin from a GitHub repository URL'
            cand --dir 'Install a plugin from a local directory'
            cand --all 'Explicitly install every plugin in the selected source'
            cand --prebuilt 'Install prebuilt plugins for this release channel (default)'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin'= {
            cand -n 'Name of the plugin (alternative to positional)'
            cand --name 'Name of the plugin (alternative to positional)'
            cand -a 'Action to perform (alternative to positional)'
            cand --action 'Action to perform (alternative to positional)'
            cand -r 'Arguments for the plugin action (alternative to positional)'
            cand --args 'Arguments for the plugin action (alternative to positional)'
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand search 'Search the bundled and installed plugin catalogs offline'
            cand fields 'List typed plugin fields available for --sort and --where'
            cand doctor 'Load plugins and check their runtime contracts'
            cand remove 'Remove a managed plugin package and retain its data'
            cand info 'Inspect an installed package without running plugin code'
            cand permissions 'Show declared permissions without running plugin code'
            cand run 'Run a typed plugin action'
            cand migrate 'Migrate official v1/v2 plugins to API v3'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;plugin;search'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;fields'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;doctor'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;remove'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;info'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;permissions'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;run'= {
            cand --output 'output'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;migrate'= {
            cand --prebuilt 'Use the official prebuilt plugin bundle'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;plugin;help'= {
        }
        &'lla;list-plugins'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;use'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;init'= {
            cand --default 'Write the default config without launching the wizard'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;config'= {
            cand --set 'Set a configuration value (e.g., --set plugins_dir /new/path)'
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand show-effective 'Show the merged config (global + nearest .lla.toml)'
            cand diff 'Compare config overrides against defaults'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;config;show-effective'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;config;diff'= {
            cand --exact 'Compare contents of equal-sized files'
            cand --default 'Diff against the built-in defaults'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;config;help'= {
        }
        &'lla;update'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;upgrade'= {
            cand --channel 'Choose a channel (defaults to the running build''s channel)'
            cand -v 'Install an exact release tag instead of selecting a channel'
            cand --version 'Install an exact release tag instead of selecting a channel'
            cand --path 'Install location for the lla binary (defaults to the current executable path)'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;clean'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand add 'Add a new shortcut'
            cand create 'Interactively create a new shortcut'
            cand remove 'Remove a shortcut'
            cand export 'Export shortcuts to a file'
            cand import 'Import shortcuts from a file'
            cand list 'List all shortcuts'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;shortcut;add'= {
            cand -d 'Optional description of the shortcut'
            cand --description 'Optional description of the shortcut'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;create'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;remove'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;export'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;import'= {
            cand --merge 'Merge with existing shortcuts (skip conflicts)'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;list'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shortcut;help'= {
        }
        &'lla;completion'= {
            cand -p 'Custom installation path for the completion script'
            cand --path 'Custom installation path for the completion script'
            cand -o 'Output path for the completion script (prints to stdout if not specified)'
            cand --output 'Output path for the completion script (prints to stdout if not specified)'
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;shell-init'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;theme'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
            cand pull 'Pull and install themes from the official repository'
            cand install 'Install theme(s) from a file or directory'
            cand preview 'Preview a theme using sample output'
            cand help 'Print this message or the help of the given subcommand(s)'
        }
        &'lla;theme;pull'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;theme;install'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;theme;preview'= {
            cand -h 'Print help information'
            cand --help 'Print help information'
        }
        &'lla;theme;help'= {
        }
        &'lla;help'= {
        }
    ]
    $completions[$command]
}
