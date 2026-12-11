/// Two floors per drive: under `start_free_gb` no heavy job starts, under `stop_free_gb` expired leases are cleaned
/// at once and heavy work drains.
#[derive(Debug, Clone, PartialEq)]
pub struct DriveFloor {
    pub path: String,
    pub start_free_gb: f64,
    pub stop_free_gb: f64,
}
