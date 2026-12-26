//! Portable metadata inventories. Paths from a saved file are comparison keys only.
use crate::error::{LlaError, Result};
use crate::theme::report;
use clap::{App, Arg, ArgMatches};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, BufReader, Write},
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

pub enum Action {
    Save {
        root: PathBuf,
        output: PathBuf,
        hash: bool,
        json: bool,
    },
    Diff {
        before: PathBuf,
        after: PathBuf,
        json: bool,
    },
}
pub fn command<'a>() -> App<'a> {
    let json = Arg::new("json").long("json").help("Print a JSON summary");
    App::new("snapshot")
        .about("Save or compare directory inventories outside Git")
        .subcommand_required(true)
        .subcommand(
            App::new("save")
                .about("Save metadata, optionally including content hashes")
                .arg(Arg::new("root").default_value("."))
                .arg(
                    Arg::new("output")
                        .long("output")
                        .short('o')
                        .takes_value(true)
                        .required(true),
                )
                .arg(
                    Arg::new("hash")
                        .long("hash")
                        .help("Read and hash regular files"),
                )
                .arg(json.clone()),
        )
        .subcommand(
            App::new("diff")
                .about("Compare an inventory with a directory or another snapshot")
                .arg(Arg::new("before").required(true))
                .arg(Arg::new("after").default_value("."))
                .arg(json),
        )
}
pub fn parse(m: &ArgMatches) -> Result<Action> {
    match m.subcommand() {
        Some(("save", m)) => Ok(Action::Save {
            root: m.value_of("root").unwrap().into(),
            output: m.value_of("output").unwrap().into(),
            hash: m.is_present("hash"),
            json: m.is_present("json"),
        }),
        Some(("diff", m)) => Ok(Action::Diff {
            before: m.value_of("before").unwrap().into(),
            after: m.value_of("after").unwrap().into(),
            json: m.is_present("json"),
        }),
        _ => Err(LlaError::Parse("Use snapshot save or snapshot diff".into())),
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Inventory {
    format: String,
    root: PathBuf,
    hash: bool,
    complete: bool,
    skipped: Vec<String>,
    entries: BTreeMap<String, Item>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    kind: String,
    size: u64,
    modified_ns: u64,
    target: Option<PathBuf>,
    sha256: Option<String>,
}
fn collect(root: &Path, hash: bool, exclude: &Path) -> Result<Inventory> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(LlaError::Other("Snapshot root must be a directory".into()));
    }
    let mut inv = Inventory {
        format: "lla-snapshot-v1".into(),
        root: root.clone(),
        hash,
        complete: true,
        skipped: vec![],
        entries: BTreeMap::new(),
    };
    for result in walkdir::WalkDir::new(&root)
        .min_depth(1)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.file_name() != ".git" && e.path() != exclude)
    {
        let e = match result {
            Ok(e) => e,
            Err(err) => {
                inv.skipped.push(err.to_string());
                continue;
            }
        };
        let rel = e.path().strip_prefix(&root).unwrap();
        let Some(name) = rel.to_str() else {
            inv.skipped.push(rel.display().to_string());
            continue;
        };
        let name = if cfg!(windows) {
            name.replace('\\', "/")
        } else {
            name.to_owned()
        };
        match inspect(e.path(), hash) {
            Ok(item) => {
                inv.entries.insert(name, item);
            }
            Err(err) => inv.skipped.push(format!("{name}: {err}")),
        }
    }
    inv.complete = inv.skipped.is_empty();
    Ok(inv)
}
fn inspect(p: &Path, hash: bool) -> io::Result<Item> {
    let meta = p.symlink_metadata()?;
    let kind = if meta.is_symlink() {
        "link"
    } else if meta.is_file() {
        "file"
    } else if meta.is_dir() {
        "dir"
    } else {
        "other"
    };
    let target = if meta.is_symlink() {
        Some(fs::read_link(p)?)
    } else {
        None
    };
    let sha256 = if hash && meta.is_file() {
        let mut state = Sha256::new();
        let mut f = fs::File::open(p)?;
        let n = io::copy(&mut f, &mut state)?;
        if n != meta.len() || f.metadata()?.modified()? != meta.modified()? {
            return Err(io::Error::other("file changed during snapshot"));
        }
        Some(format!("{:x}", state.finalize()))
    } else {
        None
    };
    let modified_ns = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .min(u64::MAX as u128) as u64;
    Ok(Item {
        kind: kind.into(),
        size: meta.len(),
        modified_ns,
        target,
        sha256,
    })
}
fn load(path: &Path) -> Result<Inventory> {
    let inv: Inventory = serde_json::from_reader(BufReader::new(fs::File::open(path)?))
        .map_err(|err| LlaError::Parse(format!("Invalid snapshot: {err}")))?;
    if inv.format != "lla-snapshot-v1"
        || inv.complete != inv.skipped.is_empty()
        || inv.entries.iter().any(|(path, e)| {
            path.is_empty()
                || Path::new(path)
                    .components()
                    .any(|c| !matches!(c, Component::Normal(_)))
                || !matches!(e.kind.as_str(), "link" | "file" | "dir" | "other")
                || (e.kind == "link") != e.target.is_some()
                || (inv.hash && e.kind == "file") != e.sha256.is_some()
                || e.sha256
                    .as_ref()
                    .is_some_and(|h| h.len() != 64 || !h.bytes().all(|b| b.is_ascii_hexdigit()))
        })
    {
        return Err(LlaError::Parse(
            "Unsupported or inconsistent inventory".into(),
        ));
    }
    Ok(inv)
}
fn compare(a: &Inventory, b: &Inventory) -> BTreeMap<String, &'static str> {
    let mut rows = BTreeMap::new();
    let names: BTreeSet<_> = a.entries.keys().chain(b.entries.keys()).collect();
    for name in names {
        let status = match (a.entries.get(name), b.entries.get(name)) {
            (None, Some(_)) if a.complete => "added",
            (Some(_), None) if b.complete => "removed",
            (Some(l), Some(r)) if l.kind != r.kind || l.target != r.target => "type or target",
            (Some(l), Some(r))
                if l.kind == "file"
                    && (l.size != r.size || a.hash && b.hash && l.sha256 != r.sha256) =>
            {
                "content"
            }
            (Some(l), Some(r)) if l.modified_ns != r.modified_ns => "metadata",
            (Some(_), Some(_)) => continue,
            _ => "unknown",
        };
        rows.insert(name.clone(), status);
    }
    rows
}

fn print_skipped(scope: &str, inventory: &Inventory) {
    if !inventory.complete {
        println!(
            "\n{}",
            report::warning(format!("{scope} · {} skipped", inventory.skipped.len()))
        );
        for entry in &inventory.skipped {
            println!("  {}", report::text(report::plain(entry)));
        }
    }
}

pub fn run(action: &Action) -> Result<()> {
    match action {
        Action::Save {
            root,
            output,
            hash,
            json,
        } => {
            let full = std::path::absolute(output)?;
            let dir = full
                .parent()
                .ok_or_else(|| LlaError::Other("Missing output directory".into()))?
                .canonicalize()?;
            let path = dir.join(
                full.file_name()
                    .ok_or_else(|| LlaError::Other("Invalid snapshot filename".into()))?,
            );
            if path.symlink_metadata().is_ok() {
                return Err(LlaError::Other(format!(
                    "{} already exists. Choose a new output file.",
                    output.display()
                )));
            }
            let inv = collect(root, *hash, &path)?;
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            {
                let mut w = io::BufWriter::new(&mut temp);
                serde_json::to_writer(&mut w, &inv)?;
                w.flush()?;
            }
            temp.as_file().sync_all()?;
            temp.persist_noclobber(path).map_err(|e| e.error)?;
            if *json {
                println!(
                    "{}",
                    serde_json::json!({"snapshot":output,"entries":inv.entries.len(),"complete":inv.complete,"skipped":inv.skipped,"hash":hash})
                )
            } else {
                println!(
                    "{}",
                    report::heading(if inv.complete {
                        "Snapshot saved"
                    } else {
                        "Partial snapshot saved"
                    })
                );
                println!("{}", report::path_field("Output", output.display()));
                println!("{}", report::path_field("Directory", inv.root.display()));
                println!("{}", report::field("Entries", inv.entries.len()));
                println!(
                    "{}",
                    report::field(
                        "Inventory",
                        if *hash {
                            "Metadata and SHA-256 hashes"
                        } else {
                            "Metadata only"
                        }
                    )
                );
                println!(
                    "{}",
                    report::field_with("Recovery", "No file contents are stored.", |s| {
                        report::muted(s)
                    })
                );
                print_skipped("Incomplete inventory", &inv);
            }
            if !inv.complete {
                return Err(LlaError::Other(format!(
                    "Partial inventory, {} items skipped",
                    inv.skipped.len()
                )));
            }
        }
        Action::Diff {
            before,
            after,
            json,
        } => {
            let a = load(before)?;
            let b = if after.is_dir() {
                collect(after, a.hash, &before.canonicalize()?)?
            } else {
                load(after)?
            };
            let rows = compare(&a, &b);
            let complete = a.complete && b.complete;
            let checked = a.hash && b.hash;
            if *json {
                println!(
                    "{}",
                    serde_json::json!({"complete":complete,"hashed":checked,"changes":rows,"skipped":[a.skipped,b.skipped]})
                )
            } else {
                super::diff::print_comparison(
                    &before.display().to_string(),
                    &after.display().to_string(),
                );
                if a.root == b.root {
                    println!("{}", report::path_field("Directory", a.root.display()));
                } else {
                    println!("{}", report::path_field("Original root", a.root.display()));
                    println!("{}", report::path_field("Current root", b.root.display()));
                }
                if checked {
                    println!(
                        "{}",
                        report::field("Checks", "File contents checked by hash")
                    );
                } else {
                    println!(
                        "{}",
                        report::field_with(
                            "Checks",
                            "Metadata comparison only. Equal-sized contents are unverified.",
                            |s| report::warning(s),
                        )
                    );
                }
                if !rows.is_empty() {
                    println!(
                        "\n{}",
                        report::heading(format!("Paths to review · {}", rows.len()))
                    );
                }
                for (name, status) in &rows {
                    let label = match *status {
                        "added" => report::success("Added         "),
                        "removed" => report::danger("Removed       "),
                        "type or target" => report::warning("Type or target"),
                        "content" => report::warning("Content       "),
                        "metadata" => report::highlight("Metadata      "),
                        _ => report::warning("Unknown       "),
                    };
                    println!(
                        "{}",
                        report::row(2, &[label, report::path(report::plain(name))])
                    );
                }
                if rows.is_empty() && complete {
                    println!(
                        "  {}",
                        report::success("No changes detected within the compared scope.")
                    );
                }
                print_skipped("Before", &a);
                print_skipped("After", &b);
            }
            if !complete {
                return Err(LlaError::Other(
                    "Partial inventory. Inaccessible paths are unknown.".into(),
                ));
            }
        }
    }
    Ok(())
}
