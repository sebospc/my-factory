//! my-factory: one binary for running a team of coding agents, one composition root per command.

mod calls_command;
mod doctor_command;
mod factory_command;
mod folder_command;
mod folder_options;
mod job_command;
mod job_options;
mod memory_cap;
mod node_command;
mod node_options;
mod node_watch;
mod research_args;
mod research_command;
mod shell_hook;
mod slot_command;

use std::process::ExitCode;

const RESEARCH_USAGE: &str = "  my-factory research --out FILE [--template research|fact-check|docs|image|none] \
[--thinking off|minimal|low|medium|high|xhigh|max] [--timeout-secs N] QUESTION...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((command, rest)) if command == "research" => return research_command::run(rest),
        Some((command, rest)) if command == "node" => return node_command::run(rest),
        Some((command, rest)) if command == "job" => return job_command::run(rest),
        Some((command, rest)) if command == "folder" => return folder_command::run(rest),
        Some((command, rest)) if command == "calls" => return calls_command::run(rest),
        Some((command, rest)) if command == "doctor" => return doctor_command::run(rest),
        _ => {}
    }
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match factory_command::run(&words) {
        Ok(said) => {
            print!("{said}");
            ExitCode::SUCCESS
        }
        Err(error) if error.to_string().starts_with("usage:") => {
            eprintln!(
                "{error}\n{}\n{}\n{}\n{}\n{}\n{RESEARCH_USAGE}",
                node_command::USAGE,
                job_command::USAGE,
                folder_command::USAGE,
                calls_command::USAGE,
                doctor_command::USAGE
            );
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("my-factory: {error:#}");
            ExitCode::FAILURE
        }
    }
}
