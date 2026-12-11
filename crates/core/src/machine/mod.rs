//! A node's own room: what it reads about itself and the floors that decide whether heavy work may start.
mod drive_floor;
mod drive_reading;
mod floors;
mod machine_reading;
mod room;

pub use drive_floor::DriveFloor;
pub use drive_reading::DriveReading;
pub use floors::{Floors, FloorsError};
pub use machine_reading::MachineReading;
pub use room::{Room, Verdict};

pub const BYTES_PER_GB: f64 = 1_073_741_824.0;
