//! One stdout frame per invocation. Each root may independently succeed or fail.
use super::{
    args::{Args, OutputMode},
    file_utils, search,
};
use crate::{
    config::Config,
    error::Result,
    formatter::{csv as rows, json, serializable::to_serializable},
    plugin::PluginManager,
    utils::hyperlink,
};
use std::{
    io::{self, Write},
    path::Path,
};

pub fn run(args: &mut Args, config: &Config, plugins: &mut PluginManager) -> Result<bool> {
    if args.search.is_some() {
        return search::run_search(args, config, plugins);
    }
    let mode = args.output_mode;
    hyperlink::set_enabled(args.hyperlinks && mode == OutputMode::Human && !args.print0);
    let mut out = io::BufWriter::new(io::stdout());
    let mut csv = csv::Writer::from_writer(io::stdout());
    if matches!(mode, OutputMode::Json { .. }) {
        out.write_all(b"[")?
    }
    if mode == OutputMode::Csv {
        if args.changed {
            csv.write_record([
                "path",
                "previous_path",
                "index",
                "worktree",
                "comparison",
                "exists",
                "metadata",
            ])?;
        } else {
            rows::header(&mut csv)?
        }
    }
    let mut repos = super::changes::RepositoryCache::default();
    let mut ok = true;
    let mut first = true;
    let multiple = args.directories.len() > 1;
    for root in std::mem::take(&mut args.directories) {
        args.directory = root;
        if !args.print0 && mode == OutputMode::Human {
            super::jump::record_visit(&args.directory, config)
        }
        let listing = match file_utils::collect(args, config, plugins, &mut repos) {
            Ok(l) => l,
            Err(e) => {
                crate::print_error(&crate::with_path(e, args));
                ok = false;
                continue;
            }
        };
        if args.strict && listing.incomplete {
            ok = false
        }
        if mode == OutputMode::Human && !args.print0 {
            if multiple && Path::new(&args.directory).is_dir() {
                if !first {
                    writeln!(out)?
                }
                writeln!(
                    out,
                    "{}:",
                    crate::theme::report::heading(crate::theme::report::plain(&args.directory))
                )?;
            }
            let text = file_utils::render(args, config, plugins, &listing)?;
            if !text.is_empty() {
                writeln!(out, "{text}")?
            }
            first = false;
            continue;
        }
        for entry in &listing.entries {
            let path = Path::new(&entry.path);
            if args.print0 {
                if entry.metadata.is_some() {
                    let path = listing
                        .native
                        .get(&entry.path)
                        .map(|p| p.as_path())
                        .unwrap_or(path);
                    #[cfg(unix)]
                    out.write_all(path.as_os_str().as_encoded_bytes())?;
                    #[cfg(not(unix))]
                    out.write_all(path.to_string_lossy().as_bytes())?;
                    out.write_all(b"\0")?;
                }
                continue;
            }
            let pretty = matches!(mode, OutputMode::Json { pretty: true });
            if matches!(mode, OutputMode::Json { .. }) && !first {
                out.write_all(b",")?
            }
            if let Some(c) = listing.changes.files.get(path).filter(|_| args.changed) {
                let rec = json::change(entry, c);
                if mode == OutputMode::Csv {
                    csv.serialize((
                        rec.path,
                        rec.previous_path,
                        rec.index,
                        rec.worktree,
                        rec.comparison,
                        rec.exists,
                        serde_json::to_string(&rec.metadata)?,
                    ))?;
                } else {
                    json::write_row(&mut out, &rec, pretty)?
                }
            } else {
                let serial = to_serializable(entry, listing.changes.status(path));
                if mode == OutputMode::Csv {
                    rows::row(&mut csv, serial)?
                } else {
                    json::write_row(&mut out, &serial, pretty)?
                }
            }
            if mode == OutputMode::Ndjson {
                writeln!(out)?
            }
            first = false;
        }
    }
    if matches!(mode, OutputMode::Json { .. }) {
        out.write_all(b"]")?
    }
    out.flush()?;
    csv.flush()?;
    Ok(ok)
}
