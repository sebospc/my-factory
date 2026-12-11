use serde_json::Value;

use crate::calls::Decision;

/// What a `PreToolUse` hook said, read with the agent CLI's own hook contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookAnswer {
    pub decision: Decision,
    pub reason: String,
}

impl HookAnswer {
    /// Exit 2 denies with stderr as the reason; exit 0 may carry a JSON decision; any other exit is a hook error,
    /// which the agent CLI reports and then lets the call run.
    #[must_use]
    pub fn read(exit_code: Option<i32>, stdout: &str, stderr: &str) -> Self {
        match exit_code {
            Some(2) => Self {
                decision: Decision::Deny,
                reason: stderr.trim().to_owned(),
            },
            Some(0) => Self::from_json(stdout).unwrap_or(Self {
                decision: Decision::Allow,
                reason: String::new(),
            }),
            _ => Self {
                decision: Decision::Allow,
                reason: format!("hook error: {}", stderr.trim()),
            },
        }
    }

    fn from_json(stdout: &str) -> Option<Self> {
        let answer: Value = serde_json::from_str(stdout.trim()).ok()?;
        let specific = answer.get("hookSpecificOutput");
        let said = |key: &str| {
            specific
                .and_then(|output| output.get(key))
                .and_then(Value::as_str)
        };
        let decision = match said("permissionDecision") {
            Some("deny") => Decision::Deny,
            Some("ask") => Decision::Ask,
            Some("allow") => Decision::Allow,
            _ if answer.get("decision").and_then(Value::as_str) == Some("block") => Decision::Deny,
            _ => return None,
        };
        let reason = said("permissionDecisionReason")
            .or_else(|| answer.get("reason").and_then(Value::as_str))
            .unwrap_or_default();
        Some(Self {
            decision,
            reason: reason.trim().to_owned(),
        })
    }

    /// The deciding rule id the Gatekeeper puts first in its reason, as in "[rm.temp] ...".
    #[must_use]
    pub fn rule(&self) -> &str {
        self.reason
            .strip_prefix('[')
            .and_then(|rest| rest.split_once(']'))
            .map_or("-", |(rule, _)| rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_codes_and_json_read_as_the_agent_cli_reads_them() {
        let deny = HookAnswer::read(Some(2), "", "[rm.home] not under a delete root\n");
        assert_eq!(Decision::Deny, deny.decision);
        assert_eq!("rm.home", deny.rule());
        let ask = HookAnswer::read(
            Some(0),
            r#"{"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"[publish.push] new remote"}}"#,
            "",
        );
        assert_eq!((Decision::Ask, "publish.push"), (ask.decision, ask.rule()));
        assert_eq!(Decision::Allow, HookAnswer::read(Some(0), "", "").decision);
        assert_eq!(
            Decision::Allow,
            HookAnswer::read(Some(1), "", "crash").decision
        );
        assert_eq!(
            Decision::Deny,
            HookAnswer::read(Some(0), r#"{"decision":"block","reason":"no"}"#, "").decision
        );
        assert_eq!("-", HookAnswer::read(Some(2), "", "no bracket").rule());
    }
}
