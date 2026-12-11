//! `my-factory doctor`: restarts a component whose heartbeat file went quiet. Runs under systemd or launchd itself,
//! which restart it when it exits.
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use my_factory_core::doctor::Patrol;
use my_factory_core::{EventLog, ServiceManager};
use my_factory_ledger_sqlite::SqliteLedger;
use my_factory_service_manager::SystemServices;

use crate::factory_command::now_unix_ms;

pub const USAGE: &str = "  my-factory doctor --ledger FILE --watch NAME=HEARTBEAT_FILE=UNIT... [--quiet-secs 60] \
[--every-secs 30]
    each round reads every heartbeat file (the time in ms its component last beat) and restarts the unit of one
    quiet longer than --quiet-secs, then gives it that long to beat again; --quiet-secs must exceed the
    component's longest beat (a node watch beat under the stop floor holds its whole cleanup); writes doctor.restarted or
    doctor.restart_failed; exits 1 when the Ledger refuses, 64 bad command line";

const QUIET_SECS: u64 = 60;
const EVERY_SECS: u64 = 30;

#[derive(Debug, PartialEq, Eq)]
struct Watched {
    name: String,
    heartbeat: PathBuf,
    unit: String,
}

#[derive(Debug, PartialEq, Eq)]
struct DoctorOptions {
    ledger: PathBuf,
    watched: Vec<Watched>,
    quiet_secs: u64,
    every_secs: u64,
}

pub fn run(words: &[String]) -> ExitCode {
    let options = match parse(words) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("my-factory doctor: {error:#}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    // patrol only returns with an error, so every exit after the command line was read is a failure.
    if let Err(error) = patrol(&options) {
        eprintln!("my-factory doctor: {error:#}");
    }
    ExitCode::FAILURE
}

fn patrol(options: &DoctorOptions) -> Result<()> {
    let mut ledger = SqliteLedger::open(&options.ledger)?;
    let mut patrol = Patrol::new(i64::try_from(options.quiet_secs * 1000)?);
    loop {
        round(
            &mut patrol,
            &options.watched,
            &mut SystemServices,
            &mut ledger,
            now_unix_ms()?,
        )?;
        std::thread::sleep(Duration::from_secs(options.every_secs));
    }
}

fn round<S, L>(
    patrol: &mut Patrol,
    watched: &[Watched],
    services: &mut S,
    ledger: &mut L,
    now_ms: i64,
) -> Result<()>
where
    S: ServiceManager,
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    for component in watched {
        if let Some(why) = patrol.quiet(&component.name, last_beat(&component.heartbeat), now_ms) {
            let restart = services
                .restart(&component.unit)
                .map_err(|error| error.to_string());
            ledger.append(&Patrol::restart_event(
                &component.name,
                &why,
                restart,
                now_ms,
            )?)?;
        }
    }
    Ok(())
}

/// A missing or unreadable heartbeat is no heartbeat: the component never started or can not write.
fn last_beat(heartbeat: &Path) -> Option<i64> {
    std::fs::read_to_string(heartbeat).ok()?.trim().parse().ok()
}

fn parse(words: &[String]) -> Result<DoctorOptions> {
    let (mut ledger, mut watched) = (None, Vec::new());
    let (mut quiet_secs, mut every_secs) = (QUIET_SECS, EVERY_SECS);
    for pair in words.chunks(2) {
        match pair {
            [flag, value] if flag == "--ledger" => ledger = Some(value.into()),
            [flag, value] if flag == "--watch" => watched.push(watched_from(value)?),
            [flag, value] if flag == "--quiet-secs" => quiet_secs = seconds(flag, value)?,
            [flag, value] if flag == "--every-secs" => every_secs = seconds(flag, value)?,
            _ => bail!("unknown option {}", pair.join(" ")),
        }
    }
    if watched.is_empty() {
        bail!("give at least one --watch NAME=HEARTBEAT_FILE=UNIT");
    }
    Ok(DoctorOptions {
        ledger: ledger.context("give --ledger FILE")?,
        watched,
        quiet_secs,
        every_secs,
    })
}

/// The name and unit never hold '=', a path may.
fn watched_from(value: &str) -> Result<Watched> {
    let shape = || format!("--watch {value} is not NAME=HEARTBEAT_FILE=UNIT");
    let (name, rest) = value.split_once('=').with_context(shape)?;
    let (heartbeat, unit) = rest.rsplit_once('=').with_context(shape)?;
    if [name, heartbeat, unit]
        .iter()
        .any(|part| part.trim().is_empty())
    {
        bail!(shape());
    }
    Ok(Watched {
        name: name.to_owned(),
        heartbeat: heartbeat.into(),
        unit: unit.to_owned(),
    })
}

fn seconds(flag: &str, value: &str) -> Result<u64> {
    match value.parse() {
        Ok(secs @ 1..=3600) => Ok(secs),
        _ => bail!("{flag} takes whole seconds from 1 to 3600, not {value}"),
    }
}

#[cfg(test)]
#[path = "doctor_command_tests.rs"]
mod tests;
