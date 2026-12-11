/// What a seat asks of the Slot keeper. Every command also settles: expired leases end and waiters are granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotCommand {
    Request {
        holder: String,
        wants: Vec<String>,
        priority: i32,
        minutes: u32,
        why: String,
    },
    Renew {
        holder: String,
        minutes: u32,
    },
    /// Ends a lease, or a wait for one.
    Free {
        holder: String,
    },
    Settle,
}
