use crate::Event;
use crate::calls::HookAnswer;

/// A `PreToolUse` hook run on one recorded call, as the Gatekeeper would be: told it is a replay and given the
/// call's own time, so it writes no state and judges time rules as they were.
pub trait PreToolHook {
    type Error: std::error::Error;

    /// # Errors
    /// When the hook can not be started or its answer can not be read.
    fn ask(&mut self, hook_json: &str, now_unix_ms: i64) -> Result<HookAnswer, Self::Error>;
}

/// The Ledger's append-only event log. Only the Foreman writes it.
pub trait EventLog {
    type Error: std::error::Error;

    /// Stores the event and gives its sequence number, which only ever grows.
    ///
    /// # Errors
    /// When the store refuses the write.
    fn append(&mut self, event: &Event) -> Result<i64, Self::Error>;

    /// Runs `work` as one unit: nobody else writes meanwhile, and its events stay only if it succeeds.
    ///
    /// # Errors
    /// The work's own error, or the store's when it can not begin or commit.
    fn atomically<T, E: From<Self::Error>>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E>
    where
        Self: Sized;

    /// The events after `after_seq`, oldest first, at most `limit`.
    ///
    /// # Errors
    /// When the store can not be read.
    fn since(&self, after_seq: i64, limit: usize) -> Result<Vec<(i64, Event)>, Self::Error>;
}

/// The node's own machine: disks, memory, swap and load, read the way its OS reports them.
pub trait MachineProbe {
    type Error: std::error::Error;

    /// One reading, with a drive entry for each of `paths` that could be read; a path that could not is left out.
    ///
    /// # Errors
    /// When the machine itself can not be read.
    fn read(&mut self, paths: &[&str]) -> Result<crate::machine::MachineReading, Self::Error>;
}

/// The folders the Workspace manager leases and deletes, as the OS has them.
pub trait FolderDisk {
    type Error: std::error::Error;

    /// The path with every link in it resolved; None when nothing is there.
    ///
    /// # Errors
    /// When the path is there but can not be read.
    fn resolve(&self, path: &std::path::Path) -> Result<Option<std::path::PathBuf>, Self::Error>;

    /// Bytes of the files under `path`, not following links.
    ///
    /// # Errors
    /// When a folder under it can not be read.
    fn size_bytes(&self, path: &std::path::Path) -> Result<u64, Self::Error>;

    /// Deletes `path` and everything under it; a link is deleted, never what it points to.
    ///
    /// # Errors
    /// When something under it can not be deleted.
    fn remove(&mut self, path: &std::path::Path) -> Result<(), Self::Error>;
}

/// The OS service manager (systemd, launchd) that runs each component and restarts it when it exits.
pub trait ServiceManager {
    type Error: std::error::Error;

    /// Stops `unit` if it still runs, then starts it again.
    ///
    /// # Errors
    /// When the service manager refuses or the unit is not known.
    fn restart(&mut self, unit: &str) -> Result<(), Self::Error>;
}
