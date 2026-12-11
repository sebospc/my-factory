use std::io;

use my_factory_core::doctor::{RESTART_FAILED_KIND, RESTARTED_KIND};

use super::*;

/// Restarts every unit but "broken.service", and keeps the order it was asked in.
#[derive(Default)]
struct FakeServices(Vec<String>);

impl ServiceManager for FakeServices {
    type Error = io::Error;

    fn restart(&mut self, unit: &str) -> io::Result<()> {
        self.0.push(unit.to_owned());
        if unit == "broken.service" {
            return Err(io::Error::other("Unit broken.service not found."));
        }
        Ok(())
    }
}

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

#[test]
fn only_a_quiet_component_is_restarted_and_each_restart_is_written() {
    let folder = std::env::temp_dir().join(format!("mf-doctor-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let beat = |name: &str, ms: &str| {
        let path = folder.join(name);
        std::fs::write(&path, ms).unwrap();
        path
    };
    let watched = [
        ("fresh", beat("fresh", "90000\n"), "fresh.service"),
        ("old", beat("old", "1000"), "old.service"),
        ("garbled", beat("garbled", "soon"), "garbled.service"),
        ("missing", folder.join("never-written"), "broken.service"),
    ]
    .map(|(name, heartbeat, unit)| Watched {
        name: name.into(),
        heartbeat,
        unit: unit.into(),
    });
    let mut patrol = Patrol::new(60_000);
    let mut services = FakeServices::default();
    let mut ledger = SqliteLedger::in_memory().unwrap();

    round(&mut patrol, &watched, &mut services, &mut ledger, 100_000).unwrap();
    round(&mut patrol, &watched, &mut services, &mut ledger, 130_000).unwrap();
    let _ = std::fs::remove_dir_all(&folder);

    assert_eq!(
        services.0,
        ["old.service", "garbled.service", "broken.service"]
    );
    let written: Vec<(String, String, String)> = ledger
        .since(0, 100)
        .unwrap()
        .into_iter()
        .map(|(_, event)| (event.kind, event.subject, event.reason))
        .collect();
    let expected = [
        (RESTARTED_KIND, "old", "heartbeat 99 s old"),
        (RESTARTED_KIND, "garbled", "no heartbeat"),
        (
            RESTART_FAILED_KIND,
            "missing",
            "no heartbeat; restart failed: Unit broken.service not found.",
        ),
    ]
    .map(|(kind, subject, reason)| (kind.into(), subject.into(), reason.into()));
    assert_eq!(written, expected);
}

#[test]
fn the_command_line_keeps_each_watch_and_a_path_may_hold_equals() {
    let options = parse(&words(
        "--ledger l.sqlite --watch watch=/run/a=b/beat=node-watch.service --watch w2=/b=w2 --quiet-secs 90",
    ))
    .unwrap();
    assert_eq!(
        options.watched[0],
        Watched {
            name: "watch".into(),
            heartbeat: "/run/a=b/beat".into(),
            unit: "node-watch.service".into(),
        }
    );
    assert_eq!(options.watched.len(), 2);
    assert_eq!((options.quiet_secs, options.every_secs), (90, 30));
    assert_eq!(options.ledger, PathBuf::from("l.sqlite"));
}

#[test]
fn a_bad_watch_a_missing_ledger_or_a_bad_time_is_refused() {
    for line in [
        "--ledger l",
        "--watch a=/b=c",
        "--ledger l --watch a",
        "--ledger l --watch a=/b",
        "--ledger l --watch =/b=c",
        "--ledger l --watch a==c",
        "--ledger l --watch a=/b=",
        "--ledger l --watch a=/b=c --quiet-secs 0",
        "--ledger l --watch a=/b=c --every-secs 3601",
        "--ledger l --watch a=/b=c --color red",
        "--ledger l --watch",
    ] {
        assert!(parse(&words(line)).is_err(), "{line}");
    }
}
