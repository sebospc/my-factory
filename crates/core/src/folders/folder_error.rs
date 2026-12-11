use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum FolderError {
    #[error("{0} is not a name: letters, digits, '.', '_', ':' and '-' only")]
    BadHolder(String),
    #[error("a lease runs from 1 hour to {0} hours")]
    BadHours(u32),
    #[error("{path} is held by {holder} until it expires")]
    HeldByOther { path: String, holder: String },
    #[error("{0} has no lease")]
    NotLeased(String),
    #[error("{path} is not a folder the Workspace manager may clean: {why}")]
    OutsideRoots { path: String, why: &'static str },
    #[error("a folder event does not read back: {0}")]
    BadEvent(String),
}
