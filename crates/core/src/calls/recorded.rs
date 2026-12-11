/// What agent-suite did with a call, read from whether the call ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Ran,
    Stopped,
    /// No later call from its session and no run row: the session may have died mid-call.
    Unknown,
}
