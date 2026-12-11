#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderLease {
    pub path: String,
    pub holder: String,
    pub until_ms: i64,
}
