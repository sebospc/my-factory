//! Domain types and decisions. No input or output: every boundary is a port in `ports`.
pub mod calls;
pub mod dispatch;
pub mod doctor;
pub mod event;
pub mod folders;
pub mod job;
pub mod machine;
pub mod ports;
pub mod rulebook;
pub mod slots;

pub use event::{Event, EventError};
pub use ports::{EventLog, FolderDisk, MachineProbe, PreToolHook, ServiceManager};
pub use rulebook::{Check, CheckKind, Inventory, Rule, RulebookError};
