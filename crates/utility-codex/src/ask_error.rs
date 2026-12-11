use std::fmt;
use std::io;
use std::time::Duration;

#[derive(Debug)]
pub enum AskError {
    UnknownThinking(String),
    CouldNotStart(io::Error),
    TimedOut { after: Duration, log: String },
    Failed { exit_code: Option<i32>, log: String },
    EmptyAnswer { log: String },
}

impl AskError {
    #[must_use]
    pub fn log(&self) -> &str {
        match self {
            Self::UnknownThinking(_) | Self::CouldNotStart(_) => "",
            Self::TimedOut { log, .. } | Self::Failed { log, .. } | Self::EmptyAnswer { log } => {
                log
            }
        }
    }
}

impl fmt::Display for AskError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownThinking(level) => write!(formatter, "unknown thinking level {level:?}"),
            Self::CouldNotStart(error) => write!(formatter, "could not start the agent: {error}"),
            Self::TimedOut { after, .. } => {
                write!(formatter, "no answer after {} s, stopped", after.as_secs())
            }
            Self::Failed {
                exit_code: Some(code),
                ..
            } => write!(formatter, "the agent exited with {code}"),
            Self::Failed {
                exit_code: None, ..
            } => write!(formatter, "the agent was ended by a signal"),
            Self::EmptyAnswer { .. } => {
                write!(formatter, "the agent exited cleanly with an empty answer")
            }
        }
    }
}

impl std::error::Error for AskError {}
