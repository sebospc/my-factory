/// One drive as the node read it, named by the path the floor watches, not by its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveReading {
    pub path: String,
    pub free_bytes: u64,
    pub total_bytes: u64,
}
