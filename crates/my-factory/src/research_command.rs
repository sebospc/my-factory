use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use utility_codex::{GentleShell, ask};

use crate::research_args::ResearchArgs;

/// Composition root for `research`: the gentle-shell launcher on PATH, fresh folders under the system temp folder.
pub fn run(args: &[String]) -> ExitCode {
    let args = match ResearchArgs::parse(args) {
        Ok(args) => args,
        Err(reason) => {
            eprintln!("my-factory research: {reason}");
            return ExitCode::from(2);
        }
    };
    let runner = GentleShell::new("gentle-shell", Vec::new(), std::env::temp_dir());
    let result = ask(
        &runner,
        args.template,
        &args.question,
        &args.thinking,
        args.timeout,
    );
    let log_path = log_path(&args.out);
    let (log, outcome) = match &result {
        Ok(answer) => (answer.log.as_str(), "ok".to_owned()),
        Err(error) => (error.log(), error.to_string()),
    };
    let written = fs::write(&log_path, format!("{log}\nresult: {outcome}\n")).and_then(|()| {
        result.as_ref().map_or(Ok(()), |answer| {
            fs::write(&args.out, with_final_newline(&answer.markdown))
        })
    });
    if let Err(error) = written {
        eprintln!(
            "my-factory research: could not write {}: {error}",
            args.out.display()
        );
        return ExitCode::FAILURE;
    }
    match result {
        Ok(_) => {
            println!("{}", args.out.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("my-factory research: {error} (log: {})", log_path.display());
            ExitCode::FAILURE
        }
    }
}

fn log_path(out: &Path) -> PathBuf {
    let mut name = out.as_os_str().to_owned();
    name.push(".log");
    PathBuf::from(name)
}

fn with_final_newline(markdown: &str) -> String {
    format!("{}\n", markdown.trim_end())
}
