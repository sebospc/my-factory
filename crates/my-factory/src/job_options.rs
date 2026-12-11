//! The command line of `my-factory job run`.
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};

/// What every job gets from the runner's own environment; anything else only by --pass-env NAME, so a secret the
/// runner holds never reaches a build log by default.
const PASSED_BY_DEFAULT: [&str; 8] = [
    "PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "TERM",
];

#[derive(Debug, PartialEq, Eq)]
pub struct JobOptions {
    pub kind: String,
    pub node: String,
    pub drive: String,
    pub ledger: PathBuf,
    pub stall_after: Option<Duration>,
    pub passed_env: Vec<String>,
    pub argv: Vec<String>,
}

impl JobOptions {
    pub fn parse(words: &[String]) -> Result<Self> {
        let split_at = words
            .iter()
            .position(|word| word == "--")
            .context("the job goes after --")?;
        let (options, argv) = (&words[..split_at], &words[split_at + 1..]);
        if argv.is_empty() {
            bail!("no program after --");
        }
        let (mut kind, mut node, mut drive, mut ledger, mut stall_after) =
            (None, None, None, None, None);
        let mut passed_env: Vec<String> = PASSED_BY_DEFAULT.map(String::from).into();
        for pair in options.chunks(2) {
            match pair {
                [flag, value] if flag == "--kind" => kind = Some(value.clone()),
                [flag, value] if flag == "--node" => node = Some(value.clone()),
                [flag, value] if flag == "--drive" => drive = Some(value.clone()),
                [flag, value] if flag == "--ledger" => ledger = Some(value.into()),
                [flag, value] if flag == "--stall-mins" => {
                    stall_after = Some(Duration::from_mins(stall_minutes(value)?));
                }
                [flag, value] if flag == "--pass-env" => passed_env.push(value.clone()),
                _ => bail!("unknown option {}", pair.join(" ")),
            }
        }
        let (Some(kind), Some(node), Some(drive), Some(ledger)) = (kind, node, drive, ledger)
        else {
            bail!("run needs --kind KIND, --node NAME, --drive PATH and --ledger FILE");
        };
        Ok(Self {
            kind,
            node,
            drive,
            ledger,
            stall_after,
            passed_env,
            argv: argv.to_vec(),
        })
    }
}

fn stall_minutes(value: &str) -> Result<u64> {
    match value.parse::<u64>() {
        // A day of silence is no stall check at all.
        Ok(minutes @ 1..=1440) => Ok(minutes),
        _ => bail!("--stall-mins takes whole minutes from 1 to 1440, not {value}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn a_full_command_line_is_read() {
        let options = JobOptions::parse(&words(
            "--kind test --node mac --drive / --ledger l.sqlite --stall-mins 20 --pass-env DEVELOPER_DIR -- \
             xcodebuild test -scheme App",
        ))
        .unwrap();
        assert_eq!(options.kind, "test");
        assert_eq!(options.node, "mac");
        assert_eq!(options.drive, "/");
        assert_eq!(options.ledger, PathBuf::from("l.sqlite"));
        assert_eq!(options.stall_after, Some(Duration::from_mins(20)));
        assert_eq!(
            options.passed_env.last().map(String::as_str),
            Some("DEVELOPER_DIR")
        );
        assert!(options.passed_env.iter().any(|name| name == "PATH"));
        assert_eq!(options.argv, words("xcodebuild test -scheme App"));
    }

    #[test]
    fn options_after_the_separator_belong_to_the_job() {
        let options = JobOptions::parse(&words(
            "--kind k --node n --drive / --ledger l -- sh -c x -- --kind y",
        ))
        .unwrap();
        assert_eq!(options.kind, "k");
        assert_eq!(options.argv, words("sh -c x -- --kind y"));
        assert_eq!(options.stall_after, None);
    }

    #[test]
    fn each_required_option_and_the_job_must_be_there() {
        let full = "--kind k --node n --drive / --ledger l";
        for left_out in ["--kind k ", "--node n ", "--drive / ", " --ledger l"] {
            let line = full.replace(left_out, "").trim().to_owned() + " -- true";
            assert!(JobOptions::parse(&words(&line)).is_err(), "{line}");
        }
        assert!(JobOptions::parse(&words(full)).is_err());
        assert!(JobOptions::parse(&words(&format!("{full} --"))).is_err());
    }

    #[test]
    fn a_stall_outside_one_minute_to_a_day_or_an_unknown_option_is_refused() {
        for bad in [
            "--stall-mins 0",
            "--stall-mins 1441",
            "--stall-mins x",
            "--color red",
            "--kind",
        ] {
            let line = format!("--kind k --node n --drive / --ledger l {bad} -- true");
            assert!(JobOptions::parse(&words(&line)).is_err(), "{line}");
        }
    }
}
