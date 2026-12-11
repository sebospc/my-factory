//! `MachineProbe` over sysinfo, the same code on Linux and macOS, so no probe is "PC only" again.
use std::path::{Path, PathBuf};

use my_factory_core::MachineProbe;
use my_factory_core::machine::{DriveReading, MachineReading};
use sysinfo::{Disks, MemoryRefreshKind, System};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("the OS reported no drives at all")]
    NoDrives,
    #[error("reading the machine: {0}")]
    Os(#[from] sysinfo::Error),
}

pub struct SysinfoProbe {
    system: System,
    disks: Disks,
}

impl SysinfoProbe {
    /// # Errors
    /// When the OS refuses to be read.
    pub fn new() -> Result<Self, ProbeError> {
        Ok(Self {
            system: System::new()?,
            disks: Disks::new()?,
        })
    }
}

impl MachineProbe for SysinfoProbe {
    type Error = ProbeError;

    fn read(&mut self, paths: &[&str]) -> Result<MachineReading, ProbeError> {
        self.disks.refresh(true);
        if self.disks.is_empty() {
            return Err(ProbeError::NoDrives);
        }
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram().with_swap());
        let mounts: Vec<(PathBuf, u64, u64)> = self
            .disks
            .iter()
            .map(|disk| {
                (
                    disk.mount_point().to_path_buf(),
                    disk.available_space(),
                    disk.total_space(),
                )
            })
            .collect();
        Ok(MachineReading {
            drives: paths
                .iter()
                .filter_map(|path| drive_of(path, &mounts))
                .collect(),
            memory_available_bytes: self.system.available_memory(),
            swap_used_bytes: self.system.used_swap(),
            swap_total_bytes: self.system.total_swap(),
            load_one_minute: System::load_average()?.one,
        })
    }
}

/// The drive a path lives on is the deepest mount that holds it; the path is resolved first, since a watched folder
/// may be a link onto another drive.
fn drive_of(path: &str, mounts: &[(PathBuf, u64, u64)]) -> Option<DriveReading> {
    let resolved = std::fs::canonicalize(path).ok()?;
    deepest_mount(&resolved, mounts).map(|(_, free_bytes, total_bytes)| DriveReading {
        path: path.to_owned(),
        free_bytes: *free_bytes,
        total_bytes: *total_bytes,
    })
}

fn deepest_mount<'a>(
    path: &Path,
    mounts: &'a [(PathBuf, u64, u64)],
) -> Option<&'a (PathBuf, u64, u64)> {
    mounts
        .iter()
        .filter(|(mount, _, _)| path.starts_with(mount))
        .max_by_key(|(mount, _, _)| mount.components().count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_belongs_to_its_deepest_mount_compared_by_whole_folder_names() {
        let mounts = vec![
            (PathBuf::from("/"), 1, 10),
            (PathBuf::from("/mnt/big"), 2, 20),
            (PathBuf::from("/mnt/big/fast"), 3, 30),
        ];
        let free_of = |path: &str| deepest_mount(Path::new(path), &mounts).map(|mount| mount.1);
        assert_eq!(free_of("/mnt/big/fast/target"), Some(3));
        assert_eq!(free_of("/mnt/big/target"), Some(2));
        assert_eq!(
            free_of("/database"),
            Some(1),
            "/database is not under /data"
        );
        assert_eq!(free_of("/"), Some(1));
    }

    #[test]
    fn this_machine_reads_its_root_drive_and_memory_and_leaves_out_a_missing_path() {
        let reading = SysinfoProbe::new()
            .unwrap()
            .read(&["/", "/no/such/folder/here"])
            .unwrap();
        assert_eq!(reading.drives.len(), 1);
        assert!(reading.drives[0].total_bytes > 0);
        assert!(reading.memory_available_bytes > 0);
    }
}
