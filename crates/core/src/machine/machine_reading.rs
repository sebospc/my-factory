use super::{BYTES_PER_GB, DriveReading};

/// Everything a node reports about itself in one probe.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineReading {
    pub drives: Vec<DriveReading>,
    pub memory_available_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub load_one_minute: f64,
}

impl MachineReading {
    /// One line a person reads and a later report parses: free and total GB, one decimal.
    #[must_use]
    pub fn summary(&self) -> String {
        let drives: Vec<String> = self
            .drives
            .iter()
            .map(|drive| {
                format!(
                    "{} {:.1}/{:.1} GB free",
                    drive.path,
                    gb(drive.free_bytes),
                    gb(drive.total_bytes)
                )
            })
            .collect();
        format!(
            "memory {:.1} GB free; swap {:.1}/{:.1} GB used; load {:.2}; {}",
            gb(self.memory_available_bytes),
            gb(self.swap_used_bytes),
            gb(self.swap_total_bytes),
            self.load_one_minute,
            drives.join("; ")
        )
    }
}

#[allow(clippy::cast_precision_loss)] // shown with one decimal
fn gb(bytes: u64) -> f64 {
    bytes as f64 / BYTES_PER_GB
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_lists_every_drive_in_order_split_by_semicolons() {
        let drive = |path: &str, free_gb: u64| DriveReading {
            path: path.into(),
            free_bytes: free_gb << 30,
            total_bytes: 100 << 30,
        };
        let reading = MachineReading {
            drives: vec![drive("/", 30), drive("/mnt/big", 50)],
            memory_available_bytes: 2 << 30,
            swap_used_bytes: 0,
            swap_total_bytes: 1 << 30,
            load_one_minute: 0.25,
        };
        assert_eq!(
            reading.summary(),
            "memory 2.0 GB free; swap 0.0/1.0 GB used; load 0.25; / 30.0/100.0 GB free; /mnt/big 50.0/100.0 GB free"
        );
    }
}
