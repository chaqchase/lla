complete -c lla -n "__fish_use_subcommand" -l since -d 'Compare changes against a Git reference' -r
complete -c lla -n "__fish_use_subcommand" -l where -d 'Filter by a plugin field, e.g. \'change_risk_score >= 70\'' -r
complete -c lla -n "__fish_use_subcommand" -l search -d 'Search file contents with ripgrep for the given pattern' -r
complete -c lla -n "__fish_use_subcommand" -l search-context -d 'Number of context lines to show before and after matches (default: 2)' -r
complete -c lla -n "__fish_use_subcommand" -s d -l depth -d 'Set the depth for tree listing (default from config)' -r
complete -c lla -n "__fish_use_subcommand" -l hyperlink -d 'Emit OSC 8 file hyperlinks (always, auto, never)' -r -f -a "{always	,auto	,automatic	,never	}"
complete -c lla -n "__fish_use_subcommand" -l color -d 'Control ANSI colors. Use always for pipes and previews' -r -f -a "{auto	,always	,never	}"
complete -c lla -n "__fish_use_subcommand" -s s -l sort -d 'Sort files by name, size, date or a sortable plugin field' -r
complete -c lla -n "__fish_use_subcommand" -s f -l filter -d 'Filter files by name or extension' -r
complete -c lla -n "__fish_use_subcommand" -l preset -d 'Apply a named filter preset defined in your config' -r
complete -c lla -n "__fish_use_subcommand" -l size -d 'Filter by file size (e.g., \'>10M\', \'5K..2G\')' -r
complete -c lla -n "__fish_use_subcommand" -l modified -d 'Filter by modified time (e.g., \'<7d\', \'2023-01-01..2023-12-31\')' -r
complete -c lla -n "__fish_use_subcommand" -l created -d 'Filter by creation time using the same syntax as --modified' -r
complete -c lla -n "__fish_use_subcommand" -l refine -d 'Apply an additional filter to this listing' -r
complete -c lla -n "__fish_use_subcommand" -l enable-plugin -d 'Enable a plugin for this invocation (repeatable)' -r
complete -c lla -n "__fish_use_subcommand" -l search-pipe -d 'After --search finishes, run plugin action(s) on matching files (syntax: plugin:action[:arg...])' -r
complete -c lla -n "__fish_use_subcommand" -l disable-plugin -d 'Disable a plugin for this invocation (repeatable)' -r
complete -c lla -n "__fish_use_subcommand" -l plugins-dir -d 'Specify the plugins directory' -r
complete -c lla -n "__fish_use_subcommand" -l permission-format -d 'Format for displaying permissions (symbolic, octal, binary, verbose, compact)' -r -f -a "{symbolic	,octal	,binary	,verbose	,compact	}"
complete -c lla -n "__fish_use_subcommand" -l date-format -d 'Format absolute dates in long format using strftime syntax (e.g., \'%Y-%m-%d %H:%M\')' -r
complete -c lla -n "__fish_use_subcommand" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_use_subcommand" -s V -l version -d 'Print version information'
complete -c lla -n "__fish_use_subcommand" -l license -d 'Print the MIT license'
complete -c lla -n "__fish_use_subcommand" -l changed -d 'Select Git changes, including untracked files'
complete -c lla -n "__fish_use_subcommand" -l explore -d 'Browse folders, preview and manage files interactively'
complete -c lla -n "__fish_use_subcommand" -l watch -d 'Refresh listings on changes, or stream --ndjson events'
complete -c lla -n "__fish_use_subcommand" -l strict -d 'Fail on incomplete traversal, including safety limits'
complete -c lla -n "__fish_use_subcommand" -l print0 -d 'Write selected paths separated by NUL'
complete -c lla -n "__fish_use_subcommand" -l builtin -d 'Use a built-in command instead of a shortcut'
complete -c lla -n "__fish_use_subcommand" -l json -d 'List as one JSON array. With --search, stream ripgrep events'
complete -c lla -n "__fish_use_subcommand" -l ndjson -d 'Output newline-delimited JSON (one object per line)'
complete -c lla -n "__fish_use_subcommand" -l csv -d 'Output CSV with header row'
complete -c lla -n "__fish_use_subcommand" -l pretty -d 'Pretty print JSON (only applies to --json)'
complete -c lla -n "__fish_use_subcommand" -s l -l long -d 'Use long listing format (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -s t -l tree -d 'Use tree listing format (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -s T -l table -d 'Use table listing format (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -s g -l grid -d 'Use grid listing format (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -l grid-ignore -d 'Use grid view ignoring terminal width (Warning: output may extend beyond screen width)'
complete -c lla -n "__fish_use_subcommand" -s S -l sizemap -d 'Show visual representation of file sizes (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -l timeline -d 'Group files by time periods (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -s G -l git -d 'Show git status and information (overrides config format)'
complete -c lla -n "__fish_use_subcommand" -s F -l fuzzy -d 'Use interactive fuzzy finder'
complete -c lla -n "__fish_use_subcommand" -l dirs -d 'Open the fuzzy finder on folders instead of files (implies -F)'
complete -c lla -n "__fish_use_subcommand" -l contents -d 'Open the fuzzy finder searching inside files (implies -F)'
complete -c lla -n "__fish_use_subcommand" -l icons -d 'Show icons for files and directories (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l no-icons -d 'Hide icons for files and directories (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l no-color -d 'Disable colors (same as --color never)'
complete -c lla -n "__fish_use_subcommand" -s r -l sort-reverse -d 'Reverse the sort order'
complete -c lla -n "__fish_use_subcommand" -l sort-dirs-first -d 'List directories before files (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l no-sort-dirs-first -d 'Do not list directories before files (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l sort-case-sensitive -d 'Enable case-sensitive sorting (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l no-sort-case-sensitive -d 'Sort case-insensitively (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l sort-natural -d 'Use natural sorting for numbers (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l no-sort-natural -d 'Disable natural number ordering (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -s c -l case-sensitive -d 'Enable case-sensitive filtering (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l ignore-case -d 'Match filters case-insensitively (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -s R -l recursive -d 'Use recursive listing format'
complete -c lla -n "__fish_use_subcommand" -l include-dirs -d 'Include directory sizes in metadata (recursive and potentially expensive)'
complete -c lla -n "__fish_use_subcommand" -l dirs-only -d 'Show only directories'
complete -c lla -n "__fish_use_subcommand" -l files-only -d 'Show only regular files'
complete -c lla -n "__fish_use_subcommand" -l symlinks-only -d 'Show only symbolic links'
complete -c lla -n "__fish_use_subcommand" -l show-symlinks -d 'Include symlinks whose targets match --dirs-only or --files-only'
complete -c lla -n "__fish_use_subcommand" -l no-dirs -d 'Hide directories'
complete -c lla -n "__fish_use_subcommand" -l no-files -d 'Hide regular files'
complete -c lla -n "__fish_use_subcommand" -l no-symlinks -d 'Hide symbolic links'
complete -c lla -n "__fish_use_subcommand" -s X -l dereference -d 'Display metadata from symbolic-link targets'
complete -c lla -n "__fish_use_subcommand" -l no-symlink-target -d 'Do not display symbolic-link targets after file names'
complete -c lla -n "__fish_use_subcommand" -l no-dotfiles -d 'Hide files starting with a dot (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -s a -l all -d 'Show all files including dotfiles (overrides no_dotfiles config)'
complete -c lla -n "__fish_use_subcommand" -s A -l almost-all -d 'Show all files including dotfiles except . and .. (overrides no_dotfiles config)'
complete -c lla -n "__fish_use_subcommand" -l dotfiles-only -d 'Show only dot files and directories (those starting with a dot)'
complete -c lla -n "__fish_use_subcommand" -l respect-gitignore -d 'Hide files that match .gitignore (and git exclude) rules'
complete -c lla -n "__fish_use_subcommand" -l no-gitignore -d 'Disable .gitignore filtering even if enabled in config'
complete -c lla -n "__fish_use_subcommand" -l hide-group -d 'Hide group column in long format'
complete -c lla -n "__fish_use_subcommand" -l show-group -d 'Show the group column in long format (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -l relative-dates -d 'Show relative dates (e.g., \'2h ago\') in long format'
complete -c lla -n "__fish_use_subcommand" -l absolute-dates -d 'Show absolute dates in long format (overrides config setting)'
complete -c lla -n "__fish_use_subcommand" -s i -l inode -d 'Show inode numbers in long format'
complete -c lla -n "__fish_use_subcommand" -s H -l links -d 'Show hard-link counts in long format'
complete -c lla -n "__fish_use_subcommand" -l allocated-size -d 'Show allocated filesystem size in long format'
complete -c lla -n "__fish_use_subcommand" -s @ -l extended -d 'Show extended attribute names and sizes in long format'
complete -c lla -n "__fish_use_subcommand" -s Z -l context -d 'Show ACL or SELinux security context in long format'
complete -c lla -n "__fish_use_subcommand" -s M -l mounts -d 'Show source, mount point, and filesystem in long format'
complete -c lla -n "__fish_use_subcommand" -f -a "diff" -d 'Compare two directories or a directory against a git reference'
complete -c lla -n "__fish_use_subcommand" -f -a "jump" -d 'Jump to a bookmarked or recent directory'
complete -c lla -n "__fish_use_subcommand" -f -a "scan" -d 'See what is filling your disk and clean it up'
complete -c lla -n "__fish_use_subcommand" -f -a "snapshot" -d 'Save or compare directory inventories outside Git'
complete -c lla -n "__fish_use_subcommand" -f -a "project" -d 'Summarize dependencies, toolchains, Git and storage'
complete -c lla -n "__fish_use_subcommand" -f -a "doctor" -d 'Inspect setup and dependencies without changing settings'
complete -c lla -n "__fish_use_subcommand" -f -a "install" -d 'Install a plugin'
complete -c lla -n "__fish_use_subcommand" -f -a "plugin" -d 'Run actions or inspect Plugin Platform v3 packages'
complete -c lla -n "__fish_use_subcommand" -f -a "list-plugins" -d 'List all available plugins'
complete -c lla -n "__fish_use_subcommand" -f -a "use" -d 'Interactive plugin manager'
complete -c lla -n "__fish_use_subcommand" -f -a "init" -d 'Initialize the configuration file'
complete -c lla -n "__fish_use_subcommand" -f -a "config" -d 'View or modify configuration'
complete -c lla -n "__fish_use_subcommand" -f -a "update" -d 'Update installed plugins'
complete -c lla -n "__fish_use_subcommand" -f -a "upgrade" -d 'Upgrade lla or switch between stable and preview releases'
complete -c lla -n "__fish_use_subcommand" -f -a "clean" -d 'This command will clean up invalid plugins'
complete -c lla -n "__fish_use_subcommand" -f -a "shortcut" -d 'Manage command shortcuts'
complete -c lla -n "__fish_use_subcommand" -f -a "completion" -d 'Generate shell completion scripts'
complete -c lla -n "__fish_use_subcommand" -f -a "shell-init" -d 'Print shell functions: j (jump) and lcd (pick a folder and cd into it)'
complete -c lla -n "__fish_use_subcommand" -f -a "theme" -d 'Interactive theme manager'
complete -c lla -n "__fish_use_subcommand" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from diff" -l git-ref -d 'Git reference to compare against (default: HEAD)' -r
complete -c lla -n "__fish_seen_subcommand_from diff" -l exact -d 'Compare contents of equal-sized files'
complete -c lla -n "__fish_seen_subcommand_from diff" -l git -d 'Compare the directory against a git reference instead of another directory'
complete -c lla -n "__fish_seen_subcommand_from diff" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from jump" -l add -d 'Add a directory to bookmarks' -r
complete -c lla -n "__fish_seen_subcommand_from jump" -l remove -d 'Remove a directory from bookmarks' -r
complete -c lla -n "__fish_seen_subcommand_from jump" -l shell -d 'Override shell detection for setup (bash|zsh|fish)' -r -f -a "{bash	,zsh	,fish	}"
complete -c lla -n "__fish_seen_subcommand_from jump" -l list -d 'List bookmarks and history'
complete -c lla -n "__fish_seen_subcommand_from jump" -l clear-history -d 'Clear directory history'
complete -c lla -n "__fish_seen_subcommand_from jump" -l setup -d 'Setup shell integration for seamless directory jumping'
complete -c lla -n "__fish_seen_subcommand_from jump" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from scan" -l top -d 'Limit each summary section (default: 10)' -r
complete -c lla -n "__fish_seen_subcommand_from scan" -l pin -d 'Protect a path during this scan (repeatable)' -r -F
complete -c lla -n "__fish_seen_subcommand_from scan" -l protect -d 'Persistently protect a file or folder' -r -F
complete -c lla -n "__fish_seen_subcommand_from scan" -l unprotect -d 'Remove a persistent pin' -r -F
complete -c lla -n "__fish_seen_subcommand_from scan" -l restore -d 'Restore a managed quarantine item without overwriting' -r
complete -c lla -n "__fish_seen_subcommand_from scan" -l save -d 'Save uncapped usage totals to a new file' -r -F
complete -c lla -n "__fish_seen_subcommand_from scan" -l compare -d 'Compare this scan with a saved usage baseline' -r
complete -c lla -n "__fish_seen_subcommand_from scan" -l retain -d 'Keep the newest N managed baselines (default: 10)' -r
complete -c lla -n "__fish_seen_subcommand_from scan" -l report -d 'Print a summary instead of opening the interactive view'
complete -c lla -n "__fish_seen_subcommand_from scan" -l json -d 'Print the results as JSON'
complete -c lla -n "__fish_seen_subcommand_from scan" -l no-duplicates -d 'Skip duplicate verification'
complete -c lla -n "__fish_seen_subcommand_from scan" -l quarantine -d 'Use managed quarantine instead of system Trash for d'
complete -c lla -n "__fish_seen_subcommand_from scan" -l pins -d 'List persistent protections'
complete -c lla -n "__fish_seen_subcommand_from scan" -l history -d 'Show cleanup results and available restore IDs'
complete -c lla -n "__fish_seen_subcommand_from scan" -l remember -d 'Save a managed baseline for this scan'
complete -c lla -n "__fish_seen_subcommand_from scan" -l baselines -d 'List local disk usage baselines'
complete -c lla -n "__fish_seen_subcommand_from scan" -l clear-baselines -d 'Clear managed usage baselines, keeping recovery data'
complete -c lla -n "__fish_seen_subcommand_from scan" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and not __fish_seen_subcommand_from save; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and not __fish_seen_subcommand_from save; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "save" -d 'Save metadata, optionally including content hashes'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and not __fish_seen_subcommand_from save; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "diff" -d 'Compare an inventory with a directory or another snapshot'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and not __fish_seen_subcommand_from save; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from save" -s o -l output -r
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from save" -l hash -d 'Read and hash regular files'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from save" -l json -d 'Print a JSON summary'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from save" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from diff" -l json -d 'Print a JSON summary'
complete -c lla -n "__fish_seen_subcommand_from snapshot; and __fish_seen_subcommand_from diff" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from project" -l json -d 'Show project data as JSON'
complete -c lla -n "__fish_seen_subcommand_from project" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from doctor" -l json -d 'Print diagnostic records as JSON'
complete -c lla -n "__fish_seen_subcommand_from doctor" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from install" -l git -d 'Install a plugin from a GitHub repository URL' -r
complete -c lla -n "__fish_seen_subcommand_from install" -l dir -d 'Install a plugin from a local directory' -r
complete -c lla -n "__fish_seen_subcommand_from install" -l all -d 'Explicitly install every plugin in the selected source'
complete -c lla -n "__fish_seen_subcommand_from install" -l prebuilt -d 'Install prebuilt plugins for this release channel (default)'
complete -c lla -n "__fish_seen_subcommand_from install" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -s n -l name -d 'Name of the plugin (alternative to positional)' -r
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -s a -l action -d 'Action to perform (alternative to positional)' -r
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -s r -l args -d 'Arguments for the plugin action (alternative to positional)' -r
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "search" -d 'Search the bundled and installed plugin catalogs offline'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "fields" -d 'List typed plugin fields available for --sort and --where'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "doctor" -d 'Load plugins and check their runtime contracts'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "remove" -d 'Remove a managed plugin package and retain its data'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "info" -d 'Inspect an installed package without running plugin code'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "permissions" -d 'Show declared permissions without running plugin code'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "run" -d 'Run a typed plugin action'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "migrate" -d 'Migrate official v1/v2 plugins to API v3'
complete -c lla -n "__fish_seen_subcommand_from plugin; and not __fish_seen_subcommand_from search; and not __fish_seen_subcommand_from fields; and not __fish_seen_subcommand_from doctor; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from info; and not __fish_seen_subcommand_from permissions; and not __fish_seen_subcommand_from run; and not __fish_seen_subcommand_from migrate; and not __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from search" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from fields" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from doctor" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from remove" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from info" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from permissions" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from run" -l output -r -f -a "{human	,json	,ndjson	,csv	}"
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from run" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from migrate" -l prebuilt -d 'Use the official prebuilt plugin bundle'
complete -c lla -n "__fish_seen_subcommand_from plugin; and __fish_seen_subcommand_from migrate" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from list-plugins" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from use" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from init" -l default -d 'Write the default config without launching the wizard'
complete -c lla -n "__fish_seen_subcommand_from init" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from config; and not __fish_seen_subcommand_from show-effective; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -l set -d 'Set a configuration value (e.g., --set plugins_dir /new/path)' -r
complete -c lla -n "__fish_seen_subcommand_from config; and not __fish_seen_subcommand_from show-effective; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from config; and not __fish_seen_subcommand_from show-effective; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "show-effective" -d 'Show the merged config (global + nearest .lla.toml)'
complete -c lla -n "__fish_seen_subcommand_from config; and not __fish_seen_subcommand_from show-effective; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "diff" -d 'Compare config overrides against defaults'
complete -c lla -n "__fish_seen_subcommand_from config; and not __fish_seen_subcommand_from show-effective; and not __fish_seen_subcommand_from diff; and not __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from config; and __fish_seen_subcommand_from show-effective" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from config; and __fish_seen_subcommand_from diff" -l exact -d 'Compare contents of equal-sized files'
complete -c lla -n "__fish_seen_subcommand_from config; and __fish_seen_subcommand_from diff" -l default -d 'Diff against the built-in defaults'
complete -c lla -n "__fish_seen_subcommand_from config; and __fish_seen_subcommand_from diff" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from update" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from upgrade" -l channel -d 'Choose a channel (defaults to the running build\'s channel)' -r -f -a "{stable	,preview	}"
complete -c lla -n "__fish_seen_subcommand_from upgrade" -s v -l version -d 'Install an exact release tag instead of selecting a channel' -r
complete -c lla -n "__fish_seen_subcommand_from upgrade" -l path -d 'Install location for the lla binary (defaults to the current executable path)' -r
complete -c lla -n "__fish_seen_subcommand_from upgrade" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from clean" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "add" -d 'Add a new shortcut'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "create" -d 'Interactively create a new shortcut'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "remove" -d 'Remove a shortcut'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "export" -d 'Export shortcuts to a file'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "import" -d 'Import shortcuts from a file'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "list" -d 'List all shortcuts'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and not __fish_seen_subcommand_from add; and not __fish_seen_subcommand_from create; and not __fish_seen_subcommand_from remove; and not __fish_seen_subcommand_from export; and not __fish_seen_subcommand_from import; and not __fish_seen_subcommand_from list; and not __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from add" -s d -l description -d 'Optional description of the shortcut' -r
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from add" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from create" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from remove" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from export" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from import" -l merge -d 'Merge with existing shortcuts (skip conflicts)'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from import" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shortcut; and __fish_seen_subcommand_from list" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from completion" -s p -l path -d 'Custom installation path for the completion script' -r
complete -c lla -n "__fish_seen_subcommand_from completion" -s o -l output -d 'Output path for the completion script (prints to stdout if not specified)' -r
complete -c lla -n "__fish_seen_subcommand_from completion" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from shell-init" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from theme; and not __fish_seen_subcommand_from pull; and not __fish_seen_subcommand_from install; and not __fish_seen_subcommand_from preview; and not __fish_seen_subcommand_from help" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from theme; and not __fish_seen_subcommand_from pull; and not __fish_seen_subcommand_from install; and not __fish_seen_subcommand_from preview; and not __fish_seen_subcommand_from help" -f -a "pull" -d 'Pull and install themes from the official repository'
complete -c lla -n "__fish_seen_subcommand_from theme; and not __fish_seen_subcommand_from pull; and not __fish_seen_subcommand_from install; and not __fish_seen_subcommand_from preview; and not __fish_seen_subcommand_from help" -f -a "install" -d 'Install theme(s) from a file or directory'
complete -c lla -n "__fish_seen_subcommand_from theme; and not __fish_seen_subcommand_from pull; and not __fish_seen_subcommand_from install; and not __fish_seen_subcommand_from preview; and not __fish_seen_subcommand_from help" -f -a "preview" -d 'Preview a theme using sample output'
complete -c lla -n "__fish_seen_subcommand_from theme; and not __fish_seen_subcommand_from pull; and not __fish_seen_subcommand_from install; and not __fish_seen_subcommand_from preview; and not __fish_seen_subcommand_from help" -f -a "help" -d 'Print this message or the help of the given subcommand(s)'
complete -c lla -n "__fish_seen_subcommand_from theme; and __fish_seen_subcommand_from pull" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from theme; and __fish_seen_subcommand_from install" -s h -l help -d 'Print help information'
complete -c lla -n "__fish_seen_subcommand_from theme; and __fish_seen_subcommand_from preview" -s h -l help -d 'Print help information'
