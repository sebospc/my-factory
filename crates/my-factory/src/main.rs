//! my-factory: the factory binary. Today one command, `research`, the Codex utility.

mod research_args;
mod research_command;

use std::process::ExitCode;

const USAGE: &str = "usage: my-factory research --out FILE [--template research|fact-check|docs|image|none] \
[--thinking off|minimal|low|medium|high|xhigh|max] [--timeout-secs N] QUESTION...";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((command, rest)) if command == "research" => research_command::run(rest),
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}
