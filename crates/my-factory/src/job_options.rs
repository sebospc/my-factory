//! The command line of `my-factory job run`.
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use my_factory_core::job::PhaseMarks;

use crate::memory_cap::MemoryCap;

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
    pub memory_cap: Option<MemoryCap>,
    pub memory_floor_gb: Option<u32>,
    pub disk_floor_gb: Option<u32>,
    /// NAME and the text whose first showing in the output starts that phase.
    pub phases: Vec<(String, String)>,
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
        let (mut memory_max_gb, mut swap_max_gb, mut memory_floor_gb) = (None, None, None);
        let mut disk_floor_gb = None;
        let mut phases = Vec::new();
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
                [flag, value] if flag == "--memory-max-gb" => {
                    memory_max_gb = Some(whole_gb(flag, value, 1)?);
                }
                [flag, value] if flag == "--swap-max-gb" => {
                    swap_max_gb = Some(whole_gb(flag, value, 0)?);
                }
                [flag, value] if flag == "--phase" => {
                    let (name, text) = value.split_once('=').unwrap_or((value, ""));
                    phases.push((name.to_owned(), text.to_owned()));
                }
                [flag, value] if flag == "--memory-floor-gb" => {
                    memory_floor_gb = Some(whole_gb(flag, value, 1)?);
                }
                [flag, value] if flag == "--disk-floor-gb" => {
                    disk_floor_gb = Some(drive_gb(value)?);
                }
                _ => bail!("unknown option {}", pair.join(" ")),
            }
        }
        let (Some(kind), Some(node), Some(drive), Some(ledger)) = (kind, node, drive, ledger)
        else {
            bail!("run needs --kind KIND, --node NAME, --drive PATH and --ledger FILE");
        };
        PhaseMarks::new(&phases)?;
        let memory_cap = match (memory_max_gb, swap_max_gb) {
            (Some(memory_max_gb), swap_max_gb) => Some(MemoryCap {
                memory_max_gb,
                // No swap unless asked: a job swapping past its cap slows every other job down too.
                swap_max_gb: swap_max_gb.unwrap_or(0),
            }),
            (None, Some(_)) => bail!("--swap-max-gb needs --memory-max-gb"),
            (None, None) => None,
        };
        Ok(Self {
            kind,
            node,
            drive,
            ledger,
            stall_after,
            passed_env,
            memory_cap,
            memory_floor_gb,
            disk_floor_gb,
            phases,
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

/// Whole GB up to 64, the most RAM a node of this team has.
fn whole_gb(flag: &str, value: &str, least: u32) -> Result<u32> {
    match value.parse::<u32>() {
        Ok(gb) if (least..=64).contains(&gb) => Ok(gb),
        _ => bail!("{flag} takes whole GB from {least} to 64, not {value}"),
    }
}

/// Whole GB up to 4096, past every drive of this team.
fn drive_gb(value: &str) -> Result<u32> {
    match value.parse::<u32>() {
        Ok(gb @ 1..=4096) => Ok(gb),
        _ => bail!("--disk-floor-gb takes whole GB from 1 to 4096, not {value}"),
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
        assert_eq!(
            (
                options.memory_cap,
                options.memory_floor_gb,
                options.disk_floor_gb
            ),
            (None, None, None)
        );
        assert_eq!(options.phases, []);
    }

    #[test]
    fn phases_keep_their_order_and_a_text_may_hold_an_equals_sign() {
        let options = JobOptions::parse(&words(
            "--kind k --node n --drive / --ledger l --phase testing=Testing --phase launch=a=b -- true",
        ))
        .unwrap();
        assert_eq!(
            options.phases,
            [
                ("testing".into(), "Testing".into()),
                ("launch".into(), "a=b".into())
            ]
        );
    }

    #[test]
    fn a_memory_cap_and_floor_are_read_and_swap_is_none_unless_asked() {
        let base = "--kind k --node n --drive / --ledger l";
        let capped = JobOptions::parse(&words(&format!(
            "{base} --memory-max-gb 8 --memory-floor-gb 4 --disk-floor-gb 300 -- true"
        )))
        .unwrap();
        assert_eq!(
            capped.memory_cap,
            Some(MemoryCap {
                memory_max_gb: 8,
                swap_max_gb: 0
            })
        );
        assert_eq!(
            (capped.memory_floor_gb, capped.disk_floor_gb),
            (Some(4), Some(300))
        );
        let with_swap = JobOptions::parse(&words(&format!(
            "{base} --memory-max-gb 6 --swap-max-gb 2 -- true"
        )))
        .unwrap();
        assert_eq!(with_swap.memory_cap.map(|cap| cap.swap_max_gb), Some(2));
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
            "--memory-max-gb 0",
            "--memory-max-gb 65",
            "--memory-max-gb 1.5",
            "--swap-max-gb 2",
            "--memory-max-gb 8 --swap-max-gb 65",
            "--memory-floor-gb 0",
            "--disk-floor-gb 0",
            "--disk-floor-gb 4097",
            "--phase testing",
            "--phase =Testing",
            "--phase a=x --phase a=y",
        ] {
            let line = format!("--kind k --node n --drive / --ledger l {bad} -- true");
            assert!(JobOptions::parse(&words(&line)).is_err(), "{line}");
        }
    }
}
