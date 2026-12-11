use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SlotError {
    #[error("no slot has the label {0}")]
    UnknownLabel(String),
    #[error("{0} is not a name: letters, digits, '.', '_' and '-' only")]
    BadName(String),
    #[error("{0} already holds or waits for slots; free them first")]
    AlreadyIn(String),
    #[error("{0} holds no slot")]
    NotHolding(String),
    #[error("{0} neither holds nor waits for a slot")]
    NotKnown(String),
    #[error("a lease needs at least one minute")]
    NoMinutes,
    #[error("asked for {asked} slots, but only {units} exist")]
    TooMany { asked: usize, units: usize },
    #[error("a slot event does not read back: {0}")]
    BadEvent(String),
}
