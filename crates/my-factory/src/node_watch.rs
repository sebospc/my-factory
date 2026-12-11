//! `my-factory node watch`: probes this machine on a beat and writes what changed to the Ledger. Runs under systemd
//! or launchd, which restart it when it exits.
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use my_factory_core::machine::{Floors, RoomWatch};
use my_factory_core::{EventLog, MachineProbe};
use my_factory_ledger_sqlite::SqliteLedger;
use my_factory_machine_sysinfo::SysinfoProbe;

use crate::node_options::NodeOptions;

/// Returns only on an error: a Ledger that refuses a write ends the watch, so its supervisor restarts it.
pub fn run(node: &str, ledger_path: &Path, options: &NodeOptions) -> Result<()> {
    let mut ledger = SqliteLedger::open(ledger_path)?;
    let mut probe = SysinfoProbe::new()?;
    let mut watch = RoomWatch::new(node, options.reading_every_ms)?;
    loop {
        let now_ms = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
        tick(&mut probe, &options.floors, &mut watch, &mut ledger, now_ms)?;
        std::thread::sleep(Duration::from_secs(options.probe_every_secs));
    }
}

fn tick<P: MachineProbe, L: EventLog>(
    probe: &mut P,
    floors: &Floors,
    watch: &mut RoomWatch,
    ledger: &mut L,
    now_ms: i64,
) -> Result<()>
where
    P::Error: Send + Sync + 'static,
    L::Error: Send + Sync + 'static,
{
    let paths: Vec<&str> = floors
        .drives
        .iter()
        .map(|floor| floor.path.as_str())
        .collect();
    let events = match probe.read(&paths) {
        Ok(reading) => watch.observe(now_ms, &reading, &floors.assess(&reading))?,
        Err(failure) => watch.unread(now_ms, &failure.to_string())?,
    };
    for event in &events {
        ledger.append(event)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use my_factory_core::machine::{
        DriveFloor, DriveReading, MachineReading, READING_KIND, VERDICT_KIND,
    };

    #[derive(Debug, thiserror::Error)]
    #[error("the probe broke")]
    struct Broke;

    /// Gives the free GB of "/" from a script; None is a failed read.
    struct ScriptedProbe(Vec<Option<u64>>);

    impl MachineProbe for ScriptedProbe {
        type Error = Broke;

        fn read(&mut self, _paths: &[&str]) -> Result<MachineReading, Broke> {
            let free_gb = self.0.remove(0).ok_or(Broke)?;
            Ok(MachineReading {
                drives: vec![DriveReading {
                    path: "/".into(),
                    free_bytes: free_gb << 30,
                    total_bytes: 500 << 30,
                }],
                memory_available_bytes: 8 << 30,
                swap_used_bytes: 0,
                swap_total_bytes: 0,
                load_one_minute: 0.0,
            })
        }
    }

    #[test]
    fn each_beat_writes_only_what_changed_and_a_failed_read_is_kept() {
        let floors = Floors::new(
            vec![DriveFloor {
                path: "/".into(),
                start_free_gb: 40.0,
                stop_free_gb: 20.0,
            }],
            4.0,
        )
        .unwrap();
        let mut probe = ScriptedProbe(vec![Some(100), Some(99), Some(30), None, Some(10)]);
        let mut watch = RoomWatch::new("mac", 3_600_000).unwrap();
        let mut ledger = SqliteLedger::in_memory().unwrap();
        for beat in 0..5 {
            tick(&mut probe, &floors, &mut watch, &mut ledger, beat * 15_000).unwrap();
        }
        let written: Vec<(String, String)> = ledger
            .since(0, 100)
            .unwrap()
            .into_iter()
            .map(|(_, event)| (event.kind, event.subject))
            .collect();
        let expected = [
            (VERDICT_KIND, "room"),
            (READING_KIND, "room"),
            (VERDICT_KIND, "no-heavy-start"),
            (VERDICT_KIND, "unread"),
            (VERDICT_KIND, "clean-and-drain"),
        ]
        .map(|(kind, subject)| (kind.to_owned(), subject.to_owned()));
        assert_eq!(written, expected);
    }
}
