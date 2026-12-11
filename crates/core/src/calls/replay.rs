use crate::calls::{Decision, HookAnswer, Recorded, RecordedCall, ReplayReport};
use crate::ports::PreToolHook;

const INPUT_HEAD_CHARS: usize = 120;

/// One recorded call next to what the new hook says about it now.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub call: RecordedCall,
    pub answer: HookAnswer,
}

impl Comparison {
    /// An "ask" counts as stopped, so it matches a stopped call; a call that ran after an "ask" is kept apart,
    /// since a person may have said yes to it.
    fn same(&self) -> Option<bool> {
        match (self.call.recorded, self.answer.decision) {
            (Recorded::Unknown, _) | (Recorded::Ran, Decision::Ask) => None,
            (Recorded::Ran, decision) => Some(decision == Decision::Allow),
            (Recorded::Stopped, decision) => Some(decision != Decision::Allow),
        }
    }

    pub(crate) fn line(&self) -> String {
        let recorded = match self.call.recorded {
            Recorded::Ran => "ran",
            Recorded::Stopped => "stopped",
            Recorded::Unknown => "unknown",
        };
        let now = match self.answer.decision {
            Decision::Allow => "allow",
            Decision::Deny => "deny",
            Decision::Ask => "ask",
        };
        let input = self
            .call
            .hook
            .get("tool_input")
            .map_or_else(String::new, ToString::to_string);
        let head: String = input.chars().take(INPUT_HEAD_CHARS).collect();
        format!(
            "{}\t{}\t{}\trecorded {recorded}\tnow {now}\t{}\t{}",
            self.call.at_unix_ms,
            self.call.tool_name(),
            self.call.tool_use_id(),
            self.answer.rule(),
            head.replace(['\t', '\n'], " ")
        )
    }
}

/// Asks the hook about every recorded call at the call's own time and sorts the answers.
///
/// # Errors
/// When the hook can not be run at all: a replay with holes would read as agreement.
pub fn replay<H: PreToolHook>(
    calls: Vec<RecordedCall>,
    hook: &mut H,
) -> Result<ReplayReport, H::Error> {
    let mut report = ReplayReport::default();
    for call in calls {
        let answer = hook.ask(&call.hook.to_string(), call.at_unix_ms)?;
        let comparison = Comparison { call, answer };
        let pile = match comparison.same() {
            Some(true) => {
                report.same += 1;
                continue;
            }
            Some(false) => &mut report.different,
            None if comparison.call.recorded == Recorded::Unknown => &mut report.unknown,
            None => &mut report.asked_and_ran,
        };
        pile.push(comparison);
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use serde_json::json;

    use super::*;

    /// Denies any rm, asks about any deploy, allows the rest.
    struct TinyGatekeeper;

    impl PreToolHook for TinyGatekeeper {
        type Error = Infallible;

        fn ask(&mut self, hook_json: &str, _now_unix_ms: i64) -> Result<HookAnswer, Infallible> {
            Ok(if hook_json.contains("rm ") {
                HookAnswer::read(Some(2), "", "[rm.home] not a delete root")
            } else if hook_json.contains("deploy") {
                HookAnswer::read(
                    Some(0),
                    r#"{"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"[publish] x"}}"#,
                    "",
                )
            } else {
                HookAnswer::read(Some(0), "", "")
            })
        }
    }

    fn call(id: &str, command: &str, recorded: Recorded) -> RecordedCall {
        RecordedCall {
            at_unix_ms: 1,
            hook: json!({"tool_name": "Bash", "tool_use_id": id, "tool_input": {"command": command}}),
            recorded,
        }
    }

    #[test]
    fn each_call_lands_in_the_right_pile() {
        let calls = vec![
            call("same-allow", "ls", Recorded::Ran),
            call("same-deny", "rm x", Recorded::Stopped),
            call("now-denied", "rm y", Recorded::Ran),
            call("now-allowed", "cat z", Recorded::Stopped),
            call("ask-ran", "deploy", Recorded::Ran),
            call("ask-stopped", "deploy", Recorded::Stopped),
            call("gone", "ls", Recorded::Unknown),
        ];
        let report = replay(calls, &mut TinyGatekeeper).unwrap();
        let ids = |pile: &[Comparison]| -> Vec<String> {
            pile.iter()
                .map(|c| c.call.tool_use_id().to_owned())
                .collect()
        };
        assert_eq!(3, report.same);
        assert_eq!(vec!["now-denied", "now-allowed"], ids(&report.different));
        assert_eq!(vec!["ask-ran"], ids(&report.asked_and_ran));
        assert_eq!(vec!["gone"], ids(&report.unknown));
        let rendered = report.render();
        assert!(
            rendered.contains("\tnow-denied\trecorded ran\tnow deny\trm.home\t"),
            "{rendered}"
        );
        assert!(
            rendered.contains("rule -: 1 different\nrule rm.home: 1 different\n"),
            "{rendered}"
        );
        assert!(
            rendered.ends_with("replay: 3 same, 2 different, 1 asked and ran, 1 unknown\n"),
            "{rendered}"
        );
    }
}
