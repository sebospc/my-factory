use thiserror::Error;

/// One change in the Ledger. Nothing changes without one, and each says who did it and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub at_unix_ms: i64,
    pub actor: String,
    pub kind: String,
    pub subject: String,
    pub reason: String,
    /// What a machine reads back, as `key=value` words; empty for most events.
    pub data: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum EventError {
    #[error("an event needs a {0}")]
    Missing(&'static str),
}

impl Event {
    /// # Errors
    /// When the actor, kind or reason is blank: an event nobody can explain later is worth nothing.
    pub fn new(
        at_unix_ms: i64,
        actor: &str,
        kind: &str,
        subject: &str,
        reason: &str,
    ) -> Result<Self, EventError> {
        for (field, value) in [("actor", actor), ("kind", kind), ("reason", reason)] {
            if value.trim().is_empty() {
                return Err(EventError::Missing(field));
            }
        }
        Ok(Self {
            at_unix_ms,
            actor: actor.trim().to_owned(),
            kind: kind.trim().to_owned(),
            subject: subject.trim().to_owned(),
            reason: reason.trim().to_owned(),
            data: String::new(),
        })
    }

    #[must_use]
    pub fn with_data(mut self, data: String) -> Self {
        self.data = data;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_keeps_its_fields_trimmed() {
        let event = Event::new(
            5,
            " foreman ",
            "slot.granted",
            " heavy ",
            " queue was empty ",
        )
        .unwrap();
        assert_eq!(
            event,
            Event {
                at_unix_ms: 5,
                actor: "foreman".into(),
                kind: "slot.granted".into(),
                subject: "heavy".into(),
                reason: "queue was empty".into(),
                data: String::new(),
            }
        );
    }

    #[test]
    fn an_event_without_actor_kind_or_reason_is_refused() {
        assert_eq!(
            Event::new(1, " ", "k", "s", "r"),
            Err(EventError::Missing("actor"))
        );
        assert_eq!(
            Event::new(1, "a", "", "s", "r"),
            Err(EventError::Missing("kind"))
        );
        assert_eq!(
            Event::new(1, "a", "k", "s", "\t"),
            Err(EventError::Missing("reason"))
        );
        assert!(
            Event::new(1, "a", "k", "", "r").is_ok(),
            "a subject may be empty"
        );
    }
}
