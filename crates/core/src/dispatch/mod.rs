//! Dispatch: a seat idle with nothing in work is offered its next ready ticket, so nobody has to hand work out.
mod dispatch_rule;
mod offer;
mod offer_reason;
mod seat;
mod ticket;

pub use dispatch_rule::DispatchRule;
pub use offer::Offer;
pub use offer_reason::OfferReason;
pub use seat::Seat;
pub use ticket::Ticket;

#[cfg(test)]
mod dispatch_rule_tests;
