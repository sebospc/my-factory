/// A ready ticket the board says can be worked now; the caller has already left out parked, epic and owner-held ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub id: String,
    /// Only the assigned seat is ever offered it: an unassigned ticket is the owner's "file it only" kind.
    pub assignee: String,
    /// 0 is the most urgent.
    pub priority: u8,
}
