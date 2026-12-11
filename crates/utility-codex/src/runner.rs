use std::io;
use std::time::Duration;

use crate::RunOutcome;

/// The one boundary: something that answers a prompt from outside this machine's project files.
pub trait Runner {
    /// # Errors
    /// When the process can not start or its folder can not be made.
    fn run(&self, prompt: &str, thinking: &str, timeout: Duration) -> io::Result<RunOutcome>;
}
