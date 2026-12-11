#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    pub holder: String,
    pub units: Vec<String>,
    pub until_ms: i64,
}
