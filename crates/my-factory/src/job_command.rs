//! `my-factory job run`: runs one job on this node, only while the job peak rule leaves room for it, and writes what
//! the job took from the disk to the Ledger so the rule still knows it after a restart.
use std::io::Write as _;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use my_factory_core::job::{DiskPeak, JobPeak, PHASES_KIND, PeakRule, PhaseMarks, node_actor};
use my_factory_core::machine::BYTES_PER_GB;
use my_factory_core::{Event, EventLog, MachineProbe};
use my_factory_job_process::{JobEnd, JobSpec, Output};
use my_factory_ledger_sqlite::SqliteLedger;
use my_factory_machine_sysinfo::SysinfoProbe;

use crate::job_options::JobOptions;
use crate::memory_cap::{USER_BUS_VARIABLE, scopes_available};

pub const USAGE: &str = "  my-factory job run --kind KIND --node NAME --drive PATH --ledger FILE [--stall-mins N] \
[--pass-env NAME]... [--memory-max-gb N [--swap-max-gb N]] [--memory-floor-gb N] [--disk-floor-gb N] \
[--phase NAME=TEXT]... -- PROGRAM [ARG]...
    runs PROGRAM with only PATH, HOME, USER, LOGNAME, LANG, LC_ALL, TMPDIR, TERM and each --pass-env NAME;
    --memory-max-gb runs it in a systemd scope the kernel kills it in past that cap (no swap unless --swap-max-gb);
    without systemd (a Mac) it runs uncapped and says so; --memory-floor-gb refuses it under that much free memory,
    --disk-floor-gb under that much free on PATH (give the node's start floor, so no job starts once it drains);
    each --phase writes when TEXT first showed in the output to one job.phases event
    exit: the job's own code, 75 refused by the disk rule or a floor, 124 stalled, 125 ended by a signal
    (a kill by the memory cap too), 64 bad command line,
    70 the runner itself failed; a job's own 75, 124 or 125 reads the same, and the runner's last line on
    stderr says which it was";

/// The room a job must leave after its kind's largest peak (rule since 2026-12-11).
const LEAVE_FREE_GB: f64 = 5.0;
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const TERM_GRACE: Duration = Duration::from_secs(10);
const REFUSED_KIND: &str = "job.refused";

pub fn run(words: &[String]) -> ExitCode {
    let options = match words.split_first() {
        Some((command, rest)) if command == "run" => JobOptions::parse(rest),
        _ => Err(anyhow::anyhow!("job takes run")),
    };
    let options = match options {
        Ok(options) => options,
        Err(error) => {
            eprintln!("my-factory job: {error:#}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    let options = within_memory_cap(options, std::env::var_os("PATH").as_deref());
    let ran = SqliteLedger::open(&options.ledger)
        .map_err(anyhow::Error::from)
        .and_then(|mut ledger| run_job(&options, SysinfoProbe::new()?, &mut ledger, SAMPLE_EVERY));
    ran.unwrap_or_else(|error| {
        eprintln!("my-factory job: {error:#}");
        ExitCode::from(70)
    })
}

fn within_memory_cap(mut options: JobOptions, search_path: Option<&std::ffi::OsStr>) -> JobOptions {
    let Some(cap) = options.memory_cap else {
        return options;
    };
    if scopes_available(search_path) {
        options.argv = cap.scoped(&options.argv);
        options.passed_env.push(USER_BUS_VARIABLE.into());
    } else {
        eprintln!(
            "runner: no systemd-run here, so the job runs without its {} GB memory cap",
            cap.memory_max_gb
        );
    }
    options
}

fn run_job<P, L>(
    options: &JobOptions,
    mut probe: P,
    ledger: &mut L,
    sample_every: Duration,
) -> Result<ExitCode>
where
    P: MachineProbe + Send,
    P::Error: Send + Sync + 'static,
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    let started_ms = now_ms()?;
    let rule = PeakRule::new(
        LEAVE_FREE_GB,
        read_back_peaks(ledger, &options.node)?,
        started_ms,
    )?;
    let reading = probe.read(&[&options.drive])?;
    if let Some(floor_gb) = options.memory_floor_gb {
        let memory_gb = gb(reading.memory_available_bytes);
        if memory_gb < f64::from(floor_gb) {
            let why = format!(
                "{memory_gb:.1} GB memory free, under the {floor_gb} GB a {} job needs to start",
                options.kind
            );
            return refuse(ledger, options, started_ms, &why);
        }
    }
    let free_at_start = gb(reading
        .drives
        .first()
        .with_context(|| format!("{} could not be read", options.drive))?
        .free_bytes);
    if let Some(floor_gb) = options.disk_floor_gb
        && free_at_start < f64::from(floor_gb)
    {
        let why = format!(
            "{free_at_start:.1} GB free on {}, under the {floor_gb} GB a {} job needs to start",
            options.drive, options.kind
        );
        return refuse(ledger, options, started_ms, &why);
    }
    if let Err(refusal) = rule.admits(&options.kind, free_at_start, started_ms) {
        return refuse(ledger, options, started_ms, &refusal.to_string());
    }

    let spec = JobSpec {
        argv: options.argv.clone(),
        cwd: std::env::current_dir()?,
        env: options
            .passed_env
            .iter()
            .filter_map(|name| Some((name.clone(), std::env::var(name).ok()?)))
            .collect(),
        stall_after: options.stall_after,
        term_grace: TERM_GRACE,
    };
    let mut marks = PhaseMarks::new(&options.phases)?;
    let started = Instant::now();
    let (end, peak, ended) = run_sampling_disk(
        &spec,
        probe,
        &options.drive,
        free_at_start,
        sample_every,
        &mut |output, bytes| {
            marks.see(
                output == Output::Stderr,
                bytes,
                elapsed_ms(started, Instant::now()),
            );
            pass_on(output, bytes);
        },
    )?;
    if !marks.is_empty() {
        let phases = marks.summary(elapsed_ms(started, ended));
        ledger.append(&Event::new(
            now_ms()?,
            &node_actor(&options.node),
            PHASES_KIND,
            &options.kind,
            &phases,
        )?)?;
        eprintln!("runner: phases: {phases}");
    }
    let taken_gb = (peak.taken_gb() * 10.0).round() / 10.0;
    let job_peak = JobPeak {
        at_unix_ms: now_ms()?,
        kind: options.kind.clone(),
        taken_gb,
    };
    ledger.append(&job_peak.to_event(&options.node)?)?;
    eprintln!("runner: peak disk use {taken_gb:.1} GB");
    Ok(exit_code(&end))
}

fn refuse<L>(ledger: &mut L, options: &JobOptions, at_unix_ms: i64, why: &str) -> Result<ExitCode>
where
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    ledger.append(&Event::new(
        at_unix_ms,
        &node_actor(&options.node),
        REFUSED_KIND,
        &options.kind,
        why,
    )?)?;
    eprintln!("runner: {why}");
    Ok(ExitCode::from(75))
}

/// Free disk is read every `sample_every` while the job runs, and once more after it; the deepest drop is the job's
/// peak. Also gives when the job ended: the sampler may still sleep up to `sample_every` after that.
fn run_sampling_disk<P>(
    spec: &JobSpec,
    mut probe: P,
    drive: &str,
    free_at_start: f64,
    sample_every: Duration,
    on_output: &mut dyn FnMut(Output, &[u8]),
) -> Result<(JobEnd, DiskPeak, Instant)>
where
    P: MachineProbe + Send,
    P::Error: Send + Sync + 'static,
{
    let job_done = AtomicBool::new(false);
    let never_stopped = AtomicBool::new(false);
    thread::scope(|scope| {
        let sampler = scope.spawn(|| {
            let mut peak = DiskPeak::new(free_at_start);
            loop {
                // A failed read is a missing sample, not a reason to stop the job.
                if let Ok(free) = free_gb(&mut probe, drive) {
                    peak.observe(free);
                }
                if job_done.load(Ordering::Relaxed) {
                    return peak;
                }
                thread::sleep(sample_every);
            }
        });
        let end = my_factory_job_process::run(spec, &never_stopped, on_output);
        let ended = Instant::now();
        job_done.store(true, Ordering::Relaxed);
        let peak = sampler
            .join()
            .map_err(|_| anyhow::anyhow!("the disk sampler panicked"))?;
        Ok((end?, peak, ended))
    })
}

fn pass_on(output: Output, bytes: &[u8]) {
    // A closed terminal must not end the job; its output is lost either way.
    let _ = match output {
        Output::Stdout => std::io::stdout().write_all(bytes),
        Output::Stderr => std::io::stderr().write_all(bytes),
    };
}

// Reads the whole Ledger at each start: fine for now; a since-time query once it holds a few 100k events.
fn read_back_peaks<L: EventLog>(ledger: &L, node: &str) -> Result<Vec<JobPeak>>
where
    L::Error: Send + Sync + 'static,
{
    Ok(ledger
        .since(0, usize::MAX)?
        .iter()
        .filter_map(|(_, event)| JobPeak::from_event(event, node))
        .collect())
}

fn free_gb<P>(probe: &mut P, drive: &str) -> Result<f64>
where
    P: MachineProbe,
    P::Error: Send + Sync + 'static,
{
    let reading = probe.read(&[drive])?;
    let drive_reading = reading
        .drives
        .first()
        .with_context(|| format!("{drive} could not be read"))?;
    Ok(gb(drive_reading.free_bytes))
}

#[allow(clippy::cast_precision_loss)] // a byte count past 2^53 is 8 PB
fn gb(bytes: u64) -> f64 {
    bytes as f64 / BYTES_PER_GB
}

fn elapsed_ms(started: Instant, at: Instant) -> u64 {
    u64::try_from(at.duration_since(started).as_millis()).unwrap_or(u64::MAX)
}

fn now_ms() -> Result<i64> {
    Ok(i64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn exit_code(end: &JobEnd) -> ExitCode {
    match end {
        JobEnd::Exited { code: Some(code) } => ExitCode::from(u8::try_from(*code).unwrap_or(1)),
        JobEnd::Stalled { quiet_for } => {
            eprintln!(
                "runner: stopped after {} s with no output",
                quiet_for.as_secs()
            );
            ExitCode::from(124)
        }
        JobEnd::Exited { code: None } | JobEnd::Stopped => {
            eprintln!("runner: ended by a signal");
            ExitCode::from(125)
        }
    }
}

#[cfg(test)]
#[path = "job_command_tests.rs"]
mod tests;
