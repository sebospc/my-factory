use std::convert::Infallible;

use my_factory_core::machine::{DriveReading, MachineReading};

use super::*;
use crate::memory_cap::MemoryCap;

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
        memory_cap: None,
        memory_floor_gb: None,
        disk_floor_gb: None,
        phases: Vec::new(),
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

#[test]
fn a_job_starts_at_its_memory_floor_and_not_under_it() {
    // The fake reads 8 GB of memory free.
    for (floor_gb, code, kinds_after) in [(9, 75, vec!["job.refused"]), (8, 0, vec!["job.peak"])] {
        let mut ledger = SqliteLedger::in_memory().unwrap();
        let options = JobOptions {
            memory_floor_gb: Some(floor_gb),
            ..options("exit 0")
        };
        let ran = run_job(
            &options,
            ScriptedFree(vec![100 << 10]),
            &mut ledger,
            Duration::ZERO,
        );
        assert_eq!(ran.unwrap(), ExitCode::from(code), "floor {floor_gb}");
        assert_eq!(kinds(&ledger), kinds_after, "floor {floor_gb}");
    }
}

#[test]
fn a_job_starts_at_its_disk_floor_and_not_under_it() {
    // The fake reads 30 GB free, above the 5 GB the peak rule leaves.
    for (floor_gb, code, kinds_after) in [(31, 75, vec!["job.refused"]), (30, 0, vec!["job.peak"])]
    {
        let mut ledger = SqliteLedger::in_memory().unwrap();
        let options = JobOptions {
            disk_floor_gb: Some(floor_gb),
            ..options("exit 0")
        };
        let ran = run_job(
            &options,
            ScriptedFree(vec![30 << 10]),
            &mut ledger,
            Duration::ZERO,
        );
        assert_eq!(ran.unwrap(), ExitCode::from(code), "floor {floor_gb}");
        assert_eq!(kinds(&ledger), kinds_after, "floor {floor_gb}");
    }
}

#[test]
fn a_capped_job_runs_in_a_scope_that_can_reach_the_user_manager_and_uncapped_without_systemd() {
    let cap = MemoryCap {
        memory_max_gb: 8,
        swap_max_gb: 0,
    };
    let capped = || JobOptions {
        memory_cap: Some(cap),
        ..options("exit 0")
    };
    let dir = std::env::temp_dir().join(format!("mf-job-scope-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("systemd-run"), "").unwrap();

    let in_scope = within_memory_cap(capped(), Some(dir.as_os_str()));
    assert_eq!(in_scope.argv, cap.scoped(&capped().argv));
    assert!(
        in_scope
            .passed_env
            .iter()
            .any(|name| name == USER_BUS_VARIABLE)
    );

    let no_systemd = within_memory_cap(capped(), Some(std::ffi::OsStr::new("/mnt/no/such/dir")));
    assert_eq!(no_systemd.argv, capped().argv);
    assert_eq!(no_systemd.passed_env, capped().passed_env);

    let uncapped = within_memory_cap(options("exit 0"), Some(dir.as_os_str()));
    assert_eq!(uncapped.argv, options("exit 0").argv);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[path = "job_phases_tests.rs"]
mod phases;
