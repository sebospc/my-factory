//! `my-factory node watch`: probes this machine on a beat and writes what changed to the Ledger. Runs under systemd
//! or launchd, which restart it when it exits.
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use my_factory_core::folders::CleanupRoots;
use my_factory_core::machine::{Floors, RoomWatch, Verdict};
use my_factory_core::{EventLog, FolderDisk, MachineProbe};
use my_factory_folder_fs::FsFolders;
use my_factory_ledger_sqlite::SqliteLedger;
use my_factory_machine_sysinfo::SysinfoProbe;

use crate::folder_command;
use crate::node_options::NodeOptions;

/// Returns only on an error: a Ledger that refuses a write ends the watch, so its supervisor restarts it.
pub fn run(node: &str, ledger_path: &Path, options: &NodeOptions) -> Result<()> {
    let mut ledger = SqliteLedger::open(ledger_path)?;
    let mut probe = SysinfoProbe::new()?;
    let mut watch = RoomWatch::new(node, options.reading_every_ms)?;
    let mut disk = FsFolders;
    // Resolved once: a missing root ends the watch at its start, not at the first stop floor.
    let roots = if options.clean_roots.is_empty() {
        None
    } else {
        Some(folder_command::cleanup_roots(&disk, &options.clean_roots)?)
    };
    loop {
        let now_ms = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
        let cleanup = roots.as_ref().map(|roots| (&mut disk, roots));
        // shortcut: a folder that can not be deleted is said again on every beat under the stop floor.
        eprint!(
            "{}",
            tick(
                &mut probe,
                &options.floors,
                &mut watch,
                &mut ledger,
                cleanup,
                now_ms
            )?
        );
        if let Some(heartbeat) = &options.heartbeat {
            // The time of the write, not of the beat's start: a long cleanup would otherwise leave it already old.
            let beat_ms = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
            beat(heartbeat, beat_ms)?;
        }
        std::thread::sleep(Duration::from_secs(options.probe_every_secs));
    }
}

/// Written whole and then moved in place: a doctor reading a half-written file would see no heartbeat and restart
/// a watch that is fine.
fn beat(heartbeat: &Path, now_ms: i64) -> Result<()> {
    let mut written = heartbeat.as_os_str().to_owned();
    written.push(".new");
    std::fs::write(&written, now_ms.to_string())?;
    std::fs::rename(&written, heartbeat)?;
    Ok(())
}

/// Gives what the cleanup said, if it ran. A cleanup that fails does not end the watch: the folders left are tried
/// again on the next beat, and the verdict still reaches the Ledger. A Ledger that refuses inside the cleanup is only
/// said too; the watch ends at its next own write, the reading at most one reading beat later.
fn tick<P: MachineProbe, L: EventLog, D: FolderDisk>(
    probe: &mut P,
    floors: &Floors,
    watch: &mut RoomWatch,
    ledger: &mut L,
    cleanup: Option<(&mut D, &CleanupRoots)>,
    now_ms: i64,
) -> Result<String>
where
    P::Error: Send + Sync + 'static,
    L::Error: Send + Sync + 'static,
    D::Error: Send + Sync + 'static,
{
    let paths: Vec<&str> = floors
        .drives
        .iter()
        .map(|floor| floor.path.as_str())
        .collect();
    let (events, verdict) = match probe.read(&paths) {
        Ok(reading) => {
            let room = floors.assess(&reading);
            (watch.observe(now_ms, &reading, &room)?, Some(room.verdict))
        }
        Err(failure) => (watch.unread(now_ms, &failure.to_string())?, None),
    };
    for event in &events {
        ledger.append(event)?;
    }
    match cleanup {
        Some((disk, roots)) if verdict == Some(Verdict::CleanAndDrain) => {
            Ok(folder_command::clean(disk, ledger, roots, now_ms, false)
                .unwrap_or_else(|error| format!("{error:#}\n")))
        }
        _ => Ok(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use my_factory_core::folders::FolderChange;
    use my_factory_core::machine::{
        DriveFloor, DriveReading, MachineReading, READING_KIND, VERDICT_KIND,
    };

    const NO_CLEANUP: Option<(&mut FsFolders, &CleanupRoots)> = None;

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

    fn floors_40_20() -> Floors {
        Floors::new(
            vec![DriveFloor {
                path: "/".into(),
                start_free_gb: 40.0,
                stop_free_gb: 20.0,
            }],
            4.0,
        )
        .unwrap()
    }

    #[test]
    fn each_beat_writes_only_what_changed_and_a_failed_read_is_kept() {
        let floors = floors_40_20();
        let mut probe = ScriptedProbe(vec![Some(100), Some(99), Some(30), None, Some(10)]);
        let mut watch = RoomWatch::new("mac", 3_600_000).unwrap();
        let mut ledger = SqliteLedger::in_memory().unwrap();
        for beat in 0..5 {
            tick(
                &mut probe,
                &floors,
                &mut watch,
                &mut ledger,
                NO_CLEANUP,
                beat * 15_000,
            )
            .unwrap();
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

    #[test]
    fn only_a_beat_under_the_stop_floor_deletes_the_expired_folders() {
        let base = std::env::temp_dir().join(format!("mf-node-watch-{}", std::process::id()));
        let expired = base.join("root/old");
        std::fs::create_dir_all(&expired).unwrap();
        let mut disk = FsFolders;
        let roots = folder_command::cleanup_roots(&disk, &[base.join("root")]).unwrap();
        let expired = std::fs::canonicalize(expired)
            .unwrap()
            .display()
            .to_string();
        let mut ledger = SqliteLedger::in_memory().unwrap();
        let leased = FolderChange::Leased {
            path: expired.clone(),
            holder: "seat-1".into(),
            until_ms: 1,
            why: "build".into(),
        };
        ledger.append(&leased.to_event(0).unwrap()).unwrap();
        let mut probe = ScriptedProbe(vec![Some(30), None, Some(10)]);
        let mut watch = RoomWatch::new("mac", 3_600_000).unwrap();
        let floors = floors_40_20();

        let mut said = Vec::new();
        for beat in 1..=3 {
            let cleanup = Some((&mut disk, &roots));
            said.push(tick(&mut probe, &floors, &mut watch, &mut ledger, cleanup, beat).unwrap());
        }
        let left_on_disk = std::fs::exists(&expired).unwrap();
        let _ = std::fs::remove_dir_all(&base);

        assert_eq!(said[..2], ["", ""]);
        assert_eq!(said[2], format!("folder.deleted {expired} bytes=0\n"));
        assert!(!left_on_disk);
        let last = ledger.since(0, 100).unwrap().pop().unwrap().1;
        assert_eq!(
            (last.kind.as_str(), last.subject),
            ("folder.deleted", expired)
        );
    }

    /// Every folder is there, but nothing can be deleted.
    struct StuckDisk;

    impl FolderDisk for StuckDisk {
        type Error = std::io::Error;

        fn resolve(&self, path: &Path) -> std::io::Result<Option<std::path::PathBuf>> {
            Ok(Some(path.to_path_buf()))
        }

        fn size_bytes(&self, _: &Path) -> std::io::Result<u64> {
            Ok(1)
        }

        fn remove(&mut self, _: &Path) -> std::io::Result<()> {
            Err(std::io::Error::other("busy"))
        }
    }

    #[test]
    fn a_folder_that_can_not_be_deleted_is_said_and_the_watch_goes_on() {
        let roots = CleanupRoots::new(vec!["/mnt/root".into()]).unwrap();
        let mut ledger = SqliteLedger::in_memory().unwrap();
        let leased = FolderChange::Leased {
            path: "/mnt/root/t1".into(),
            holder: "seat-1".into(),
            until_ms: 1,
            why: "build".into(),
        };
        ledger.append(&leased.to_event(0).unwrap()).unwrap();
        let mut probe = ScriptedProbe(vec![Some(10)]);
        let mut watch = RoomWatch::new("mac", 3_600_000).unwrap();

        let said = tick(
            &mut probe,
            &floors_40_20(),
            &mut watch,
            &mut ledger,
            Some((&mut StuckDisk, &roots)),
            2,
        )
        .unwrap();

        assert!(said.starts_with("/mnt/root/t1: not deleted: "), "{said}");
        let kinds: Vec<(String, String)> = ledger
            .since(0, 100)
            .unwrap()
            .into_iter()
            .map(|(_, event)| (event.kind, event.subject))
            .collect();
        assert_eq!(
            kinds[1],
            (VERDICT_KIND.to_owned(), "clean-and-drain".to_owned())
        );
    }

    #[test]
    fn a_heartbeat_holds_the_beat_time_and_leaves_no_half_file() {
        let folder = std::env::temp_dir().join(format!("mf-node-beat-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let heartbeat = folder.join("watch.beat");
        beat(&heartbeat, 5).unwrap();
        beat(&heartbeat, 1_765_400_000_000).unwrap();
        let said = std::fs::read_to_string(&heartbeat).unwrap();
        let files = std::fs::read_dir(&folder).unwrap().count();
        let _ = std::fs::remove_dir_all(&folder);
        assert_eq!((said.as_str(), files), ("1765400000000", 1));
    }
}
