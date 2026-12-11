use std::convert::Infallible;

use my_factory_core::machine::{DriveReading, MachineReading};

use super::*;

/// Free MiB on the drive, one value per read; the last value stays.
struct ScriptedFree(Vec<u64>);

impl MachineProbe for ScriptedFree {
    type Error = Infallible;

    fn read(&mut self, paths: &[&str]) -> Result<MachineReading, Infallible> {
        let free_mib = if self.0.len() > 1 {
            self.0.remove(0)
        } else {
            self.0[0]
        };
        Ok(MachineReading {
            drives: vec![DriveReading {
                path: paths[0].to_owned(),
                free_bytes: free_mib << 20,
                total_bytes: 500 << 30,
            }],
            memory_available_bytes: 8 << 30,
            swap_used_bytes: 0,
            swap_total_bytes: 0,
            load_one_minute: 0.0,
        })
    }
}

fn options(script: &str) -> JobOptions {
    JobOptions {
        kind: "test".into(),
        // Padded, as a hand-typed name may be: every event must still say node:mac.
        node: " mac ".into(),
        drive: "/".into(),
        ledger: "unused".into(),
        stall_after: None,
        passed_env: vec!["PATH".into()],
        argv: vec!["sh".into(), "-c".into(), script.into()],
    }
}

fn kinds(ledger: &SqliteLedger) -> Vec<String> {
    ledger
        .since(0, 100)
        .unwrap()
        .into_iter()
        .map(|(_, event)| event.kind)
        .collect()
}

#[test]
fn a_job_its_kinds_peak_has_no_room_for_never_starts() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let recorded = JobPeak {
        at_unix_ms: now_ms().unwrap(),
        kind: "test".into(),
        taken_gb: 96.0,
    };
    ledger.append(&recorded.to_event("mac").unwrap()).unwrap();
    let marker = std::env::temp_dir().join(format!("mf-job-refused-{}", std::process::id()));
    let options = options(&format!("touch '{}'", marker.display()));

    let code = run_job(
        &options,
        ScriptedFree(vec![100 << 10]),
        &mut ledger,
        Duration::ZERO,
    );

    assert_eq!(code.unwrap(), ExitCode::from(75));
    assert!(!marker.exists(), "the refused job ran");
    assert_eq!(kinds(&ledger), ["job.peak", "job.refused"]);
    let (_, refused) = ledger.since(1, 1).unwrap().remove(0);
    assert_eq!(
        (refused.actor.as_str(), refused.subject.as_str()),
        ("node:mac", "test")
    );
}

#[test]
fn a_job_that_ran_ends_with_its_code_and_its_peak_in_the_ledger() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    // 10506 MiB is 10.26 GB, so the peak shows its one decimal.
    let free = ScriptedFree(vec![100 << 10, (100 << 10) - 10506]);

    let code = run_job(&options("exit 3"), free, &mut ledger, Duration::ZERO);

    assert_eq!(code.unwrap(), ExitCode::from(3));
    assert_eq!(kinds(&ledger), ["job.peak"]);
    let peaks = read_back_peaks(&ledger, "mac").unwrap();
    assert_eq!(peaks.len(), 1);
    assert_eq!(peaks[0].kind, "test");
    assert!(
        (peaks[0].taken_gb - 10.3).abs() < 1e-9,
        "{}",
        peaks[0].taken_gb
    );
}

#[test]
fn only_this_nodes_peaks_are_read_back() {
    let mut ledger = SqliteLedger::in_memory().unwrap();
    for (node, kind, taken_gb) in [
        ("mac", "test", 16.2),
        ("pc", "test", 30.0),
        ("mac", "build", 2.0),
    ] {
        let peak = JobPeak {
            at_unix_ms: 5,
            kind: kind.into(),
            taken_gb,
        };
        ledger.append(&peak.to_event(node).unwrap()).unwrap();
    }
    ledger
        .append(&Event::new(6, "node:mac", REFUSED_KIND, "test", "no room").unwrap())
        .unwrap();
    let kinds_and_peaks: Vec<(String, f64)> = read_back_peaks(&ledger, "mac")
        .unwrap()
        .into_iter()
        .map(|peak| (peak.kind, peak.taken_gb))
        .collect();
    assert_eq!(
        kinds_and_peaks,
        vec![("test".into(), 16.2), ("build".into(), 2.0)]
    );
}

#[test]
fn the_exit_code_says_how_the_job_ended() {
    let codes = [
        (JobEnd::Exited { code: Some(3) }, ExitCode::from(3)),
        (JobEnd::Exited { code: Some(300) }, ExitCode::from(1)),
        (JobEnd::Exited { code: None }, ExitCode::from(125)),
        (JobEnd::Stopped, ExitCode::from(125)),
        (
            JobEnd::Stalled {
                quiet_for: Duration::from_secs(60),
            },
            ExitCode::from(124),
        ),
    ];
    for (end, code) in codes {
        assert_eq!(exit_code(&end), code, "{end:?}");
    }
}
