/// What one finished job of a kind took from the disk at most, and when it finished.
#[derive(Debug, Clone, PartialEq)]
pub struct JobPeak {
    pub at_unix_ms: i64,
    pub kind: String,
    pub taken_gb: f64,
}
