//! Runs one job as its own process group, so a stop, a stall or the job's end takes every process it started with it.
mod job_end;
mod job_spec;
mod output;
mod run;
#[cfg(test)]
mod run_tests;

pub use job_end::JobEnd;
pub use job_spec::JobSpec;
pub use output::Output;
pub use run::{RunError, run};
