use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEnd {
    /// `code` is None when a signal ended the job's first process.
    Exited {
        code: Option<i32>,
    },
    Stalled {
        quiet_for: Duration,
    },
    Stopped,
}
