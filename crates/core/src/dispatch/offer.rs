use crate::dispatch::OfferReason;
use crate::{Event, EventError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub seat: String,
    pub ticket: String,
    pub reason: OfferReason,
    pub idle_ms: i64,
}

impl Offer {
    /// # Errors
    /// When `actor` is blank.
    pub fn event(&self, at_unix_ms: i64, actor: &str) -> Result<Event, EventError> {
        let why = match self.reason {
            OfferReason::Queued => "first queued for it",
            OfferReason::TopReady => "its top ready ticket",
        };
        let idle_minutes = self.idle_ms / 60_000;
        Ok(Event::new(
            at_unix_ms,
            actor,
            "dispatch.offered",
            &self.seat,
            &format!("idle {idle_minutes} min with nothing in work; {why}"),
        )?
        .with_data(format!("ticket={}", self.ticket)))
    }
}
