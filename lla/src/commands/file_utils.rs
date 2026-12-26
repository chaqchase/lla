use crate::commands::args::{Args, OutputMode};
use crate::config::Config;
use crate::error::Result;
use crate::formatter::column_config::parse_columns;
use crate::formatter::{
    DefaultFormatter, FileFormatter, FuzzyFormatter, GitFormatter, GridFormatter, LongFormatter,
    RecursiveFormatter, SizeMapFormatter, TableFormatter, TimelineFormatter, TreeFormatter,
};
use crate::lister::{
    archive as archive_lister, BasicLister, FileLister, FuzzyLister, RecursiveLister,
};
use crate::plugin::PluginManager;
use crate::sorter::{
    sort_entries, AlphabeticalSorter, DateSorter, FileSorter, SizeSorter, SortOptions,
};
use crate::theme::report;
use crate::utils::fs_metadata;
use ignore::WalkBuilder;
use lla_plugin_interface::proto::{DecoratedEntry, EntryMetadata};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{changes::Changes, selection::Selection};
use std::sync::atomic::{AtomicBool, Ordering};
pub struct Listing {
    pub entries: Vec<DecoratedEntry>,
    pub changes: Changes,
    pub incomplete: bool,
    pub native: HashMap<String, PathBuf>,
}

fn warn(message: impl std::fmt::Display) {
    eprintln!(
        "{} {}",
        report::warning("Warning:"),
        report::plain(&message.to_string())
    );
}

pub(super) fn query_entry(path: &Path) -> Result<DecoratedEntry> {
    let path = path
        .to_str()
        .ok_or_else(|| crate::error::LlaError::Other("Plugin fields require UTF-8 paths".into()))?;
    Ok(DecoratedEntry {
        path: path.into(),
        metadata: Some(convert_metadata(&Path::new(path).symlink_metadata()?)),
        ..Default::default()
    })
}

pub(super) fn collect(
    args: &Args,
    config: &Config,
    plugins: &mut PluginManager,
    repos: &mut super::changes::RepositoryCache,
) -> Result<Listing> {
    let root = Path::new(&args.directory);
    let selection = Arc::new(Selection::new(args, config)?);
    let format = get_format(args);
    let changes = if args.changed {
        repos.load(root, args.since.as_deref())?
    } else if args.git_format && (!matches!(args.output_mode, OutputMode::Human) || args.watch) {
        repos.load(root, None).unwrap_or_else(|error| {
            warn(error);
            Changes::default()
        })
    } else {
        Changes::default()
    };
    let incomplete = AtomicBool::new(false);
    let recursive = args.recursive_format || args.tree_format;
    let mut native = HashMap::new();
    let file = root.symlink_metadata();
    let archive = !args.changed
        && file.as_ref().is_ok_and(|m| m.is_file())
        && archive_lister::is_archive_path_str(&args.directory);
    if archive && (args.print0 || args.explore || args.fuzzy_format) {
        return Err(crate::error::LlaError::Parse(
            "Archive members are read-only virtual paths. List them with lla -t or --json.".into(),
        ));
    }
    let mut entries = if archive {
        list_and_decorate_archive_entries(args, &selection, plugins, format)?
    } else {
        let paths: Vec<PathBuf> = if args.fuzzy_format {
            let select = selection.clone();
            let mut finder = FuzzyLister::new(
                config.clone(),
                args.respect_gitignore,
                args.show_icons,
                args.fuzzy_mode,
            );
            if !args.where_filters.is_empty() {
                // The UI can preview and act on a path before it is picked. Resolve provider
                // eligibility on this thread before exposing anything to the indexer.
                let mut eligible = HashSet::new();
                let mut batch = Vec::new();
                let mut flush = |batch: &mut Vec<DecoratedEntry>| -> Result<()> {
                    plugins.query(batch, args)?;
                    eligible.extend(batch.drain(..).map(|e| PathBuf::from(e.path)));
                    Ok(())
                };
                let mut test = |p: PathBuf| -> Result<()> {
                    if select.accepts(&p, p.is_dir()) && p.symlink_metadata().is_ok() {
                        batch.push(query_entry(&p)?);
                        if batch.len() >= 256 {
                            flush(&mut batch)?
                        }
                    }
                    Ok(())
                };
                if args.changed {
                    for p in changes.files.keys() {
                        test(p.clone())?
                    }
                } else {
                    walk(
                        args,
                        config,
                        &selection,
                        args.explicit_depth,
                        &incomplete,
                        &mut test,
                    )?
                }
                flush(&mut batch)?;
                finder = finder.with_selection(Arc::new(move |p, dir| {
                    eligible.contains(p) && select.accepts(p, dir)
                }));
            } else if args.filter.is_some()
                || !args.refine_filters.is_empty()
                || args.explicit_depth.is_some()
                || !config.exclude_paths.is_empty()
                || args.no_dotfiles
                || args.dotfiles_only
                || args.dirs_only
                || args.files_only
                || args.no_dirs
                || args.no_files
                || args.symlinks_only
                || args.no_symlinks
                || args.size_filter.is_some()
                || args.modified_filter.is_some()
                || args.created_filter.is_some()
            {
                finder = finder.with_selection(Arc::new(move |p, dir| select.accepts(p, dir)));
            }
            if args.explore {
                let nav = selection.clone();
                finder = finder
                    .with_navigation(Arc::new(move |p| nav.navigate(p)))
                    .explore();
            }
            if args.changed {
                let paths = changes
                    .files
                    .keys()
                    .filter(|p| {
                        if p.symlink_metadata().is_ok() {
                            selection.accepts(p, false)
                        } else {
                            args.where_filters.is_empty() && selection.deleted(p)
                        }
                    })
                    .cloned()
                    .collect();
                let scope = root.to_path_buf();
                let since = args.since.clone();
                finder = finder.with_changes(
                    paths,
                    Arc::new(move |p| super::changes::preview(&scope, p, since.as_deref())),
                );
            }
            finder.list_files(&args.directory, false, args.explicit_depth)?
        } else if args.changed {
            changes.files.keys().cloned().collect()
        } else if !file?.is_dir() {
            vec![root.to_owned()]
        } else if args.respect_gitignore {
            let mut paths = vec![];
            walk(
                args,
                config,
                &selection,
                if recursive { args.depth } else { Some(1) },
                &incomplete,
                |p| {
                    paths.push(p);
                    Ok(())
                },
            )?;
            paths
        } else if recursive {
            let lister = RecursiveLister::new(config.clone(), args.no_dotfiles);
            let paths = lister.list_files(&args.directory, true, args.depth)?;
            incomplete.store(lister.incomplete.load(Ordering::Relaxed), Ordering::Relaxed);
            paths
        } else {
            BasicLister.list_files(&args.directory, false, None)?
        };
        let sizes = needs_directory_sizes(args, config);
        let mut entries: Vec<_> = paths
            .par_iter()
            .enumerate()
            .filter_map(|(idx, p)| {
                if !selection.named(p) {
                    return None;
                }
                let (mut md, target) = match metadata_for_path(p, args) {
                    Ok(m) => m,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::NotFound
                            && args.changed
                            && selection.deleted(p) =>
                    {
                        return Some(DecoratedEntry {
                            path: p.to_string_lossy().into_owned(),
                            ..Default::default()
                        })
                    }
                    Err(e) => {
                        warn(format_args!("could not inspect {}: {e}", p.display()));
                        incomplete.store(true, Ordering::Relaxed);
                        return None;
                    }
                };
                if sizes && md.is_dir && !md.is_symlink {
                    match calculate_dir_size(p) {
                        Ok(size) => md.size = size,
                        Err(err) => {
                            warn(format_args!("{}: {err}", p.display()));
                            incomplete.store(true, Ordering::Relaxed);
                        }
                    }
                }
                if !selection.metadata(&md, target.as_ref()) {
                    return None;
                }
                let mut fields = HashMap::new();
                if md.is_symlink {
                    if !args.show_symlink_target {
                        fields.insert("hide_symlink_target".to_string(), "true".into());
                    } else if let Ok(dest) = fs::read_link(p) {
                        fields.insert(
                            "symlink_target".to_string(),
                            dest.to_string_lossy().into_owned(),
                        );
                    }
                    if target.is_none() {
                        fields.insert("invalid_symlink".to_string(), "true".into());
                    }
                }
                let path = if args.print0 && p.to_str().is_none() {
                    format!("\0{idx}")
                } else {
                    p.to_string_lossy().into_owned()
                };
                Some(DecoratedEntry {
                    path,
                    metadata: Some(md),
                    custom_fields: fields,
                    ..Default::default()
                })
            })
            .collect();
        if args.print0 {
            for e in &entries {
                if let Some(index) = e
                    .path
                    .strip_prefix('\0')
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    native.insert(e.path.clone(), paths[index].clone());
                }
            }
        }
        if args.changed {
            let mut present = Vec::new();
            entries.retain_mut(|e| {
                if e.metadata.is_some() {
                    present.push(std::mem::take(e));
                    false
                } else {
                    true
                }
            });
            plugins.decorate_entries(&mut present, format);
            entries.extend(present);
        } else {
            plugins.decorate_entries(&mut entries, format);
        }
        entries
    };
    if !plugins.query(&mut entries, args)? {
        entries = sort_files(entries, &create_sorter(args), args)?;
    }
    Ok(Listing {
        entries,
        changes,
        native,
        incomplete: incomplete.into_inner(),
    })
}

pub fn walk(
    args: &Args,
    config: &Config,
    selection: &Arc<Selection>,
    depth: Option<usize>,
    incomplete: &AtomicBool,
    mut visit: impl FnMut(PathBuf) -> Result<()>,
) -> Result<()> {
    let ignore = args.respect_gitignore;
    let visible = selection.clone();
    let mut builder = WalkBuilder::new(&args.directory);
    builder
        .hidden(false)
        .follow_links(false)
        .git_ignore(ignore)
        .git_global(ignore)
        .git_exclude(ignore)
        .ignore(ignore)
        .parents(ignore)
        .require_git(false)
        .max_depth(depth)
        .same_file_system(true)
        .filter_entry(move |item| {
            item.depth() == 0 || (item.file_name() != ".git" && visible.navigate(item.path()))
        });
    let limit = config.listers.recursive.max_entries.unwrap_or(usize::MAX);
    let mut count = 0;
    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                incomplete.store(true, Ordering::Relaxed);
                warn(format_args!("incomplete traversal: {e}"));
                continue;
            }
        };
        if let Some(error) = entry.error() {
            warn(format_args!("incomplete ignore rules: {error}"));
            incomplete.store(true, Ordering::Relaxed);
        }
        if entry.depth() == 0 && entry.path().is_dir() {
            continue;
        }
        if !entry.file_type().is_some_and(|t| t.is_dir())
            && (args.tree_format || args.recursive_format)
            && args.search.is_none()
        {
            if count >= limit {
                incomplete.store(true, Ordering::Relaxed);
                warn(format_args!(
                    "truncated after {limit} files (listers.recursive.max_entries)"
                ));
                break;
            }
            count += 1;
        }
        visit(entry.into_path())?;
    }
    Ok(())
}

pub fn render(
    args: &Args,
    config: &Config,
    plugins: &mut PluginManager,
    listing: &Listing,
) -> Result<String> {
    let mut entries;
    let shown = if args.tree_format {
        entries = listing.entries.clone();
        let root = Path::new(&args.directory);
        let mut known: HashSet<PathBuf> = entries.iter().map(|e| PathBuf::from(&e.path)).collect();
        for entry in &listing.entries {
            for parent in Path::new(&entry.path).ancestors().skip(1) {
                if !parent.starts_with(root) || !known.insert(parent.to_owned()) {
                    break;
                }
                entries.push(DecoratedEntry {
                    path: parent.to_string_lossy().into_owned(),
                    metadata: Some(EntryMetadata {
                        is_dir: true,
                        ..Default::default()
                    }),
                    ..Default::default()
                });
            }
        }
        if args.changed {
            for entry in &mut entries {
                if let Some(c) = listing.changes.files.get(Path::new(&entry.path)) {
                    entry
                        .custom_fields
                        .insert("change_status".into(), c.label().into());
                }
            }
        }
        &entries
    } else if args.changed && !args.fuzzy_format {
        let title = match &args.since {
            Some(reference) => format!("Changes since {}", report::plain(reference)),
            None => "Git changes".to_string(),
        };
        let mut text = report::heading(title).to_string();
        let width = report::width();
        let status_width = if width >= 44 { 17 } else { 0 };
        for e in &listing.entries {
            if let Some(c) = listing.changes.files.get(Path::new(&e.path)) {
                let status = super::changes::status_label(c.label(), status_width);
                let path = report::path(report::plain(&e.path));
                text.push('\n');
                if let Some(old) = &c.old {
                    text.push_str(&report::row_at_width(
                        2,
                        &[
                            status,
                            report::muted(report::plain(old)),
                            report::label("→"),
                            path,
                        ],
                        width,
                    ));
                } else {
                    text.push_str(&report::row_at_width(2, &[status, path], width));
                }
            }
        }
        if listing.entries.is_empty() {
            text.push_str(&format!("\n  {}", report::muted("No matching changes.")));
        }
        return Ok(text);
    } else {
        &listing.entries
    };
    create_formatter(args, config).format_files(
        shown,
        plugins,
        if args.changed {
            args.explicit_depth
        } else {
            args.depth
        },
    )
}

pub fn get_format(args: &Args) -> &'static str {
    if args.fuzzy_format {
        "fuzzy"
    } else if args.long_format {
        "long"
    } else if args.tree_format {
        "tree"
    } else if args.table_format {
        "table"
    } else if args.grid_format {
        "grid"
    } else if args.sizemap_format {
        "sizemap"
    } else if args.timeline_format {
        "timeline"
    } else if args.git_format {
        "git"
    } else if args.recursive_format {
        "recursive"
    } else {
        "default"
    }
}

pub fn convert_metadata(metadata: &std::fs::Metadata) -> EntryMetadata {
    fs_metadata::from_metadata(metadata)
}

fn metadata_for_path(
    path: &Path,
    args: &Args,
) -> std::io::Result<(EntryMetadata, Option<std::fs::Metadata>)> {
    let link_metadata = path.symlink_metadata()?;
    let target_metadata = if link_metadata.is_symlink() {
        fs::metadata(path).ok()
    } else {
        None
    };
    let displayed = if args.dereference_symlinks {
        target_metadata.as_ref().unwrap_or(&link_metadata)
    } else {
        &link_metadata
    };
    let mut metadata = convert_metadata(displayed);
    metadata.is_symlink = link_metadata.is_symlink();

    let machine_output = !matches!(args.output_mode, OutputMode::Human);
    let enriched_path = if args.dereference_symlinks && link_metadata.is_symlink() {
        path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
    } else {
        path.to_path_buf()
    };
    fs_metadata::enrich(
        &enriched_path,
        &mut metadata,
        args.show_xattrs || args.show_context || machine_output,
        args.show_mounts || machine_output,
    );
    Ok((metadata, target_metadata))
}

pub(super) fn calculate_dir_size(path: &Path) -> std::io::Result<u64> {
    if !path.is_dir() {
        return Ok(0);
    }

    // Directory entries are already processed in parallel by the caller. Spawning a
    // nested Rayon traversal at every level creates a huge number of tiny tasks and
    // makes metadata-heavy trees dramatically slower. Keep one iterative walk per
    // top-level directory and avoid metadata syscalls for directories and symlinks.
    let mut pending = vec![path.to_path_buf()];
    let mut files = Vec::new();

    while let Some(directory) = pending.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                pending.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }

    // Flatten the work before parallelizing it. This keeps a single bounded Rayon
    // job graph instead of recursively spawning a new parallel reduction for every
    // directory, while still parallelizing the expensive metadata calls.
    files
        .into_par_iter()
        .try_fold(
            || 0u64,
            |total, file| {
                let size = fs::symlink_metadata(file)?.len();
                Ok(total.saturating_add(size))
            },
        )
        .try_reduce(|| 0u64, |left, right| Ok(left.saturating_add(right)))
}

fn needs_directory_sizes(args: &Args, config: &Config) -> bool {
    if !args.include_dirs {
        return false;
    }

    // Machine-readable output should retain complete metadata.
    if !matches!(args.output_mode, OutputMode::Human) {
        return true;
    }

    // Preserve size-aware behavior for views and operations that consume size.
    (args.long_format
        && config
            .formatters
            .long
            .columns
            .iter()
            .any(|column| column == "size"))
        || (args.table_format
            && (config.formatters.table.columns.is_empty()
                || config
                    .formatters
                    .table
                    .columns
                    .iter()
                    .any(|column| column == "size")))
        || args.sizemap_format
        || args.fuzzy_format
        || args.sort_by == "size"
        || args.size_filter.is_some()
}

pub fn list_and_decorate_archive_entries(
    args: &Args,
    selection: &Selection,
    plugin_manager: &mut PluginManager,
    format: &str,
) -> Result<Vec<DecoratedEntry>> {
    use std::path::Path;

    let archive_path = Path::new(&args.directory);
    let lower = args.directory.to_lowercase();
    let entries = if lower.ends_with(".zip") {
        archive_lister::read_zip(archive_path)?
    } else if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        archive_lister::read_tar_gz(archive_path)?
    } else if lower.ends_with(".tar") {
        archive_lister::read_tar_file(archive_path)?
    } else {
        return Err(crate::error::LlaError::Other(
            "Unsupported archive format".to_string(),
        ));
    };

    let root_name = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();

    // Filter and options
    let mut filtered: Vec<DecoratedEntry> = Vec::with_capacity(entries.len());
    for mut entry in entries.into_iter() {
        let pb = PathBuf::from(&entry.path);

        // Exclude synthetic root from all views
        if pb == root_name {
            continue;
        }

        // For non-tree/non-recursive views, restrict to top-level only unless long format is used.
        // Long format on archives shows the full contents for convenience.
        let restrict_to_top_level =
            !args.tree_format && !args.recursive_format && !args.long_format;
        if restrict_to_top_level {
            let parent = pb.parent().map(|p| p.to_path_buf());
            if parent.as_deref() != Some(Path::new(&root_name)) {
                continue;
            }
        }

        let md = entry.metadata.clone().unwrap_or(EntryMetadata {
            size: 0,
            modified: 0,
            accessed: 0,
            created: 0,
            is_dir: false,
            is_file: false,
            is_symlink: false,
            permissions: 0,
            uid: 0,
            gid: 0,
            ..EntryMetadata::default()
        });

        if !selection.named(&pb) || !selection.metadata(&md, None) {
            continue;
        }
        plugin_manager.decorate_entry(&mut entry, format);
        filtered.push(entry);
    }

    Ok(filtered)
}

pub fn sort_files(
    mut files: Vec<DecoratedEntry>,
    sorter: &Arc<dyn FileSorter + Send + Sync>,
    args: &Args,
) -> Result<Vec<DecoratedEntry>> {
    let options = SortOptions {
        reverse: args.sort_reverse,
        dirs_first: args.sort_dirs_first,
        case_sensitive: args.sort_case_sensitive,
        natural: args.sort_natural,
    };
    sort_entries(&mut files, sorter.as_ref(), options);
    Ok(files)
}

pub fn create_sorter(args: &Args) -> Arc<dyn FileSorter + Send + Sync> {
    let sorter: Arc<dyn FileSorter + Send + Sync> = match args.sort_by.as_str() {
        "name" => Arc::new(AlphabeticalSorter),
        "size" => Arc::new(SizeSorter),
        "date" => Arc::new(DateSorter),
        _ => Arc::new(AlphabeticalSorter),
    };

    sorter
}

pub fn create_formatter(args: &Args, config: &Config) -> Box<dyn FileFormatter> {
    if args.fuzzy_format {
        Box::new(FuzzyFormatter::new(
            args.show_icons,
            args.permission_format.clone(),
        ))
    } else if args.long_format {
        let columns =
            add_requested_metadata_columns(parse_columns(&config.formatters.long.columns), args);
        Box::new(LongFormatter::new(
            args.show_icons,
            args.permission_format.clone(),
            args.hide_group,
            args.relative_dates,
            args.date_format.clone(),
            columns,
        ))
    } else if args.tree_format {
        Box::new(TreeFormatter::new(args.show_icons))
    } else if args.table_format {
        let columns =
            add_requested_metadata_columns(parse_columns(&config.formatters.table.columns), args);
        Box::new(TableFormatter::new(
            args.show_icons,
            args.permission_format.clone(),
            columns,
        ))
    } else if args.grid_format {
        Box::new(GridFormatter::new(
            args.show_icons,
            args.grid_ignore || config.formatters.grid.ignore_width,
            config.formatters.grid.max_width,
        ))
    } else if args.sizemap_format {
        Box::new(SizeMapFormatter::new(args.show_icons))
    } else if args.timeline_format {
        Box::new(TimelineFormatter::new(args.show_icons))
    } else if args.git_format {
        Box::new(GitFormatter::new(args.show_icons))
    } else if args.recursive_format {
        Box::new(RecursiveFormatter::new(args.show_icons))
    } else {
        Box::new(DefaultFormatter::new(args.show_icons))
    }
}

fn add_requested_metadata_columns(
    mut columns: Vec<crate::formatter::column_config::ColumnKey>,
    args: &Args,
) -> Vec<crate::formatter::column_config::ColumnKey> {
    use crate::formatter::column_config::ColumnKey;

    fn insert_before_name(columns: &mut Vec<ColumnKey>, column: ColumnKey) {
        if columns.contains(&column) {
            return;
        }
        let index = columns
            .iter()
            .position(|candidate| matches!(candidate, ColumnKey::Name))
            .unwrap_or(columns.len());
        columns.insert(index, column);
    }

    if args.show_inode && !columns.contains(&ColumnKey::Inode) {
        columns.insert(0, ColumnKey::Inode);
    }
    if args.show_hard_links {
        insert_before_name(&mut columns, ColumnKey::HardLinks);
    }
    if args.show_allocated_size {
        insert_before_name(&mut columns, ColumnKey::AllocatedSize);
    }
    if args.show_xattrs {
        insert_before_name(&mut columns, ColumnKey::Xattrs);
    }
    if args.show_context {
        insert_before_name(&mut columns, ColumnKey::Context);
    }
    if args.show_mounts {
        insert_before_name(&mut columns, ColumnKey::Mount);
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::{symlink, MetadataExt};

    fn args_with_include_dirs() -> Args {
        Args {
            changed: false,
            watch: false,
            explore: false,
            strict: false,
            print0: false,
            since: None,
            where_filters: vec![],
            explicit_depth: None,
            directories: vec![".".to_string()],
            directory: ".".to_string(),
            depth: None,
            long_format: false,
            tree_format: false,
            table_format: false,
            grid_format: false,
            grid_ignore: false,
            sizemap_format: false,
            timeline_format: false,
            git_format: false,
            fuzzy_format: false,
            fuzzy_mode: Default::default(),
            recursive_format: false,
            show_icons: false,
            hyperlinks: false,
            color_override: Some(false),
            sort_by: "name".to_string(),
            sort_reverse: false,
            sort_dirs_first: false,
            sort_case_sensitive: false,
            sort_natural: false,
            filter: None,
            size_filter: None,
            modified_filter: None,
            created_filter: None,
            case_sensitive: false,
            refine_filters: Vec::new(),
            enable_plugin: Vec::new(),
            disable_plugin: Vec::new(),
            plugins_dir: PathBuf::new(),
            include_dirs: true,
            dirs_only: false,
            files_only: false,
            symlinks_only: false,
            show_symlinks: false,
            no_dirs: false,
            no_files: false,
            no_symlinks: false,
            dereference_symlinks: false,
            show_symlink_target: true,
            no_dotfiles: false,
            dotfiles_only: false,
            respect_gitignore: false,
            permission_format: "symbolic".to_string(),
            hide_group: false,
            relative_dates: false,
            date_format: crate::config::DEFAULT_LONG_DATE_FORMAT.to_string(),
            show_inode: false,
            show_hard_links: false,
            show_allocated_size: false,
            show_xattrs: false,
            show_context: false,
            show_mounts: false,
            output_mode: OutputMode::Human,
            command: None,
            search: None,
            search_context: 2,
            search_pipelines: Vec::new(),
        }
    }

    #[test]
    fn skips_directory_sizes_for_non_size_human_views() {
        let mut args = args_with_include_dirs();
        args.grid_format = true;
        let config = Config::default();

        assert!(!needs_directory_sizes(&args, &config));
    }

    #[test]
    fn resolves_specialized_plugin_formats() {
        let mut args = args_with_include_dirs();
        args.sizemap_format = true;
        assert_eq!(get_format(&args), "sizemap");

        args.sizemap_format = false;
        args.timeline_format = true;
        assert_eq!(get_format(&args), "timeline");

        args.timeline_format = false;
        args.git_format = true;
        assert_eq!(get_format(&args), "git");
    }

    #[test]
    fn includes_directory_sizes_for_size_aware_views_and_outputs() {
        let config = Config::default();
        let mut long_args = args_with_include_dirs();
        long_args.long_format = true;
        assert!(needs_directory_sizes(&long_args, &config));

        let mut json_args = args_with_include_dirs();
        json_args.output_mode = OutputMode::Json { pretty: false };
        assert!(needs_directory_sizes(&json_args, &config));

        let mut sorted_args = args_with_include_dirs();
        sorted_args.sort_by = "size".to_string();
        assert!(needs_directory_sizes(&sorted_args, &config));
    }

    #[test]
    fn skips_directory_sizes_when_detailed_view_omits_size_column() {
        let mut args = args_with_include_dirs();
        args.long_format = true;
        let mut config = Config::default();
        config.formatters.long.columns = vec!["permissions".into(), "name".into()];

        assert!(!needs_directory_sizes(&args, &config));
    }

    #[test]
    fn iterative_directory_size_counts_files_and_skips_symlinks() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(root.path().join("one"), [0u8; 7]).unwrap();
        fs::write(nested.join("two"), [0u8; 11]).unwrap();

        #[cfg(unix)]
        std::os::unix::fs::symlink(root.path().join("one"), nested.join("link")).unwrap();

        assert_eq!(calculate_dir_size(root.path()).unwrap(), 18);
    }

    #[cfg(unix)]
    #[test]
    fn dereferenced_symlink_keeps_link_identity_and_uses_target_metadata() {
        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        let link = directory.path().join("link");
        fs::write(&target, vec![0u8; 1024]).unwrap();
        symlink(&target, &link).unwrap();

        let mut args = args_with_include_dirs();
        args.include_dirs = false;
        let (link_metadata, target_metadata) = metadata_for_path(&link, &args).unwrap();
        assert!(link_metadata.is_symlink);
        assert_ne!(link_metadata.size, 1024);
        assert!(target_metadata.is_some());

        args.dereference_symlinks = true;
        let (dereferenced, _) = metadata_for_path(&link, &args).unwrap();
        assert!(dereferenced.is_symlink);
        assert!(dereferenced.is_file);
        assert_eq!(dereferenced.size, 1024);
        assert_eq!(dereferenced.inode, fs::metadata(target).unwrap().ino());
    }
}
