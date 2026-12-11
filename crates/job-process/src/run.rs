use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use thiserror::Error;

use crate::{JobEnd, JobSpec, Output};

const TICK: Duration = Duration::from_millis(100);
/// After the job ends, output still in the pipes gets this long; a process that left the group may hold them forever.
const DRAIN_FOR: Duration = Duration::from_secs(2);

#[derive(Debug, Error)]
pub enum RunError {
    #[error("a job needs a program to run")]
    NoProgram,
    #[error("starting {program}: {source}")]
    Start { program: String, source: io::Error },
    #[error("watching the job: {0}")]
    Wait(#[from] io::Error),
    #[error("the job's process id {0} does not fit a pid")]
    Pid(u32),
}

/// Runs `spec` until it ends, stalls or `stop` turns true, passing every chunk of output to `on_output`.
///
/// # Errors
/// When the job cannot start or the OS will not say whether it still runs.
pub fn run(
    spec: &JobSpec,
    stop: &AtomicBool,
    on_output: &mut dyn FnMut(Output, &[u8]),
) -> Result<JobEnd, RunError> {
    let (program, arguments) = spec.argv.split_first().ok_or(RunError::NoProgram)?;
    let mut child = Command::new(program)
        .args(arguments)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| RunError::Start {
            program: program.clone(),
            source,
        })?;
    let group = i32::try_from(child.id())
        .map(Pid::from_raw)
        .map_err(|_| RunError::Pid(child.id()))?;
    let (sender, chunks) = mpsc::channel();
    if let Some(stdout) = child.stdout.take() {
        forward(stdout, Output::Stdout, sender.clone());
    }
    if let Some(stderr) = child.stderr.take() {
        forward(stderr, Output::Stderr, sender);
    }

    let mut last_heard = Instant::now();
    loop {
        match chunks.recv_timeout(TICK) {
            Ok((output, bytes)) => {
                last_heard = Instant::now();
                on_output(output, &bytes);
            }
            Err(RecvTimeoutError::Disconnected) => thread::sleep(TICK),
            Err(RecvTimeoutError::Timeout) => {}
        }
        if let Some(status) = child.try_wait()? {
            // What the job left running in the background would keep the pipes open and the drive busy.
            kill_group(group, Signal::SIGKILL);
            drain(&chunks, on_output);
            return Ok(exited(status));
        }
        let quiet_for = last_heard.elapsed();
        let stalled = spec.stall_after.is_some_and(|limit| quiet_for >= limit);
        if stalled || stop.load(Ordering::Relaxed) {
            end_group(group, &mut child, spec.term_grace)?;
            drain(&chunks, on_output);
            return Ok(if stalled {
                JobEnd::Stalled { quiet_for }
            } else {
                JobEnd::Stopped
            });
        }
    }
}

fn forward(
    mut pipe: impl Read + Send + 'static,
    output: Output,
    sender: Sender<(Output, Vec<u8>)>,
) {
    thread::spawn(move || {
        let mut buffer = [0_u8; 8192];
        while let Ok(read @ 1..) = pipe.read(&mut buffer) {
            if sender.send((output, buffer[..read].to_vec())).is_err() {
                return;
            }
        }
    });
}

fn drain(chunks: &Receiver<(Output, Vec<u8>)>, on_output: &mut dyn FnMut(Output, &[u8])) {
    let until = Instant::now() + DRAIN_FOR;
    while let Ok((output, bytes)) =
        chunks.recv_timeout(until.saturating_duration_since(Instant::now()))
    {
        on_output(output, &bytes);
    }
}

fn end_group(group: Pid, child: &mut Child, term_grace: Duration) -> io::Result<()> {
    kill_group(group, Signal::SIGTERM);
    let until = Instant::now() + term_grace;
    while child.try_wait()?.is_none() && Instant::now() < until {
        thread::sleep(TICK);
    }
    // The first process may be gone while others it started still ignore SIGTERM.
    kill_group(group, Signal::SIGKILL);
    child.wait()?;
    Ok(())
}

fn kill_group(group: Pid, signal: Signal) {
    // ESRCH: nothing of the group is left, which is the goal.
    let _ = killpg(group, signal);
}

fn exited(status: ExitStatus) -> JobEnd {
    JobEnd::Exited {
        code: status.code(),
    }
}
