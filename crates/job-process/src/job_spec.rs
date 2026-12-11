use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSpec {
    pub argv: Vec<String>,
    pub cwd: PathBuf,
    /// The job's whole environment: nothing of the runner's own reaches it, so no secret ends up in a build log.
    pub env: Vec<(String, String)>,
    /// A job that prints nothing for this long is stopped: a hung test clone holds the simulator with no output and
    /// no end.
    pub stall_after: Option<Duration>,
    /// How long a stopped job gets after SIGTERM before SIGKILL.
    pub term_grace: Duration,
}
