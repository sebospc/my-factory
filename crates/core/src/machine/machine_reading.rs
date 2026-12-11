use super::DriveReading;

/// Everything a node reports about itself in one probe.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineReading {
    pub drives: Vec<DriveReading>,
    pub memory_available_bytes: u64,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub load_one_minute: f64,
}
