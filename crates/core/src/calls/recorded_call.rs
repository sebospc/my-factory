use std::collections::HashSet;

use serde_json::{Value, json};

use crate::calls::Recorded;

#[derive(Debug, Clone, PartialEq)]
pub struct RecordedCall {
    pub at_unix_ms: i64,
    /// The `PreToolUse` hook input, already redacted, fed to the new hook as it is.
    pub hook: Value,
    pub recorded: Recorded,
}

impl RecordedCall {
    fn field(&self, name: &str) -> &str {
        self.hook
            .get(name)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    #[must_use]
    pub fn tool_name(&self) -> &str {
        self.field("tool_name")
    }

    #[must_use]
    pub fn tool_use_id(&self) -> &str {
        self.field("tool_use_id")
    }
}

/// The line the recorder writes before a call.
#[must_use]
pub fn pre_row(at_unix_ms: i64, redacted_hook: &Value) -> String {
    json!({"kind": "pre", "at": at_unix_ms, "hook": redacted_hook}).to_string()
}

/// The line the recorder writes after a call ran, failed or not.
#[must_use]
pub fn post_row(at_unix_ms: i64, tool_use_id: &str) -> String {
    json!({"kind": "ran", "at": at_unix_ms, "tool_use_id": tool_use_id}).to_string()
}

/// Joins the recorder's lines, from every day's file, into calls in time order. A line that does not parse is
/// skipped: a hook killed mid-write leaves half a line, and one lost call must not stop a week's replay.
#[must_use]
pub fn join_rows<'a>(lines: impl IntoIterator<Item = &'a str>) -> Vec<RecordedCall> {
    let rows: Vec<Value> = lines
        .into_iter()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    let text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).map(str::to_owned);
    let ran: HashSet<String> = rows
        .iter()
        .filter(|row| text(row, "kind").as_deref() == Some("ran"))
        .filter_map(|row| text(row, "tool_use_id"))
        .collect();
    let mut calls: Vec<RecordedCall> = rows
        .iter()
        .filter(|row| text(row, "kind").as_deref() == Some("pre"))
        .filter_map(|row| {
            Some(RecordedCall {
                at_unix_ms: row.get("at")?.as_i64()?,
                hook: row.get("hook")?.clone(),
                recorded: Recorded::Unknown,
            })
        })
        .collect();
    calls.sort_by_key(|call| call.at_unix_ms);
    let mut sessions_seen_later: HashSet<String> = HashSet::new();
    // Walk newest first: a call is known stopped once its own session made a later call.
    for call in calls.iter_mut().rev() {
        let session = call.field("session_id").to_owned();
        call.recorded = if ran.contains(call.tool_use_id()) {
            Recorded::Ran
        } else if sessions_seen_later.contains(&session) {
            Recorded::Stopped
        } else {
            Recorded::Unknown
        };
        sessions_seen_later.insert(session);
    }
    calls
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(session: &str, id: &str) -> Value {
        json!({"session_id": session, "tool_use_id": id, "tool_name": "Bash", "tool_input": {"command": "ls"}})
    }

    #[test]
    fn a_call_ran_was_stopped_or_is_unknown() {
        let lines = [
            pre_row(30, &hook("s1", "c")),
            pre_row(10, &hook("s1", "a")),
            post_row(11, "a"),
            pre_row(20, &hook("s1", "b")),
            pre_row(25, &hook("s2", "d")),
            "{half a li".to_owned(),
        ];
        let calls = join_rows(lines.iter().map(String::as_str));
        let seen: Vec<(&str, Recorded)> = calls
            .iter()
            .map(|call| (call.tool_use_id(), call.recorded))
            .collect();
        assert_eq!(
            vec![
                ("a", Recorded::Ran),
                ("b", Recorded::Stopped),
                ("d", Recorded::Unknown),
                ("c", Recorded::Unknown),
            ],
            seen
        );
    }
}
