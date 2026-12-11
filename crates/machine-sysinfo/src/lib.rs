//! `MachineProbe` over sysinfo for memory and load and statvfs for drives, the same code on Linux and macOS, so no
//! probe is "PC only" again.
use my_factory_core::MachineProbe;
use my_factory_core::machine::{DriveReading, MachineReading};
use nix::sys::statvfs::statvfs;
use sysinfo::{MemoryRefreshKind, System};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("reading the machine: {0}")]
    Os(#[from] sysinfo::Error),
}

pub struct SysinfoProbe {
    system: System,
}

impl SysinfoProbe {
    /// # Errors
    /// When the OS refuses to be read.
    pub fn new() -> Result<Self, ProbeError> {
        Ok(Self {
            system: System::new()?,
        })
    }
}

impl MachineProbe for SysinfoProbe {
    type Error = ProbeError;

    fn read(&mut self, paths: &[&str]) -> Result<MachineReading, ProbeError> {
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());
        Ok(MachineReading {
            drives: paths.iter().filter_map(|path| drive_of(path)).collect(),
            memory_available_bytes: self.system.available_memory(),
            swap_used_bytes: self.system.used_swap(),
            swap_total_bytes: self.system.total_swap(),
            load_one_minute: System::load_average()?.one,
        })
    }
}

/// The drive a path lives on, asked of the path itself: matching it against the OS's list of mounts gave /tmp the
/// numbers of / on a machine whose /tmp is a tmpfs, which that list leaves out. statvfs follows links too.
fn drive_of(path: &str) -> Option<DriveReading> {
    let stats = statvfs(path).ok()?;
    Some(drive_from_counts(
        path,
        &BlockCounts {
            available: widened(stats.blocks_available()),
            total: widened(stats.blocks()),
            fragment_bytes: widened(stats.fragment_size()),
        },
    ))
}

/// statvfs counts blocks in fragments (`f_frsize`). `f_bsize` is only the preferred I/O size: 1 MiB on APFS, where
/// counting in it reads every Mac drive about 256 times too big.
struct BlockCounts {
    available: u64,
    total: u64,
    fragment_bytes: u64,
}

fn drive_from_counts(path: &str, counts: &BlockCounts) -> DriveReading {
    DriveReading {
        path: path.to_owned(),
        free_bytes: counts.available.saturating_mul(counts.fragment_bytes),
        total_bytes: counts.total.saturating_mul(counts.fragment_bytes),
    }
}

/// Block counts are u32 on macOS and u64 on Linux.
fn widened(count: impl Into<u64>) -> u64 {
    count.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_reads_its_root_drive_and_memory_and_leaves_out_a_missing_path() {
        let reading = SysinfoProbe::new()
            .unwrap()
            .read(&["/", "/no/such/folder/here"])
            .unwrap();
        assert_eq!(reading.drives.len(), 1);
        assert_eq!(reading.drives[0].path, "/");
        assert!(reading.drives[0].total_bytes > 0);
        assert!(reading.drives[0].free_bytes <= reading.drives[0].total_bytes);
        assert!(reading.memory_available_bytes > 0);
    }

    #[test]
    fn a_drive_is_counted_in_fragments_not_in_the_io_block_size() {
        let drive = drive_from_counts(
            "/mnt/disk",
            &BlockCounts {
                available: 1_000,
                total: 4_000,
                fragment_bytes: 512,
            },
        );
        assert_eq!(drive.path, "/mnt/disk");
        assert_eq!(drive.free_bytes, 512_000);
        assert_eq!(drive.total_bytes, 2_048_000);
    }

    #[test]
    fn a_count_too_big_to_multiply_stays_at_the_largest_number_instead_of_wrapping() {
        let drive = drive_from_counts(
            "/mnt/disk",
            &BlockCounts {
                available: u64::MAX,
                total: u64::MAX,
                fragment_bytes: 4_096,
            },
        );
        assert_eq!(drive.free_bytes, u64::MAX);
        assert_eq!(drive.total_bytes, u64::MAX);
    }
}
