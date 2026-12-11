//! What a job may do on a node, decided from numbers the runner measures.
mod disk_peak;
mod job_peak;
mod peak_rule;

pub use disk_peak::DiskPeak;
pub use job_peak::{JobPeak, PEAK_KIND, node_actor};
pub use peak_rule::{PEAKS_COUNT_FOR_MS, PeakRefusal, PeakRule, PeakRuleError};
