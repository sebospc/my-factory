//! The Workspace manager's folders: each one the team makes is a lease, and only an expired lease inside a cleanup
//! root may ever be deleted.
mod cleanup_roots;
mod folder_book;
mod folder_change;
mod folder_error;
mod folder_lease;

pub use cleanup_roots::CleanupRoots;
pub use folder_book::FolderBook;
pub use folder_change::FolderChange;
pub use folder_error::FolderError;
pub use folder_lease::FolderLease;

const HOUR_MS: i64 = 3_600_000;
/// A month: a worktree is held until its ticket lands plus 2 days, renewed while the ticket runs.
const LONGEST_LEASE_HOURS: u32 = 24 * 30;
