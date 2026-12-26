//! Resolve only explicitly enabled providers. A requested field may belong to a
//! different presentation (for example a Git score requested in a table).
use super::{catalog, typed_value_matches_field, PluginManager};
use crate::commands::args::Args;
use crate::error::{LlaError, Result};
use crate::filter::{parse_size_range, parse_time_range};
use lla_plugin_interface::{
    manifest::{FieldDescriptor, FieldType, PluginManifest},
    proto::{self, plugin_message::Message, typed_value::Value, DecoratedEntry, PluginMessage},
    MAX_BATCH_ENTRIES,
};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug)]
struct Field {
    provider: String,
    descriptor: FieldDescriptor,
    // Qualified keys isolate collisions without replacing another plugin's value.
    key: String,
}

fn resolve(
    manifests: &HashMap<String, PluginManifest>,
    enabled: &HashSet<String>,
    dirs: &[PathBuf],
    key: &str,
    sorting: bool,
) -> Result<Field> {
    let mut candidates = manifests
        .values()
        .filter(|m| enabled.contains(&m.plugin.name))
        .flat_map(|m| {
            m.fields
                .iter()
                .filter(move |f| f.name == key || format!("{}.{}", m.plugin.name, f.name) == key)
                .map(move |f| (&m.plugin.name, f))
        });
    let Some((name, field)) = candidates.next() else {
        return Err(LlaError::Parse(catalog::unavailable_field(dirs, key)?));
    };
    if let Some((other, descriptor)) = candidates.next() {
        let mut alternatives = vec![
            format!("{name}.{}", field.name),
            format!("{other}.{}", descriptor.name),
        ];
        alternatives.extend(candidates.map(|(n, d)| format!("{n}.{}", d.name)));
        alternatives.sort();
        return Err(LlaError::Parse(format!(
            "Ambiguous plugin field '{key}'. Use a qualified field such as {}.",
            alternatives.join(" or ")
        )));
    }
    if (sorting && !field.sortable) || (!sorting && !field.filterable) {
        let option = if sorting { "--sort" } else { "--where" };
        return Err(LlaError::Parse(format!(
            "Field '{key}' does not support {option}"
        )));
    }
    Ok(Field {
        provider: name.clone(),
        descriptor: field.clone(),
        key: key.to_string(),
    })
}

fn parse_value(field: FieldType, input: &str) -> Result<Value> {
    let invalid = || LlaError::Parse(format!("Expected {field:?} value, got '{input}'"));
    let text = input.trim();
    if text.is_empty() {
        return Err(invalid());
    }
    let raw = match text.as_bytes()[0] {
        b'\'' | b'"'
            if text.len() >= 2 && text.as_bytes()[0] == text.as_bytes()[text.len() - 1] =>
        {
            &text[1..text.len() - 1]
        }
        b'\'' | b'"' => return Err(invalid()),
        _ => text,
    };
    Ok(match field {
        FieldType::String => Value::StringValue(raw.to_owned()),
        FieldType::Path => Value::PathValue(raw.to_owned()),
        FieldType::Integer => Value::IntegerValue(raw.parse().map_err(|_| invalid())?),
        FieldType::Float => Value::FloatValue(
            raw.parse::<f64>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(invalid)?,
        ),
        FieldType::Boolean => Value::BooleanValue(raw.parse().map_err(|_| invalid())?),
        FieldType::Bytes => {
            if raw.contains("..") || !raw.starts_with(|c: char| c.is_ascii_digit()) {
                return Err(invalid());
            }
            let bytes = match raw.parse::<u64>() {
                Ok(value) => value,
                Err(_) => parse_size_range(raw)?.min.ok_or_else(invalid)?.value,
            };
            Value::BytesValue(bytes)
        }
        FieldType::Timestamp => {
            if raw.contains("..") || raw.starts_with(['<', '>', '=']) {
                return Err(invalid());
            }
            let seconds = match raw.parse::<u64>() {
                Ok(seconds) => seconds,
                Err(_) => parse_time_range(raw, SystemTime::now())?
                    .earliest
                    .ok_or_else(invalid)?
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| invalid())?
                    .as_secs(),
            };
            Value::TimestampValue(seconds)
        }
    })
}

fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    use Value::*;
    match (a, b) {
        (StringValue(l), StringValue(r)) | (PathValue(l), PathValue(r)) => Some(l.cmp(r)),
        (IntegerValue(l), IntegerValue(r)) => Some(l.cmp(r)),
        (BytesValue(l), BytesValue(r)) | (TimestampValue(l), TimestampValue(r)) => Some(l.cmp(r)),
        (FloatValue(l), FloatValue(r)) => l.partial_cmp(r),
        (BooleanValue(l), BooleanValue(r)) => Some(l.cmp(r)),
        _ => None,
    }
}

fn get<'a>(entry: &'a DecoratedEntry, key: &str) -> Option<&'a Value> {
    entry
        .typed_fields
        .get(key)?
        .value
        .as_ref()
        .filter(|v| !matches!(v, Value::NullValue(_)))
}

fn order(entries: &mut [DecoratedEntry], key: &str, reverse: bool, dirs_first: bool) {
    entries.sort_by(|a, b| {
        let dir = |e: &DecoratedEntry| dirs_first && e.metadata.as_ref().is_some_and(|m| m.is_dir);
        match (get(a, key), get(b, key)) {
            (Some(x), Some(y)) => {
                let result = compare(x, y).unwrap_or(Ordering::Equal);
                dir(b)
                    .cmp(&dir(a))
                    .then(if reverse { result.reverse() } else { result })
            }
            (None, None) => dir(b).cmp(&dir(a)),
            (None, _) => Ordering::Greater,
            (_, None) => Ordering::Less,
        }
        .then_with(|| a.path.cmp(&b.path))
    });
}

fn condition(expr: &str) -> Result<(&str, &str, &str)> {
    let invalid = || {
        LlaError::Parse(format!(
            "Invalid --where '{expr}'. Try --where 'change_risk_score >= 70'."
        ))
    };
    let index = expr.find(['>', '<', '!', '=']).ok_or_else(invalid)?;
    let (field, rest) = expr.split_at(index);
    let op = ["<=", ">=", "==", "!=", "=", "<", ">"]
        .into_iter()
        .find(|op| rest.starts_with(op))
        .ok_or_else(invalid)?;
    let literal = rest[op.len()..].trim();
    if field.trim().is_empty() || literal.is_empty() || literal.starts_with(['=', '<', '>', '!']) {
        return Err(invalid());
    }
    Ok((field.trim(), op, literal))
}

fn matches_condition(value: &Value, op: &str, literal: &Value) -> bool {
    compare(value, literal).is_some_and(|ord| match op {
        "=" | "==" => ord.is_eq(),
        "!=" => ord.is_ne(),
        ">" => ord.is_gt(),
        "<" => ord.is_lt(),
        ">=" => ord.is_ge(),
        "<=" => ord.is_le(),
        _ => false,
    })
}

impl PluginManager {
    /// Apply typed conditions and return whether the provider also performed sorting.
    pub fn query(&mut self, entries: &mut Vec<DecoratedEntry>, args: &Args) -> Result<bool> {
        let plugin_sort = !matches!(args.sort_by.as_str(), "name" | "size" | "date");
        if !plugin_sort && args.where_filters.is_empty() {
            return Ok(false);
        }
        let mut fields = BTreeMap::new();
        let mut conditions = Vec::new();
        let dirs = self.config.plugin_search_paths(None);
        for expr in &args.where_filters {
            let (key, op, input) = condition(expr)?;
            let field = resolve(&self.manifests, &self.enabled_plugins, &dirs, key, false)?;
            conditions.push((key, op, parse_value(field.descriptor.field_type, input)?));
            fields.insert(key, field);
        }
        if plugin_sort {
            fields.insert(
                args.sort_by.as_str(),
                resolve(
                    &self.manifests,
                    &self.enabled_plugins,
                    &dirs,
                    &args.sort_by,
                    true,
                )?,
            );
        }
        let mut requests: BTreeMap<&str, Vec<&Field>> = BTreeMap::new();
        for field in fields.values() {
            requests.entry(&field.provider).or_default().push(field);
        }
        // Deleted Git paths have no metadata. Keep them as missing for a
        // sort and exclude them from every condition, including !=.
        let mut deleted = Vec::new();
        if args.changed {
            entries.retain_mut(|entry| {
                if entry.metadata.is_none() {
                    deleted.push(std::mem::take(entry));
                    return false;
                }
                true
            });
        }
        for (name, fields) in requests {
            self.query_provider(
                entries,
                name,
                &fields,
                crate::commands::file_utils::get_format(args),
            )?;
        }
        entries.retain(|entry| {
            conditions.iter().all(|(key, op, rhs)| {
                get(entry, key).is_some_and(|v| matches_condition(v, op, rhs))
            })
        });
        if conditions.is_empty() {
            entries.extend(deleted);
        }
        if plugin_sort {
            order(
                entries,
                &args.sort_by,
                args.sort_reverse,
                args.sort_dirs_first,
            );
        }
        Ok(plugin_sort)
    }

    fn query_provider(
        &self,
        entries: &mut [DecoratedEntry],
        name: &str,
        fields: &[&Field],
        view: &str,
    ) -> Result<()> {
        let format = self.manifests[name]
            .capabilities
            .formats
            .first()
            .map_or("default", String::as_str);
        let invalid = || LlaError::Plugin(format!("Plugin '{name}' returned invalid field data"));
        // Reuse typed data already returned by this provider's canonical
        // format. Qualified names must use an isolated request for collisions.
        let reusable = super::normalize_plugin_format(view) == Some(format)
            && fields.iter().all(|f| f.key == f.descriptor.name);
        for chunk in entries.chunks_mut(MAX_BATCH_ENTRIES) {
            if reusable
                && chunk
                    .iter()
                    .any(|e| fields.iter().any(|f| e.typed_fields.contains_key(&f.key)))
                && chunk.iter().all(|e| {
                    fields.iter().all(|f| match e.typed_fields.get(&f.key) {
                        Some(v) => typed_value_matches_field(v, f.descriptor.field_type),
                        None => !e.custom_fields.contains_key(&f.key),
                    })
                })
            {
                continue;
            }
            // Ignore any previous provider's values. API v3 permits field-name collisions.
            let clean = chunk
                .iter()
                .map(|e| DecoratedEntry {
                    path: e.path.clone(),
                    metadata: e.metadata.clone(),
                    ..Default::default()
                })
                .collect::<Vec<_>>();
            let request = PluginMessage {
                message: Some(Message::DecorateBatch(proto::BatchDecorateRequest {
                    entries: clean.clone(),
                    format: format.to_string(),
                })),
            };
            let values = match self.send_request(name, request) {
                Ok(PluginMessage {
                    message: Some(Message::DecorateBatchResponse(batch)),
                }) if batch.entries.len() == chunk.len() => batch.entries,
                Ok(PluginMessage {
                    message: Some(Message::DecorateBatchResponse(_)),
                }) => return Err(invalid()),
                _ => clean
                    .into_iter()
                    .map(|entry| {
                        let response = self.send_request(
                            name,
                            PluginMessage {
                                message: Some(Message::Decorate(entry)),
                            },
                        )?;
                        match response.message {
                            Some(Message::DecoratedResponse(decorated)) => Ok(decorated),
                            _ => Err(invalid()),
                        }
                    })
                    .collect::<Result<Vec<_>>>()?,
            };
            for (entry, decorated) in chunk.iter_mut().zip(values) {
                if entry.path != decorated.path {
                    return Err(invalid());
                }
                for field in fields {
                    let desc = &field.descriptor;
                    let typed = if let Some(typed) = decorated.typed_fields.get(&desc.name) {
                        if !matches!(typed.value, None | Some(Value::NullValue(_)))
                            && !typed_value_matches_field(typed, desc.field_type)
                        {
                            return Err(invalid());
                        }
                        typed.clone()
                    } else if let Some(raw) = decorated.custom_fields.get(&desc.name) {
                        proto::TypedValue {
                            value: Some(match desc.field_type {
                                FieldType::String => Value::StringValue(raw.clone()),
                                FieldType::Path => Value::PathValue(raw.clone()),
                                _ => parse_value(desc.field_type, raw)?,
                            }),
                        }
                    } else {
                        proto::TypedValue::default()
                    };
                    entry.typed_fields.insert(field.key.clone(), typed);
                    if let Some(text) = decorated.custom_fields.get(&desc.name) {
                        entry.custom_fields.insert(field.key.clone(), text.clone());
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_conditions_compare_raw_values() {
        assert!(matches_condition(
            &Value::BytesValue(1_073_741_825),
            ">",
            &parse_value(FieldType::Bytes, "1GiB").unwrap()
        ));
        assert!(matches_condition(
            &Value::IntegerValue(100),
            ">=",
            &parse_value(FieldType::Integer, "70").unwrap()
        ));
        assert!(matches_condition(
            &Value::TimestampValue(86_400),
            "=",
            &parse_value(FieldType::Timestamp, "1970-01-02").unwrap()
        ));
        assert_eq!(
            condition("git_branch = 'a=b'").unwrap(),
            ("git_branch", "=", "'a=b'")
        );
        assert!(condition("x <=> 1").is_err());
        assert!(parse_value(FieldType::Float, "NaN").is_err());
        assert!(parse_value(FieldType::Boolean, "not-a-bool").is_err());
    }

    #[test]
    fn field_resolution_obeys_provider_and_manifest() {
        let all = catalog::bundled()
            .unwrap()
            .into_iter()
            .map(|m| (m.plugin.name.clone(), m))
            .collect::<HashMap<_, _>>();
        let enabled = HashSet::from([
            "activity_history".to_owned(),
            "change_risk".to_owned(),
            "code_complexity".to_owned(),
        ]);
        assert!(resolve(&all, &enabled, &[], "change_risk_score", true).is_ok());
        assert!(resolve(&all, &enabled, &[], "cyclomatic_complexity", true).is_ok());
        assert!(resolve(&all, &enabled, &[], "complexity_metrics", true).is_err());
        assert!(resolve(&all, &enabled, &[], "reclaimable_bytes", false).is_err());
        assert!(resolve(
            &all,
            &enabled,
            &[],
            "activity_history.activity_last_commit",
            true
        )
        .is_ok());
        let mut collision = all.clone();
        collision
            .get_mut("activity_history")
            .unwrap()
            .fields
            .push(all["change_risk"].fields[0].clone());
        assert!(resolve(&collision, &enabled, &[], "change_risk_level", true).is_err());
        assert!(resolve(
            &collision,
            &enabled,
            &[],
            "change_risk.change_risk_level",
            true
        )
        .is_ok());
    }

    #[test]
    fn missing_always_last_and_ties_alphabetical() {
        let mut entries =
            [("z", None), ("b", Some(7)), ("a", Some(7)), ("c", Some(10))].map(|(p, n)| {
                let mut e = DecoratedEntry {
                    path: p.into(),
                    ..Default::default()
                };
                e.typed_fields.insert(
                    "score".into(),
                    proto::TypedValue {
                        value: n.map(Value::IntegerValue),
                    },
                );
                e
            });
        order(&mut entries, "score", true, false);
        assert_eq!(
            entries.each_ref().map(|e| e.path.as_str()),
            ["c", "a", "b", "z"]
        );
        order(&mut entries, "score", false, false);
        assert_eq!(
            entries.each_ref().map(|e| e.path.as_str()),
            ["a", "b", "c", "z"]
        );
    }
}
