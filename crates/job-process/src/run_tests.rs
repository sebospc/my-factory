use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::{JobEnd, JobSpec, Output, RunError, run};
use nix::sys::signal::kill;
use nix::unistd::Pid;

const NEVER_ENDS: &str = "sleep 30 & echo $!; wait";

fn shell(script: &str, stall_after: Option<Duration>) -> JobSpec {
    JobSpec {
        argv: vec!["sh".into(), "-c".into(), script.into()],
        cwd: ".".into(),
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        stall_after,
        term_grace: Duration::from_millis(200),
    }
}

struct Ran {
    end: JobEnd,
    stdout: String,
    stderr: String,
    seconds: f64,
}

/// With `stop_at_first_output` the stop comes when the job first prints, so no test depends on timing.
fn run_with(spec: &JobSpec, stop_at_first_output: bool) -> Ran {
    let stop = AtomicBool::new(false);
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let started = Instant::now();
    let end = run(spec, &stop, &mut |output, bytes| {
        if stop_at_first_output {
            stop.store(true, Ordering::Relaxed);
        }
        match output {
            Output::Stdout => stdout.extend_from_slice(bytes),
            Output::Stderr => stderr.extend_from_slice(bytes),
        }
    })
    .unwrap();
    Ran {
        end,
        stdout: String::from_utf8(stdout).unwrap(),
        stderr: String::from_utf8(stderr).unwrap(),
        seconds: started.elapsed().as_secs_f64(),
    }
}

fn left_behind(ran: &Ran) -> Pid {
    Pid::from_raw(ran.stdout.trim().parse().unwrap())
}

/// A killed process stays a zombie until its new parent reaps it, so give that a moment.
fn is_gone(pid: Pid) -> bool {
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if kill(pid, None).is_err() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn a_job_ends_with_its_code_and_both_outputs() {
    let ran = run_with(&shell("echo hello; echo oops >&2; exit 3", None), false);
    assert_eq!(ran.end, JobEnd::Exited { code: Some(3) });
    assert_eq!(ran.stdout, "hello\n");
    assert_eq!(ran.stderr, "oops\n");
}

#[test]
fn what_a_finished_job_left_running_ends_with_it() {
    let ran = run_with(&shell("sleep 30 & echo $!", None), false);
    assert_eq!(ran.end, JobEnd::Exited { code: Some(0) });
    assert!(ran.seconds < 10.0, "took {} s", ran.seconds);
    assert!(is_gone(left_behind(&ran)));
}

#[test]
fn a_silent_job_is_stopped_with_everything_it_started() {
    let ran = run_with(&shell(NEVER_ENDS, Some(Duration::from_millis(300))), false);
    assert!(
        matches!(ran.end, JobEnd::Stalled { quiet_for } if quiet_for >= Duration::from_millis(300))
    );
    assert!(ran.seconds < 10.0, "took {} s", ran.seconds);
    assert!(is_gone(left_behind(&ran)));
}

#[test]
fn what_a_finished_job_left_running_ends_with_it_even_when_it_ignores_sigterm() {
    let ran = run_with(&shell("trap '' TERM; sleep 30 & echo $!", None), false);
    assert_eq!(ran.end, JobEnd::Exited { code: Some(0) });
    assert!(is_gone(left_behind(&ran)));
}

#[test]
fn a_job_sees_only_the_environment_it_was_given() {
    // HOME is set for the runner itself, so it shows whether the runner's environment leaks.
    let mut spec = shell(r#"echo "${HOME-unset} $JOB_NOTE $PATH""#, None);
    spec.env.push(("JOB_NOTE".into(), "given".into()));
    let ran = run_with(&spec, false);
    assert_eq!(ran.stdout, "unset given /usr/bin:/bin\n");
}

#[test]
fn a_job_that_keeps_printing_is_not_stalled() {
    let ran = run_with(
        &shell(
            "i=0; while [ $i -lt 20 ]; do echo $i; i=$((i + 1)); sleep 0.1; done",
            Some(Duration::from_secs(1)),
        ),
        false,
    );
    assert_eq!(ran.end, JobEnd::Exited { code: Some(0) });
    assert_eq!(ran.stdout.lines().count(), 20);
}

#[test]
fn a_stop_ends_the_whole_tree() {
    let ran = run_with(&shell(NEVER_ENDS, None), true);
    assert_eq!(ran.end, JobEnd::Stopped);
    assert!(ran.seconds < 10.0, "took {} s", ran.seconds);
    assert!(is_gone(left_behind(&ran)));
}

#[test]
fn a_stop_reaches_a_job_that_never_stops_printing() {
    let ran = run_with(&shell("while :; do echo x; sleep 0.01; done", None), true);
    assert_eq!(ran.end, JobEnd::Stopped);
    assert!(ran.seconds < 10.0, "took {} s", ran.seconds);
}

#[test]
fn a_stopped_job_gets_sigterm_first_to_end_cleanly() {
    let mut spec = shell(
        "trap 'echo cleaned; exit 0' TERM; echo started; sleep 30 & wait",
        Some(Duration::from_millis(300)),
    );
    spec.term_grace = Duration::from_secs(5);
    let ran = run_with(&spec, false);
    assert!(matches!(ran.end, JobEnd::Stalled { .. }));
    assert_eq!(ran.stdout, "started\ncleaned\n");
    assert!(
        ran.seconds < 3.0,
        "waited the whole grace: {} s",
        ran.seconds
    );
}

#[test]
fn a_job_that_ignores_sigterm_is_killed_after_the_grace() {
    let ran = run_with(
        &shell(
            &format!("trap '' TERM; {NEVER_ENDS}"),
            Some(Duration::from_millis(300)),
        ),
        false,
    );
    assert!(matches!(ran.end, JobEnd::Stalled { .. }));
    assert!(ran.seconds < 10.0, "took {} s", ran.seconds);
    assert!(is_gone(left_behind(&ran)));
}

#[test]
fn a_job_without_a_program_or_with_a_missing_one_does_not_start() {
    let mut spec = shell("", None);
    spec.argv.clear();
    let stop = AtomicBool::new(false);
    assert!(matches!(
        run(&spec, &stop, &mut |_, _| {}),
        Err(RunError::NoProgram)
    ));
    spec.argv = vec!["/mnt/no-such-program".into()];
    assert!(matches!(
        run(&spec, &stop, &mut |_, _| {}),
        Err(RunError::Start { .. })
    ));
}
