use std::collections::HashMap;

use crate::dispatch::{Offer, OfferReason, Seat, Ticket};

/// Decides with the time given and never reads a clock or the board, so a shadow run and a replay give the same offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DispatchRule {
    pub idle_after_ms: i64,
    /// The same ticket is not offered to the same seat again sooner than this.
    pub reoffer_after_ms: i64,
}

impl DispatchRule {
    /// `last_offered` holds when each (seat, ticket) pair was last offered.
    #[must_use]
    pub fn offers(
        &self,
        seats: &[Seat],
        ready: &[Ticket],
        last_offered: &HashMap<(String, String), i64>,
        now_ms: i64,
    ) -> Vec<Offer> {
        seats
            .iter()
            .filter(|seat| !seat.has_work)
            .filter_map(|seat| {
                let idle_ms = now_ms.saturating_sub(seat.idle_since_ms?);
                if idle_ms < self.idle_after_ms {
                    return None;
                }
                let (ticket, reason) = next_ticket(seat, ready)?;
                let key = (seat.name.clone(), ticket.to_owned());
                let offered_recently = last_offered
                    .get(&key)
                    .is_some_and(|&at_ms| now_ms.saturating_sub(at_ms) < self.reoffer_after_ms);
                (!offered_recently).then(|| Offer {
                    seat: seat.name.clone(),
                    ticket: ticket.to_owned(),
                    reason,
                    idle_ms,
                })
            })
            .collect()
    }
}

fn next_ticket<'a>(seat: &Seat, ready: &'a [Ticket]) -> Option<(&'a str, OfferReason)> {
    let mine: Vec<&Ticket> = ready.iter().filter(|t| t.assignee == seat.name).collect();
    // Only the head of the queue counts: a later queued ticket waits for the Lead to move it up (the old pull rule did the same).
    if let Some(first) = seat.queued.first()
        && let Some(queued) = mine.iter().find(|t| &t.id == first)
    {
        return Some((&queued.id, OfferReason::Queued));
    }
    mine.into_iter()
        .min_by(|a, b| (a.priority, &a.id).cmp(&(b.priority, &b.id)))
        .map(|top| (top.id.as_str(), OfferReason::TopReady))
}
