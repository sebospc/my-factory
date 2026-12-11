use crate::Event;

/// The Ledger's append-only event log. Only the Foreman writes it.
pub trait EventLog {
    type Error: std::error::Error;

    /// Stores the event and gives its sequence number, which only ever grows.
    ///
    /// # Errors
    /// When the store refuses the write.
    fn append(&mut self, event: &Event) -> Result<i64, Self::Error>;

    /// The events after `after_seq`, oldest first, at most `limit`.
    ///
    /// # Errors
    /// When the store can not be read.
    fn since(&self, after_seq: i64, limit: usize) -> Result<Vec<(i64, Event)>, Self::Error>;
}
