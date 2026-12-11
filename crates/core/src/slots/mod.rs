//! The Slot keeper: named, limited resources granted as leases, all or none per request.
mod lease;
mod slot_change;
mod slot_command;
mod slot_error;
mod slot_keeper;
mod unit;
mod waiter;

pub use lease::Lease;
pub use slot_change::SlotChange;
pub use slot_command::SlotCommand;
pub use slot_error::SlotError;
pub use slot_keeper::SlotKeeper;
pub use unit::Unit;
pub use waiter::Waiter;

const MINUTE_MS: i64 = 60_000;

#[cfg(test)]
mod slot_keeper_tests;
