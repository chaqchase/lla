//! Parsing for scan and its standalone history/protection operations.
use crate::error::{LlaError, Result};
use clap::{App, Arg, ArgGroup, ArgMatches, ValueHint};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(crate) enum Operation {
    History,
    Restore(String),
    Protect(PathBuf),
    Unprotect(PathBuf),
    Pins,
    Baselines,
    ClearBaselines,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ScanOptions {
    pub path: Option<String>,
    pub json: bool,
    pub report: bool,
    pub top: usize,
    pub duplicates: bool,
    pub quarantine: bool,
    pub pins: Vec<PathBuf>,
    pub save: Option<PathBuf>,
    pub compare: Option<String>,
    pub remember: bool,
    pub retain: Option<usize>,
    pub operation: Option<Operation>,
}

pub(crate) fn command<'help>() -> App<'help> {
    let flag = |name, help| Arg::new(name).long(name).help(help);
    let value = |name, label, help| flag(name, help).takes_value(true).value_name(label);
    let path = |name, help| value(name, "PATH", help).value_hint(ValueHint::AnyPath);
    App::new("scan")
        .about("See what is filling your disk and clean it up")
        .long_about("Scan your home folder or PATH. Press d for system Trash, Q for recoverable quarantine, or ? for help. Reports and comparisons are read-only. Save complete folder totals with --save FILE or retain a local baseline with --remember.")
        .arg(Arg::new("path").index(1).value_hint(ValueHint::DirPath).help("Folder to scan instead of your home folder"))
        .arg(flag("report", "Print a summary instead of opening the interactive view"))
        .arg(flag("json", "Print the results as JSON").conflicts_with("report"))
        .arg(value("top", "N", "Limit each summary section (default: 10)"))
        .arg(flag("no-duplicates", "Skip duplicate verification"))
        .arg(flag("quarantine", "Use managed quarantine instead of system Trash for d").conflicts_with_all(&["json","report","save","compare","remember"]))
        .arg(path("pin", "Protect a path during this scan (repeatable)").multiple_occurrences(true))
        .arg(path("protect", "Persistently protect a file or folder"))
        .arg(path("unprotect", "Remove a persistent pin"))
        .arg(flag("pins", "List persistent protections"))
        .arg(flag("history", "Show cleanup results and available restore IDs"))
        .arg(value("restore", "ID", "Restore a managed quarantine item without overwriting"))
        .arg(value("save", "FILE", "Save uncapped usage totals to a new file").value_hint(ValueHint::FilePath))
        .arg(value("compare", "ID_OR_FILE", "Compare this scan with a saved usage baseline"))
        .arg(flag("remember", "Save a managed baseline for this scan"))
        .arg(value("retain", "N", "Keep the newest N managed baselines (default: 10)").requires("remember"))
        .arg(flag("baselines", "List local disk usage baselines"))
        .arg(flag("clear-baselines", "Clear managed usage baselines, keeping recovery data"))
        .group(ArgGroup::new("operation").args(&["history","restore","baselines","clear-baselines","pins","protect","unprotect"])
            .conflicts_with_all(&["path","pin","top","save","compare","no-duplicates","remember","quarantine"]))
}

impl ScanOptions {
    pub(crate) fn parse(m: &ArgMatches) -> Result<Self> {
        let number = |name: &str| {
            m.value_of(name)
                .map(|raw| {
                    let value = raw
                        .parse::<usize>()
                        .map_err(|_| LlaError::Parse(format!("--{name} expects an integer")))?;
                    match (name, value) {
                        ("top", 0) => Ok(10),
                        (_, 0) => Err(LlaError::Parse(format!(
                            "--{name} expects a positive integer"
                        ))),
                        _ => Ok(value),
                    }
                })
                .transpose()
        };
        let operation = if m.is_present("history") {
            Some(Operation::History)
        } else if m.is_present("baselines") {
            Some(Operation::Baselines)
        } else if m.is_present("clear-baselines") {
            Some(Operation::ClearBaselines)
        } else if m.is_present("pins") {
            Some(Operation::Pins)
        } else if let Some(id) = m.value_of("restore") {
            Some(Operation::Restore(id.into()))
        } else if let Some(path) = m.value_of("protect") {
            Some(Operation::Protect(path.into()))
        } else {
            m.value_of("unprotect")
                .map(|p| Operation::Unprotect(p.into()))
        };
        Ok(Self {
            path: m.value_of("path").map(String::from),
            json: m.is_present("json"),
            report: m.is_present("report"),
            top: number("top")?.unwrap_or(10),
            duplicates: !m.is_present("no-duplicates"),
            quarantine: m.is_present("quarantine"),
            pins: m
                .values_of("pin")
                .into_iter()
                .flatten()
                .map(PathBuf::from)
                .collect(),
            save: m.value_of("save").map(PathBuf::from),
            compare: m.value_of("compare").map(String::from),
            remember: m.is_present("remember"),
            retain: number("retain")?,
            operation,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compares_and_records_with_pins_but_cannot_combine_actions() {
        let matches = command()
            .try_get_matches_from([
                "scan",
                ".",
                "--compare",
                "x",
                "--pin",
                "a",
                "--pin",
                "b",
                "--remember",
                "--retain",
                "2",
                "--json",
            ])
            .unwrap();
        let opts = ScanOptions::parse(&matches).unwrap();
        assert_eq!(opts.pins.len(), 2);
        assert_eq!(opts.retain, Some(2));
        let legacy = command()
            .try_get_matches_from(["scan", "--top", "0"])
            .unwrap();
        assert_eq!(ScanOptions::parse(&legacy).unwrap().top, 10);
        assert!(command()
            .try_get_matches_from(["scan", "--history", "--restore", "abc"])
            .is_err());
        assert!(command()
            .try_get_matches_from(["scan", "--clear-baselines", "."])
            .is_err());
        assert!(command()
            .try_get_matches_from(["scan", "--retain", "2"])
            .is_err());
    }
}
