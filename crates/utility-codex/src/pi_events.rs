use serde_json::Value;

/// The answer is the last assistant message's text. pi's text mode prints nothing when a late custom message (the
/// web search extension's "content ready") comes after it, so the adapter reads the JSON event stream instead.
#[must_use]
pub fn final_answer(events: &str) -> String {
    events
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["type"] == "message_end" && event["message"]["role"] == "assistant")
        .filter_map(|event| text_of(&event["message"]["content"]))
        .next_back()
        .unwrap_or_default()
}

fn text_of(content: &Value) -> Option<String> {
    let text: String = content
        .as_array()?
        .iter()
        .filter(|part| part["type"] == "text")
        .filter_map(|part| part["text"].as_str())
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message_end(role: &str, content: &str) -> String {
        format!(r#"{{"type":"message_end","message":{{"role":"{role}","content":{content}}}}}"#)
    }

    #[test]
    fn the_last_assistant_text_wins_over_tool_calls_and_late_custom_messages() {
        let events = [
            message_end(
                "assistant",
                r#"[{"type":"text","text":"Searching first."}]"#,
            ),
            message_end("assistant", r#"[{"type":"toolCall","name":"web_search"}]"#),
            message_end(
                "assistant",
                r#"[{"type":"thinking","thinking":"x"},{"type":"text","text":"Verdict\nTRUE."}]"#,
            ),
            message_end("custom", r#"[{"type":"text","text":"Content fetched."}]"#),
            "not json".to_owned(),
            r#"{"type":"agent_settled","aborted":false}"#.to_owned(),
        ]
        .join("\n");
        assert_eq!(final_answer(&events), "Verdict\nTRUE.");
    }

    #[test]
    fn no_assistant_text_is_an_empty_answer() {
        assert_eq!(
            final_answer(&message_end("custom", r#"[{"type":"text","text":"x"}]"#)),
            ""
        );
    }
}
