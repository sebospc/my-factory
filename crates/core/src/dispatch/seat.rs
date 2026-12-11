/// One seat as Dispatch sees it at a tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub name: String,
    /// When its last turn ended; `None` while it works or waits on the owner, so it is never offered anything.
    pub idle_since_ms: Option<i64>,
    /// It has a ticket in progress or one in flight (at review or landing): one ticket at a time.
    pub has_work: bool,
    /// Tickets the Lead put first for it, in order. Only the head counts: when it is ready it wins over priority.
    pub queued: Vec<String>,
}
