//! The Doctor: restarts a component whose heartbeat went quiet. It is not the Foreman, so it keeps working when
//! the Foreman is the one stuck.
mod patrol;

pub use patrol::{Patrol, RESTART_FAILED_KIND, RESTARTED_KIND};
