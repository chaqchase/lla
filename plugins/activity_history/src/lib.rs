use lla_plugin_sdk::{
    interface::proto, manifest_action_infos, response, value, ActionArguments, ActionArgumentsExt,
    ActionError, DecoratedEntryExt, Plugin,
};
use lla_plugin_utils::git_history::{self, History, Mode};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct ActivityInfo {
    commits: u64,
    timestamp: u64,
    author: String,
    commit: String,
    days_since: u64,
}

#[derive(Default)]
struct ActivityHistoryPlugin;

impl ActivityHistoryPlugin {
    fn activity(row: &History, now: u64) -> ActivityInfo {
        ActivityInfo {
            commits: row.commits,
            timestamp: row.timestamp,
            author: row.author.clone(),
            commit: row.latest.clone(),
            days_since: now.saturating_sub(row.timestamp) / 86_400,
        }
    }

    fn decorate(
        mut entry: proto::DecoratedEntry,
        info: Option<ActivityInfo>,
    ) -> proto::DecoratedEntry {
        if let Some(info) = info {
            entry.insert_field(
                "activity_commits",
                value::integer(info.commits as i64),
                info.commits.to_string(),
            );
            entry.insert_field(
                "activity_last_commit",
                value::timestamp(info.timestamp),
                info.timestamp.to_string(),
            );
            entry.insert_field("activity_author", value::string(&info.author), info.author);
            entry.insert_field("activity_commit", value::string(&info.commit), info.commit);
            entry.insert_field(
                "activity_days_since",
                value::integer(info.days_since as i64),
                info.days_since.to_string(),
            );
        }
        entry
    }

    fn inspect(path: PathBuf) -> Result<proto::TypedValue, ActionError> {
        if !path.exists() {
            return Err(ActionError::invalid_argument(
                "path",
                format!("path does not exist: {}", path.display()),
            ));
        }
        let info = git_history::load([path.as_path()], Mode::Activity)
            .get(&path)
            .map(|row| Self::activity(row, now_timestamp()));
        Ok(value::object([
            ("path".to_string(), value::path(path.to_string_lossy())),
            ("tracked".to_string(), value::boolean(info.is_some())),
            (
                "commits".to_string(),
                value::integer(info.as_ref().map_or(0, |info| info.commits) as i64),
            ),
            (
                "last_commit".to_string(),
                info.as_ref()
                    .map_or_else(value::null, |info| value::timestamp(info.timestamp)),
            ),
            (
                "author".to_string(),
                value::string(info.as_ref().map_or("", |info| info.author.as_str())),
            ),
            (
                "commit".to_string(),
                value::string(info.as_ref().map_or("", |info| info.commit.as_str())),
            ),
            (
                "days_since".to_string(),
                value::integer(info.as_ref().map_or(0, |info| info.days_since) as i64),
            ),
        ]))
    }
}

impl Plugin for ActivityHistoryPlugin {
    fn decorate_entry(&mut self, entry: proto::DecoratedEntry) -> proto::DecoratedEntry {
        self.decorate_batch(vec![entry], "timeline").pop().unwrap()
    }

    fn decorate_batch(
        &mut self,
        entries: Vec<proto::DecoratedEntry>,
        _format: &str,
    ) -> Vec<proto::DecoratedEntry> {
        let now = now_timestamp();
        let stats = git_history::load(entries.iter().map(|e| Path::new(&e.path)), Mode::Activity);
        entries
            .into_iter()
            .map(|entry| {
                let info = stats
                    .get(Path::new(&entry.path))
                    .map(|row| Self::activity(row, now));
                Self::decorate(entry, info)
            })
            .collect()
    }

    fn format_field(&mut self, entry: proto::DecoratedEntry, format: String) -> Option<String> {
        if format != "timeline" {
            return None;
        }
        let commit = entry.custom_fields.get("activity_commit")?;
        let commits = entry.custom_fields.get("activity_commits")?;
        let author = entry.custom_fields.get("activity_author")?;
        let days = entry.custom_fields.get("activity_days_since")?;
        Some(format!(
            "[commit:{} · {} commits · {}d · {}]",
            short_commit(commit),
            commits,
            days,
            author
        ))
    }

    fn run_action(&mut self, action: String, arguments: ActionArguments) -> proto::ActionResponse {
        if action != "inspect" {
            return response::error(ActionError::new(
                "unknown-action",
                format!("plugin does not implement action '{action}'"),
            ));
        }
        let result = arguments
            .path("path")
            .and_then(|path| {
                path.ok_or_else(|| ActionError::invalid_argument("path", "path is required"))
            })
            .and_then(Self::inspect);
        match result {
            Ok(value) => response::value(value),
            Err(error) => response::error(error),
        }
    }

    fn registered_actions(&mut self) -> Vec<proto::ActionInfo> {
        manifest_action_infos(include_str!("../plugin.toml"))
    }
}

fn short_commit(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

fn now_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

lla_plugin_sdk::export_plugin!(ActivityHistoryPlugin);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_preserves_latest_commit_and_age() {
        let row = History {
            commits: 2,
            timestamp: 172800,
            author: "Ada".into(),
            latest: "abcdef123456789".into(),
            ..Default::default()
        };
        let info = ActivityHistoryPlugin::activity(&row, 345600);
        assert_eq!(info.commits, 2);
        assert_eq!(info.author, "Ada");
        assert_eq!(info.days_since, 2);
        assert_eq!(short_commit(&info.commit), "abcdef1");
    }
}
