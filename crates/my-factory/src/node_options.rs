//! The command line of `my-factory node`: the floors every subcommand needs, and what only `watch` takes.
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use my_factory_core::machine::{DriveFloor, Floors};

const PROBE_EVERY_SECS: u64 = 15;
const READING_EVERY_MINS: u64 = 15;

pub struct NodeOptions {
    pub floors: Floors,
    pub node: Option<String>,
    pub ledger: Option<PathBuf>,
    pub clean_roots: Vec<PathBuf>,
    pub heartbeat: Option<PathBuf>,
    pub probe_every_secs: u64,
    pub reading_every_ms: i64,
}

impl NodeOptions {
    /// `watch_options` says whether --node, --ledger, --clean-root, --heartbeat, --every-secs and
    /// --reading-every-mins are allowed.
    pub fn parse(options: &[String], watch_options: bool) -> Result<Self> {
        let mut drives = Vec::new();
        let mut memory_floor_gb = None;
        let mut node = None;
        let mut ledger = None;
        let mut clean_roots = Vec::new();
        let mut heartbeat = None;
        let mut probe_every_secs = PROBE_EVERY_SECS;
        let mut reading_every_mins = READING_EVERY_MINS;
        for pair in options.chunks(2) {
            match (pair, watch_options) {
                ([flag, value], _) if flag == "--floor" => drives.push(drive_floor(value)?),
                ([flag, value], _) if flag == "--memory-floor-gb" => {
                    memory_floor_gb = Some(number(value)?);
                }
                ([flag, value], true) if flag == "--node" => node = Some(value.clone()),
                ([flag, value], true) if flag == "--ledger" => ledger = Some(value.into()),
                ([flag, value], true) if flag == "--clean-root" => clean_roots.push(value.into()),
                ([flag, value], true) if flag == "--heartbeat" => heartbeat = Some(value.into()),
                ([flag, value], true) if flag == "--every-secs" => probe_every_secs = whole(value)?,
                ([flag, value], true) if flag == "--reading-every-mins" => {
                    reading_every_mins = whole(value)?;
                }
                _ => bail!("unknown option {}", pair.join(" ")),
            }
        }
        if drives.is_empty() {
            bail!("give at least one --floor: a node with no floor would always say room");
        }
        // Required: a forgotten memory floor would silently never block, so 0 has to be written out.
        let memory_floor_gb = memory_floor_gb.context("give --memory-floor-gb")?;
        Ok(Self {
            floors: Floors::new(drives, memory_floor_gb)?,
            node,
            ledger,
            clean_roots,
            heartbeat,
            probe_every_secs,
            // The beat is given in minutes and kept in the Ledger's milliseconds; a value too big for that is refused.
            reading_every_ms: reading_every_mins
                .checked_mul(60_000)
                .and_then(|ms| i64::try_from(ms).ok())
                .context("--reading-every-mins is too large")?,
        })
    }
}

fn number(value: &str) -> Result<f64> {
    value
        .parse()
        .with_context(|| format!("{value} is not a number of GB"))
}

fn whole(value: &str) -> Result<u64> {
    match value.parse() {
        Ok(0) | Err(_) => bail!("{value} is not a whole number above 0"),
        Ok(parsed) => Ok(parsed),
    }
}

fn drive_floor(value: &str) -> Result<DriveFloor> {
    let shape = || format!("--floor {value} is not PATH=START_GB,STOP_GB");
    // The numbers never hold '=', a path may.
    let (path, numbers) = value.rsplit_once('=').with_context(shape)?;
    let (start, stop) = numbers.split_once(',').with_context(shape)?;
    Ok(DriveFloor {
        path: path.to_owned(),
        start_free_gb: start.parse().with_context(shape)?,
        stop_free_gb: stop.parse().with_context(shape)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn floors_read_from_the_command_line_keep_every_path_and_the_memory_floor() {
        let options = NodeOptions::parse(
            &words(
                "--floor /data=30,15 --floor /=40.5,20 --floor /mnt/a=b=10,5 --memory-floor-gb 4",
            ),
            false,
        )
        .unwrap();
        let floors = options.floors;
        assert_eq!(floors.drives.len(), 3);
        assert_eq!(floors.drives[2].path, "/mnt/a=b");
        assert_eq!(floors.drives[1].path, "/");
        assert!((floors.drives[1].start_free_gb - 40.5).abs() < f64::EPSILON);
        assert!((floors.memory_floor_gb - 4.0).abs() < f64::EPSILON);
        assert_eq!(
            (options.probe_every_secs, options.reading_every_ms),
            (15, 900_000)
        );
    }

    #[test]
    fn watch_options_are_read_only_where_allowed() {
        let line = "--floor /=30,15 --memory-floor-gb 4 --node mac --ledger l.sqlite --every-secs 5 --reading-every-mins 1 \
--clean-root /mnt/a --clean-root /mnt/b --heartbeat /run/beat";
        let options = NodeOptions::parse(&words(line), true).unwrap();
        assert_eq!(options.node.as_deref(), Some("mac"));
        assert_eq!(options.ledger, Some(PathBuf::from("l.sqlite")));
        assert_eq!(options.heartbeat, Some(PathBuf::from("/run/beat")));
        assert_eq!(
            options.clean_roots,
            [PathBuf::from("/mnt/a"), PathBuf::from("/mnt/b")]
        );
        assert_eq!(
            (options.probe_every_secs, options.reading_every_ms),
            (5, 60_000)
        );
        for watch_only in [
            "--node mac",
            "--ledger l.sqlite",
            "--clean-root /mnt/a",
            "--heartbeat /run/beat",
            "--every-secs 5",
            "--reading-every-mins 1",
        ] {
            let probe_line = format!("--floor /=30,15 --memory-floor-gb 4 {watch_only}");
            assert!(
                NodeOptions::parse(&words(&probe_line), false).is_err(),
                "probe took {watch_only}"
            );
        }
    }

    #[test]
    fn a_bad_floor_a_missing_floor_a_bad_beat_or_an_unknown_option_is_refused() {
        for line in [
            "",
            "--floor /data",
            "--floor /data=30",
            "--floor /data=15,30",
            "--floor /=30,15 --memory-floor-gb 4 --wat 1",
            "--floor /=30,15",
            "--floor /=30,15 --memory-floor-gb nan",
            "--floor /=30,15 --memory-floor-gb -1",
            "--floor /=30,15 --memory-floor-gb 4 --every-secs 0",
            "--floor /=30,15 --memory-floor-gb 4 --reading-every-mins x",
            "--floor /=30,15 --memory-floor-gb 4 --reading-every-mins 307445734561826",
            "--floor /=30,15 --memory-floor-gb 4 --reading-every-mins 153722867280913",
            "--floor",
        ] {
            assert!(NodeOptions::parse(&words(line), true).is_err(), "{line}");
        }
    }
}
