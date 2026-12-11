use std::fs;
use std::path::PathBuf;

use super::*;

const HOUR: i64 = HOUR_MS;

/// A root and a folder outside it, both real, links resolved.
struct Scratch {
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let base =
            std::env::temp_dir().join(format!("mf-folder-cmd-{name}-{}", std::process::id()));
        fs::create_dir_all(base.join("root")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        let base = fs::canonicalize(base).unwrap();
        Self {
            root: base.join("root"),
            outside: base.join("outside"),
            base,
        }
    }

    fn options(&self, action: FolderAction) -> FolderOptions {
        FolderOptions {
            ledger: "unused".into(),
            roots: vec![self.root.clone()],
            action,
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn lease_of(path: &Path, hours: u32) -> FolderAction {
    FolderAction::Lease {
        path: path.to_path_buf(),
        holder: "seat-1".into(),
        hours,
        why: "a test".into(),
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
fn a_folder_leased_before_it_is_made_is_deleted_only_once_its_lease_is_over() {
    let scratch = Scratch::new("cycle");
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let tree = scratch.root.join("t1");
    let mut run = |action, now_ms| {
        run_folder(
            &scratch.options(action),
            &mut FsFolders,
            &mut ledger,
            now_ms,
        )
    };

    run(lease_of(&tree, 2), 0).unwrap();
    fs::create_dir_all(tree.join("target")).unwrap();
    fs::write(tree.join("target/blob"), [0_u8; 4096]).unwrap();
    assert_eq!(
        run(FolderAction::Clean { dry_run: false }, 2 * HOUR - 1).unwrap(),
        ""
    );
    assert!(tree.exists());
    let would = run(FolderAction::Clean { dry_run: true }, 2 * HOUR).unwrap();
    assert!(would.ends_with("would delete 0.0 GB\n"), "{would}");
    assert!(tree.exists());

    let said = run(FolderAction::Clean { dry_run: false }, 2 * HOUR).unwrap();

    assert_eq!(
        said,
        format!("folder.deleted {} bytes=4096\n", tree.display())
    );
    assert!(!tree.exists());
    assert_eq!(kinds(&ledger), ["folder.leased", "folder.deleted"]);
}

#[test]
fn a_path_that_leads_out_of_the_root_through_a_link_gets_no_lease() {
    let scratch = Scratch::new("escape");
    std::os::unix::fs::symlink(&scratch.outside, scratch.root.join("door")).unwrap();
    let mut ledger = SqliteLedger::in_memory().unwrap();

    for path in [scratch.root.join("door"), scratch.root.join("door/new")] {
        let refused = run_folder(
            &scratch.options(lease_of(&path, 1)),
            &mut FsFolders,
            &mut ledger,
            0,
        );
        assert!(refused.is_err(), "{}", path.display());
    }
    assert_eq!(kinds(&ledger), Vec::<String>::new());
}

#[test]
fn a_leased_folder_swapped_for_a_link_is_left_alone_and_a_gone_one_leaves_the_book() {
    let scratch = Scratch::new("swap");
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let swapped = scratch.root.join("swapped");
    let gone = scratch.root.join("gone");
    for path in [&swapped, &gone] {
        fs::create_dir_all(path).unwrap();
        run_folder(
            &scratch.options(lease_of(path, 1)),
            &mut FsFolders,
            &mut ledger,
            0,
        )
        .unwrap();
    }
    fs::remove_dir_all(&swapped).unwrap();
    fs::write(scratch.outside.join("keep"), "kept").unwrap();
    std::os::unix::fs::symlink(&scratch.outside, &swapped).unwrap();
    fs::remove_dir_all(&gone).unwrap();

    let said = run_folder(
        &scratch.options(FolderAction::Clean { dry_run: false }),
        &mut FsFolders,
        &mut ledger,
        HOUR,
    )
    .unwrap();

    assert!(
        said.contains(&format!("{}: now leads to", swapped.display())),
        "{said}"
    );
    assert!(
        said.contains(&format!("folder.deleted {} bytes=0", gone.display())),
        "{said}"
    );
    assert_eq!(
        fs::read_to_string(scratch.outside.join("keep")).unwrap(),
        "kept"
    );
    assert!(fs::symlink_metadata(&swapped).is_ok());
}

#[test]
fn show_says_what_is_held_and_what_is_due() {
    let scratch = Scratch::new("show");
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let mut run = |action, now_ms| {
        run_folder(
            &scratch.options(action),
            &mut FsFolders,
            &mut ledger,
            now_ms,
        )
    };
    run(lease_of(&scratch.root.join("old"), 1), 0).unwrap();
    run(lease_of(&scratch.root.join("new"), 5), 0).unwrap();

    let said = run(FolderAction::Show, HOUR + 1).unwrap();

    assert_eq!(
        said,
        format!(
            "{} held by seat-1: due for cleanup\n{} held by seat-1: 4 h left\n",
            scratch.root.join("old").display(),
            scratch.root.join("new").display()
        )
    );
}

#[test]
fn a_root_given_through_a_link_holds_the_folders_under_its_real_place() {
    let scratch = Scratch::new("linked-root");
    let linked_root = scratch.base.join("root-link");
    std::os::unix::fs::symlink(&scratch.root, &linked_root).unwrap();
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let options = FolderOptions {
        ledger: "unused".into(),
        roots: vec![linked_root.clone()],
        action: lease_of(&linked_root.join("t1"), 1),
    };

    let said = run_folder(&options, &mut FsFolders, &mut ledger, 0).unwrap();

    assert!(
        said.starts_with(&format!(
            "folder.leased {} ",
            scratch.root.join("t1").display()
        )),
        "{said}"
    );
}

#[test]
fn a_folder_leased_again_after_the_due_list_was_made_is_left_alone() {
    let scratch = Scratch::new("again");
    let mut ledger = SqliteLedger::in_memory().unwrap();
    let tree = scratch.root.join("t1");
    fs::create_dir_all(&tree).unwrap();
    run_folder(
        &scratch.options(lease_of(&tree, 1)),
        &mut FsFolders,
        &mut ledger,
        0,
    )
    .unwrap();
    // Another folder still due, so the check must be about this one.
    let other = scratch.root.join("t2");
    run_folder(
        &scratch.options(lease_of(&other, 1)),
        &mut FsFolders,
        &mut ledger,
        0,
    )
    .unwrap();
    let roots = CleanupRoots::new(vec![scratch.root.clone()]).unwrap();
    // Due at this hour; a seat takes it again before the delete gets its lock.
    run_folder(
        &scratch.options(lease_of(&tree, 1)),
        &mut FsFolders,
        &mut ledger,
        HOUR,
    )
    .unwrap();

    let said = clean_one(
        &mut FsFolders,
        &mut ledger,
        &roots,
        &tree.display().to_string(),
        HOUR,
        false,
    )
    .unwrap();

    assert_eq!(
        said,
        format!("{}: leased again, left alone\n", tree.display())
    );
    assert!(tree.exists());
}

#[path = "folder_stuck_tests.rs"]
mod stuck;
