//! my-factory: one binary for running a team of coding agents, one composition root per command.

mod factory_command;
mod research_args;
mod research_command;

use std::process::ExitCode;

const RESEARCH_USAGE: &str = "  my-factory research --out FILE [--template research|fact-check|docs|image|none] \
[--thinking off|minimal|low|medium|high|xhigh|max] [--timeout-secs N] QUESTION...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some((command, rest)) = args.split_first()
        && command == "research"
    {
        return research_command::run(rest);
    }
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match factory_command::run(&words) {
        Ok(said) => {
            print!("{said}");
            ExitCode::SUCCESS
        }
        Err(error) if error.to_string().starts_with("usage:") => {
            eprintln!("{error}\n{RESEARCH_USAGE}");
            ExitCode::from(2)
        }
        Err(error) => {
            eprintln!("my-factory: {error:#}");
            ExitCode::FAILURE
        }
    }
}
