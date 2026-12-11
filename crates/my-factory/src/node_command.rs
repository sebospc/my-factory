//! `my-factory node probe`: reads this machine once and says whether heavy work may start. The exit code is the
//! verdict, so a slot grant can ask it while the old tools still own the decision (shadow, plan section 7).
//! `my-factory node watch` does the same on a beat and writes the changes to the Ledger.
use std::fmt::Write as _;
use std::process::ExitCode;

use std::path::Path;

use anyhow::{Result, bail};
use my_factory_core::MachineProbe;
use my_factory_core::machine::{BYTES_PER_GB as GB, MachineReading, Room, Verdict};
use my_factory_machine_sysinfo::SysinfoProbe;

use crate::node_options::NodeOptions;
use crate::node_watch;

pub const USAGE: &str =
    "  my-factory node probe --floor PATH=START_GB,STOP_GB [--floor ...] --memory-floor-gb N
    exit 0 room, 3 no heavy start, 4 clean now and drain; any other code (2: bad command line or the machine could
    not be read) means no room
  my-factory node watch --node NAME --ledger FILE --floor ... --memory-floor-gb N [--every-secs 15]
    [--reading-every-mins 15] [--clean-root FOLDER...] [--heartbeat FILE]
    writes node.verdict when the verdict changes and node.reading on its beat; exits 1 when the Ledger refuses;
    under a stop floor each beat deletes the expired folder leases inside a --clean-root, as folder clean does;
    each beat writes its time in ms to --heartbeat, for the doctor";

pub fn run(words: &[String]) -> ExitCode {
    match words.split_first() {
        Some((command, options)) if command == "watch" => watch(options),
        Some((command, options)) if command == "probe" => probe_once(options),
        _ => usage_error(&anyhow::anyhow!("usage:")),
    }
}

fn watch(options: &[String]) -> ExitCode {
    let options = match NodeOptions::parse(options, true) {
        Ok(options) => options,
        Err(error) => return usage_error(&error),
    };
    let (node, ledger) = match node_and_ledger(&options) {
        Ok(both) => both,
        Err(error) => return usage_error(&error),
    };
    // run only returns with an error, so every exit after the command line was read is a failure.
    if let Err(error) = node_watch::run(node, ledger, &options) {
        eprintln!("my-factory node watch: {error:#}");
    }
    ExitCode::FAILURE
}

fn node_and_ledger(options: &NodeOptions) -> Result<(&str, &Path)> {
    let (Some(node), Some(ledger)) = (options.node.as_deref(), options.ledger.as_deref()) else {
        bail!("watch needs --node NAME and --ledger FILE");
    };
    Ok((node, ledger))
}

fn usage_error(error: &anyhow::Error) -> ExitCode {
    eprintln!("my-factory node: {error:#}\n{USAGE}");
    ExitCode::from(2)
}

fn probe_once(options: &[String]) -> ExitCode {
    match probe(options) {
        Ok((said, verdict)) => {
            print!("{said}");
            ExitCode::from(exit_code(verdict))
        }
        Err(error) => usage_error(&error),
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

fn probe(options: &[String]) -> Result<(String, Verdict)> {
    let floors = NodeOptions::parse(options, false)?.floors;
    let paths: Vec<&str> = floors
        .drives
        .iter()
        .map(|floor| floor.path.as_str())
        .collect();
    let reading = SysinfoProbe::new()?.read(&paths)?;
    let room = floors.assess(&reading);
    Ok((report(&reading, &room)?, room.verdict))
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
    fn a_watch_needs_both_its_node_and_its_ledger() {
        let options = |line: &str| NodeOptions::parse(&words(line), true).unwrap();
        for line in [
            "--ledger l.sqlite --floor /=30,15 --memory-floor-gb 4",
            "--node pc --floor /=30,15 --memory-floor-gb 4",
        ] {
            assert!(node_and_ledger(&options(line)).is_err(), "{line}");
        }
        let both = options("--node pc --ledger l.sqlite --floor /=30,15 --memory-floor-gb 4");
        assert_eq!(
            node_and_ledger(&both).unwrap(),
            ("pc", Path::new("l.sqlite"))
        );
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
        let (said, _) = probe(&words("--floor /=0.5,0 --memory-floor-gb 0")).unwrap();
        assert!(said.contains("drive /: "), "{said}");
        assert!(
            said.lines().last().unwrap().starts_with("verdict: "),
            "{said}"
        );
    }
}
