//! Runs one research, fact check, docs lookup or image prompt request through a coding agent CLI in an empty
//! folder and hands back its Markdown answer. A utility only: no repo, no project files, no secrets reach it.

mod answer;
mod ask;
mod ask_error;
mod gentle_shell;
mod pi_events;
mod run_outcome;
mod runner;
mod template;

pub use answer::Answer;
pub use ask::ask;
pub use ask_error::AskError;
pub use gentle_shell::GentleShell;
pub use run_outcome::RunOutcome;
pub use runner::Runner;
pub use template::Template;
