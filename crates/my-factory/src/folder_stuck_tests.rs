use std::io;

use super::*;

/// Every folder is there, but nothing can be deleted.
struct StuckDisk;

impl FolderDisk for StuckDisk {
    type Error = io::Error;

    fn resolve(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        Ok(Some(path.to_path_buf()))
    }

    fn size_bytes(&self, _: &Path) -> io::Result<u64> {
        Ok(1)
    }

    fn remove(&mut self, _: &Path) -> io::Result<()> {
        Err(io::Error::other("busy"))
    }
}

#[test]
fn a_folder_that_could_not_be_deleted_keeps_its_lease() {
    let options = |action| FolderOptions {
        ledger: "unused".into(),
        roots: vec!["/mnt/root".into()],
        action,
    };
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let lease = FolderAction::Lease {
        path: "/mnt/root/t1".into(),
        holder: "seat-1".into(),
        hours: 1,
        why: "a test".into(),
    };
    run_folder(&options(lease), &mut StuckDisk, &mut ledger, 0).unwrap();

    let clean = run_folder(
        &options(FolderAction::Clean { dry_run: false }),
        &mut StuckDisk,
        &mut ledger,
        HOUR,
    );

    assert!(clean.is_err());
    assert_eq!(kinds(&ledger), ["folder.leased"]);
}

/// Only the folder named stuck can not be deleted.
struct OneStuckDisk;

impl FolderDisk for OneStuckDisk {
    type Error = io::Error;

    fn resolve(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        Ok(Some(path.to_path_buf()))
    }

    fn size_bytes(&self, _: &Path) -> io::Result<u64> {
        Ok(7)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        if path.ends_with("stuck") {
            Err(io::Error::other("busy"))
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_folder_that_could_not_be_deleted_does_not_stop_the_ones_after_it() {
    let options = |action| FolderOptions {
        ledger: "unused".into(),
        roots: vec!["/mnt/root".into()],
        action,
    };
    let mut ledger = SqliteLedger::in_memory().unwrap();
    for path in ["/mnt/root/stuck", "/mnt/root/t2"] {
        let lease = FolderAction::Lease {
            path: path.into(),
            holder: "seat-1".into(),
            hours: 1,
            why: "a test".into(),
        };
        run_folder(&options(lease), &mut OneStuckDisk, &mut ledger, 0).unwrap();
    }

    let clean = run_folder(
        &options(FolderAction::Clean { dry_run: false }),
        &mut OneStuckDisk,
        &mut ledger,
        HOUR,
    );

    let said = format!("{:#}", clean.unwrap_err());
    assert!(
        said.contains("/mnt/root/stuck: not deleted: busy"),
        "{said}"
    );
    assert!(
        said.contains("folder.deleted /mnt/root/t2 bytes=7"),
        "{said}"
    );
    assert!(said.ends_with("1 folder(s) not deleted"), "{said}");
    let events: Vec<(String, String)> = ledger
        .since(0, 10)
        .unwrap()
        .into_iter()
        .map(|(_, event)| (event.kind, event.subject))
        .collect();
    assert_eq!(
        events[2..],
        [("folder.deleted".to_owned(), "/mnt/root/t2".to_owned())]
    );
}
