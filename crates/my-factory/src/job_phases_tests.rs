use super::*;

#[test]
fn a_job_with_phases_writes_when_each_text_first_showed_on_either_stream() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let options = JobOptions {
        phases: vec![
            ("testing".into(), "Testing started".into()),
            ("never".into(), "no such line".into()),
        ],
        ..options("echo building; echo 'Testing started' >&2")
    };

    let code = run_job(
        &options,
        ScriptedFree(vec![100 << 10]),
        &mut ledger,
        Duration::ZERO,
    );

    assert_eq!(code.unwrap(), ExitCode::from(0));
    assert_eq!(kinds(&ledger), ["job.phases", "job.peak"]);
    let (_, phases) = ledger.since(0, 1).unwrap().remove(0);
    assert_eq!(
        (phases.actor.as_str(), phases.subject.as_str()),
        ("node:mac", "test")
    );
    assert!(
        phases.reason.starts_with("testing at "),
        "{}",
        phases.reason
    );
    assert!(
        phases.reason.contains(", never not seen, end at "),
        "{}",
        phases.reason
    );
}

#[test]
fn a_job_without_phases_writes_no_phases_event() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let code = run_job(
        &options("exit 0"),
        ScriptedFree(vec![100 << 10]),
        &mut ledger,
        Duration::ZERO,
    );
    assert_eq!(code.unwrap(), ExitCode::from(0));
    assert_eq!(kinds(&ledger), ["job.peak"]);
}

#[test]
fn halves_of_a_text_on_stdout_and_stderr_are_not_a_phase() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let options = JobOptions {
        phases: vec![("testing".into(), "Testing started".into())],
        // The pause only orders the halves so that joined streams would match; the check holds either way.
        ..options("printf 'Testing st'; sleep 0.3; printf 'arted' >&2")
    };

    let code = run_job(
        &options,
        ScriptedFree(vec![100 << 10]),
        &mut ledger,
        Duration::ZERO,
    );

    assert_eq!(code.unwrap(), ExitCode::from(0));
    let (_, phases) = ledger.since(0, 1).unwrap().remove(0);
    assert!(
        phases.reason.starts_with("testing not seen, end at "),
        "{}",
        phases.reason
    );
}

#[test]
fn the_phases_end_is_when_the_job_ended_not_when_the_disk_sampler_woke_up() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let options = JobOptions {
        phases: vec![("x".into(), "x".into())],
        ..options("exit 0")
    };

    // The sampler sleeps 3 s between reads, so a job end read after it wakes shows 3 s or more.
    let code = run_job(
        &options,
        ScriptedFree(vec![100 << 10]),
        &mut ledger,
        Duration::from_secs(3),
    );

    assert_eq!(code.unwrap(), ExitCode::from(0));
    let (_, phases) = ledger.since(0, 1).unwrap().remove(0);
    let end_seconds: f64 = phases
        .reason
        .rsplit("end at ")
        .next()
        .unwrap()
        .trim_end_matches(" s")
        .parse()
        .unwrap();
    assert!(end_seconds < 2.0, "{}", phases.reason);
}
