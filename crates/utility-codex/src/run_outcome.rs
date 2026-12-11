#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub stdout: String,
    pub stderr: String,
    /// None when the process was ended by a signal, our timeout included.
    pub exit_code: Option<i32>,
    pub timed_out: bool,
}
