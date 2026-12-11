//! `my-factory node probe`: reads this machine once and says whether heavy work may start. The exit code is the
//! verdict, so a slot grant can ask it while the old tools still own the decision (shadow, plan section 7).
use std::fmt::Write as _;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use my_factory_core::MachineProbe;
use my_factory_core::machine::{
    BYTES_PER_GB as GB, DriveFloor, Floors, MachineReading, Room, Verdict,
};
use my_factory_machine_sysinfo::SysinfoProbe;

pub const USAGE: &str =
    "  my-factory node probe --floor PATH=START_GB,STOP_GB [--floor ...] --memory-floor-gb N
    exit 0 room, 3 no heavy start, 4 clean now and drain; any other code (2: bad command line or the machine could
    not be read) means no room";

pub fn run(words: &[String]) -> ExitCode {
    match probe(words) {
        Ok((said, verdict)) => {
            print!("{said}");
            ExitCode::from(exit_code(verdict))
        }
        Err(error) => {
            eprintln!("my-factory node: {error:#}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// The slot grant reads these codes, so they never change.
fn exit_code(verdict: Verdict) -> u8 {
    match verdict {
        Verdict::Room => 0,
        Verdict::NoHeavyStart => 3,
        Verdict::CleanAndDrain => 4,
    }
}

fn probe(words: &[String]) -> Result<(String, Verdict)> {
    let floors = floors_from(words)?;
    let paths: Vec<&str> = floors
        .drives
        .iter()
        .map(|floor| floor.path.as_str())
        .collect();
    let reading = SysinfoProbe::new()?.read(&paths)?;
    let room = floors.assess(&reading);
    Ok((report(&reading, &room)?, room.verdict))
}

fn floors_from(words: &[String]) -> Result<Floors> {
    let Some(("probe", options)) = words
        .split_first()
        .map(|(first, rest)| (first.as_str(), rest))
    else {
        bail!("usage:");
    };
    let mut drives = Vec::new();
    let mut memory_floor_gb = None;
    for pair in options.chunks(2) {
        match pair {
            [flag, value] if flag == "--floor" => drives.push(drive_floor(value)?),
            [flag, value] if flag == "--memory-floor-gb" => {
                memory_floor_gb = Some(
                    value
                        .parse()
                        .with_context(|| format!("{value} is not a number of GB"))?,
                );
            }
            _ => bail!("unknown option {}", pair.join(" ")),
        }
    }
    if drives.is_empty() {
        bail!("give at least one --floor: a node with no floor would always say room");
    }
    // Required: a forgotten memory floor would silently never block, so 0 has to be written out.
    let memory_floor_gb = memory_floor_gb.context("give --memory-floor-gb")?;
    Ok(Floors::new(drives, memory_floor_gb)?)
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

#[allow(clippy::cast_precision_loss)] // shown with one decimal at most
fn report(reading: &MachineReading, room: &Room) -> Result<String> {
    let mut said = String::new();
    writeln!(
        said,
        "machine: {:.1} GB memory free, swap {:.1} of {:.1} GB used, load {:.2}",
        reading.memory_available_bytes as f64 / GB,
        reading.swap_used_bytes as f64 / GB,
        reading.swap_total_bytes as f64 / GB,
        reading.load_one_minute
    )?;
    for drive in &reading.drives {
        writeln!(
            said,
            "drive {}: {:.0} GB free of {:.0} GB",
            drive.path,
            drive.free_bytes as f64 / GB,
            drive.total_bytes as f64 / GB
        )?;
    }
    for path in &room.clean_now {
        writeln!(said, "clean now: {path}")?;
    }
    let reasons = if room.reasons.is_empty() {
        String::new()
    } else {
        format!(": {}", room.reasons.join("; "))
    };
    writeln!(said, "verdict: {}{reasons}", room.verdict.name())?;
    Ok(said)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn floors_read_from_the_command_line_keep_every_path_and_the_memory_floor() {
        let floors = floors_from(&words(
            "probe --floor /data=30,15 --floor /=40.5,20 --floor /mnt/a=b=10,5 --memory-floor-gb 4",
        ))
        .unwrap();
        assert_eq!(floors.drives.len(), 3);
        assert_eq!(floors.drives[2].path, "/mnt/a=b");
        assert_eq!(floors.drives[1].path, "/");
        assert!((floors.drives[1].start_free_gb - 40.5).abs() < f64::EPSILON);
        assert!((floors.memory_floor_gb - 4.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_bad_floor_a_missing_floor_or_an_unknown_option_is_refused() {
        for line in [
            "probe",
            "probe --floor /data",
            "probe --floor /data=30",
            "probe --floor /data=15,30",
            "probe --floor /=30,15 --memory-floor-gb 4 --wat 1",
            "probe --floor /=30,15",
            "probe --floor /=30,15 --memory-floor-gb nan",
            "probe --floor /=30,15 --memory-floor-gb -1",
            "probe --floor",
            "status --floor /=30,15",
        ] {
            assert!(floors_from(&words(line)).is_err(), "{line}");
        }
    }

    #[test]
    fn each_verdict_has_its_own_fixed_exit_code() {
        assert_eq!(
            [Verdict::Room, Verdict::NoHeavyStart, Verdict::CleanAndDrain].map(exit_code),
            [0, 3, 4]
        );
    }

    #[test]
    fn a_probe_of_this_machine_reports_its_root_drive_and_a_verdict() {
        let (said, _) = probe(&words("probe --floor /=0.5,0 --memory-floor-gb 0")).unwrap();
        assert!(said.contains("drive /: "), "{said}");
        assert!(
            said.lines().last().unwrap().starts_with("verdict: "),
            "{said}"
        );
    }
}
