use thiserror::Error;

use super::{BYTES_PER_GB, DriveFloor, MachineReading, Room, Verdict};

/// A node's floors: one pair per watched drive and one for free memory.
#[derive(Debug, Clone, PartialEq)]
pub struct Floors {
    pub drives: Vec<DriveFloor>,
    pub memory_floor_gb: f64,
}

#[derive(Debug, Error, PartialEq)]
pub enum FloorsError {
    #[error(
        "{path}: the stop floor {stop} GB must be under the start floor {start} GB, and neither negative"
    )]
    Order { path: String, start: f64, stop: f64 },
    #[error("{0} has two floors")]
    Duplicate(String),
    #[error("the memory floor {0} GB must be a number of GB, zero or more")]
    Memory(f64),
}

impl Floors {
    /// # Errors
    /// When a stop floor is not under its start floor, one path has two floors, or the memory floor is negative or not
    /// a number: each would let heavy work start on a machine that has no room for it.
    pub fn new(mut drives: Vec<DriveFloor>, memory_floor_gb: f64) -> Result<Self, FloorsError> {
        // NaN compares false with everything, so a NaN floor would never block.
        if !(memory_floor_gb.is_finite() && memory_floor_gb >= 0.0) {
            return Err(FloorsError::Memory(memory_floor_gb));
        }
        for floor in &mut drives {
            floor.path = without_trailing_slash(&floor.path);
        }
        for (index, floor) in drives.iter().enumerate() {
            if !(0.0 <= floor.stop_free_gb && floor.stop_free_gb < floor.start_free_gb) {
                return Err(FloorsError::Order {
                    path: floor.path.clone(),
                    start: floor.start_free_gb,
                    stop: floor.stop_free_gb,
                });
            }
            if drives[..index]
                .iter()
                .any(|earlier| earlier.path == floor.path)
            {
                return Err(FloorsError::Duplicate(floor.path.clone()));
            }
        }
        Ok(Self {
            drives,
            memory_floor_gb,
        })
    }

    #[must_use]
    pub fn assess(&self, reading: &MachineReading) -> Room {
        let mut room = Room {
            verdict: Verdict::Room,
            clean_now: Vec::new(),
            reasons: Vec::new(),
        };
        for floor in &self.drives {
            let Some(drive) = reading.drives.iter().find(|drive| drive.path == floor.path) else {
                // A drive the probe could not read may be full; heavy work waits until it reads again.
                room.find(
                    Verdict::NoHeavyStart,
                    format!("{} was not read", floor.path),
                );
                continue;
            };
            let free_gb = gb(drive.free_bytes);
            if free_gb < floor.stop_free_gb {
                room.clean_now.push(floor.path.clone());
                room.find(
                    Verdict::CleanAndDrain,
                    format!(
                        "{} {free_gb:.0} GB free, under its stop floor {} GB",
                        floor.path, floor.stop_free_gb
                    ),
                );
            } else if free_gb < floor.start_free_gb {
                room.find(
                    Verdict::NoHeavyStart,
                    format!(
                        "{} {free_gb:.0} GB free, under its start floor {} GB",
                        floor.path, floor.start_free_gb
                    ),
                );
            }
        }
        let memory_gb = gb(reading.memory_available_bytes);
        if memory_gb < self.memory_floor_gb {
            room.find(
                Verdict::NoHeavyStart,
                format!(
                    "memory {memory_gb:.1} GB free, under its floor {} GB",
                    self.memory_floor_gb
                ),
            );
        }
        room
    }
}

fn without_trailing_slash(path: &str) -> String {
    match path.trim_end_matches('/') {
        "" if path.starts_with('/') => "/".to_owned(),
        trimmed => trimmed.to_owned(),
    }
}

impl Room {
    fn find(&mut self, verdict: Verdict, reason: String) {
        self.verdict = self.verdict.max(verdict);
        self.reasons.push(reason);
    }
}

#[allow(clippy::cast_precision_loss)] // a byte count past 2^53 is 8 PB; the floors are whole GB
fn gb(bytes: u64) -> f64 {
    bytes as f64 / BYTES_PER_GB
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::DriveReading;

    const ONE_GB: u64 = 1 << 30;

    fn floor(path: &str, start: f64, stop: f64) -> DriveFloor {
        DriveFloor {
            path: path.into(),
            start_free_gb: start,
            stop_free_gb: stop,
        }
    }

    fn reading(drives: &[(&str, u64)], memory_gb: u64) -> MachineReading {
        MachineReading {
            drives: drives
                .iter()
                .map(|(path, free_gb)| DriveReading {
                    path: (*path).into(),
                    free_bytes: free_gb * ONE_GB,
                    total_bytes: 1000 * ONE_GB,
                })
                .collect(),
            memory_available_bytes: memory_gb * ONE_GB,
            swap_used_bytes: 0,
            swap_total_bytes: 0,
            load_one_minute: 0.0,
        }
    }

    fn pc_floors() -> Floors {
        Floors::new(
            vec![floor("/", 30.0, 15.0), floor("/data", 30.0, 15.0)],
            4.0,
        )
        .unwrap()
    }

    #[test]
    fn above_every_floor_there_is_room() {
        let room = pc_floors().assess(&reading(&[("/", 31), ("/data", 200)], 8));
        assert_eq!(room.verdict, Verdict::Room);
        assert_eq!(room.reasons, Vec::<String>::new());
        assert_eq!(room.clean_now, Vec::<String>::new());
    }

    #[test]
    fn under_a_start_floor_no_heavy_job_starts_and_nothing_is_cleaned() {
        let room = pc_floors().assess(&reading(&[("/", 200), ("/data", 29)], 8));
        assert_eq!(room.verdict, Verdict::NoHeavyStart);
        assert_eq!(room.clean_now, Vec::<String>::new());
        assert_eq!(
            room.reasons,
            ["/data 29 GB free, under its start floor 30 GB"]
        );
    }

    #[test]
    fn under_a_stop_floor_that_drive_is_cleaned_now_and_the_worst_verdict_wins() {
        let room = pc_floors().assess(&reading(&[("/", 14), ("/data", 29)], 2));
        assert_eq!(room.verdict, Verdict::CleanAndDrain);
        assert_eq!(room.clean_now, ["/"]);
        assert_eq!(room.reasons.len(), 3, "{:?}", room.reasons);
    }

    #[test]
    fn a_drive_that_was_not_read_stops_heavy_starts() {
        let room = pc_floors().assess(&reading(&[("/", 200)], 8));
        assert_eq!(room.verdict, Verdict::NoHeavyStart);
        assert_eq!(room.reasons, ["/data was not read"]);
    }

    #[test]
    fn low_memory_alone_stops_heavy_starts() {
        assert_eq!(
            pc_floors()
                .assess(&reading(&[("/", 200), ("/data", 200)], 3))
                .verdict,
            Verdict::NoHeavyStart
        );
    }

    #[test]
    fn floors_out_of_order_or_twice_on_one_path_are_refused() {
        assert!(matches!(
            Floors::new(vec![floor("/", 15.0, 30.0)], 4.0),
            Err(FloorsError::Order { .. })
        ));
        assert!(matches!(
            Floors::new(vec![floor("/", 30.0, -1.0)], 4.0),
            Err(FloorsError::Order { .. })
        ));
        assert_eq!(
            Floors::new(vec![floor("/", 30.0, 15.0), floor("//", 40.0, 20.0)], 4.0),
            Err(FloorsError::Duplicate("/".into()))
        );
        assert_eq!(
            Floors::new(
                vec![
                    floor("/mnt/big", 30.0, 15.0),
                    floor("/mnt/big/", 40.0, 20.0)
                ],
                4.0
            ),
            Err(FloorsError::Duplicate("/mnt/big".into()))
        );
        for memory_floor in [f64::NAN, f64::INFINITY, -1.0] {
            assert!(
                matches!(
                    Floors::new(vec![floor("/", 30.0, 15.0)], memory_floor),
                    Err(FloorsError::Memory(_))
                ),
                "{memory_floor}"
            );
        }
    }
}
