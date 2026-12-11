use super::*;

const HOUR: i64 = HOUR_MS;

fn book() -> FolderBook {
    FolderBook::new(CleanupRoots::new(vec!["/mnt/worktrees".into()]).unwrap())
}

fn leased(book: &mut FolderBook, path: &str, holder: &str, hours: u32, now_ms: i64) {
    let change = book.lease(path, holder, hours, "a test", now_ms).unwrap();
    book.apply(&change);
}

#[test]
fn a_lease_runs_its_hours_and_is_due_only_once_they_are_over() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 24, 0);
    assert_eq!(book.leases()[0].until_ms, 24 * HOUR);
    assert_eq!(book.due(24 * HOUR - 1), Vec::<&FolderLease>::new());
    assert_eq!(book.due(24 * HOUR)[0].path, "/mnt/worktrees/t1");
}

#[test]
fn a_renewal_moves_the_end_from_now_and_only_its_holder_may_renew() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 2, 0);
    let renewal = book.renew("/mnt/worktrees/t1", "seat-1", 2, HOUR).unwrap();
    book.apply(&renewal);
    assert_eq!(book.leases()[0].until_ms, 3 * HOUR);
    assert_eq!(book.due(2 * HOUR), Vec::<&FolderLease>::new());
    assert_eq!(
        book.renew("/mnt/worktrees/t1", "seat-2", 2, HOUR),
        Err(FolderError::HeldByOther {
            path: "/mnt/worktrees/t1".into(),
            holder: "seat-1".into()
        })
    );
    assert_eq!(
        book.renew("/mnt/worktrees/t9", "seat-1", 2, HOUR),
        Err(FolderError::NotLeased("/mnt/worktrees/t9".into()))
    );
}

#[test]
fn another_holder_gets_a_folder_only_after_its_lease_expired() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 1, 0);
    assert!(matches!(
        book.lease("/mnt/worktrees/t1", "seat-2", 1, "mine", HOUR - 1),
        Err(FolderError::HeldByOther { .. })
    ));
    leased(&mut book, "/mnt/worktrees/t1", "seat-2", 1, HOUR);
    assert_eq!(book.leases().len(), 1);
    assert_eq!(book.leases()[0].holder, "seat-2");
    // Its own holder may lease it again at any time.
    leased(&mut book, "/mnt/worktrees/t1", "seat-2", 5, HOUR);
    assert_eq!(book.leases()[0].until_ms, 6 * HOUR);
}

#[test]
fn a_deleted_folder_leaves_the_book() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 1, 0);
    leased(&mut book, "/mnt/worktrees/t2", "seat-1", 1, 0);
    book.apply(&FolderChange::Deleted {
        path: "/mnt/worktrees/t1".into(),
        bytes: 10,
    });
    let paths: Vec<&str> = book.leases().iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, ["/mnt/worktrees/t2"]);
}

#[test]
fn a_folder_outside_the_roots_a_bad_holder_or_bad_hours_get_no_lease() {
    let book = book();
    for (path, holder, hours) in [
        ("/mnt/source/t1", "seat-1", 1),
        ("/mnt/worktrees", "seat-1", 1),
        ("/mnt/worktrees/t1", "seat 1", 1),
        ("/mnt/worktrees/t1", "", 1),
        ("/mnt/worktrees/t1", "seat-1", 0),
        ("/mnt/worktrees/t1", "seat-1", LONGEST_LEASE_HOURS + 1),
    ] {
        assert!(
            book.lease(path, holder, hours, "x", 0).is_err(),
            "{path} {holder} {hours}"
        );
    }
    assert!(
        book.lease("/mnt/worktrees/t1", "node:mac", LONGEST_LEASE_HOURS, "x", 0)
            .is_ok()
    );
}

#[test]
fn a_lease_read_back_from_before_the_roots_shrank_is_never_due() {
    let mut book = book();
    book.apply(&FolderChange::Leased {
        path: "/mnt/old-root/t1".into(),
        holder: "seat-1".into(),
        until_ms: 0,
        why: "made when /mnt/old-root was a root".into(),
    });
    assert_eq!(book.due(HOUR), Vec::<&FolderLease>::new());
}

#[test]
fn an_expired_folder_with_a_live_one_inside_or_around_it_is_not_due() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 1, 0);
    leased(&mut book, "/mnt/worktrees/t1/sub", "seat-1", 24, 0);
    leased(&mut book, "/mnt/worktrees/t2", "seat-1", 24, 0);
    leased(&mut book, "/mnt/worktrees/t2/sub", "seat-1", 1, 0);
    leased(&mut book, "/mnt/worktrees/t3", "seat-1", 1, 0);
    let due: Vec<&str> = book.due(HOUR).iter().map(|l| l.path.as_str()).collect();
    assert_eq!(due, ["/mnt/worktrees/t3"]);
}

#[test]
fn another_holder_gets_no_folder_inside_or_above_a_live_lease() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1", "seat-1", 1, 0);
    for path in [
        "/mnt/worktrees/t1/sub",
        "/mnt/worktrees/t1",
        "/mnt/worktrees/t1/a/b",
    ] {
        assert!(
            matches!(
                book.lease(path, "seat-2", 24, "x", HOUR - 1),
                Err(FolderError::HeldByOther { .. })
            ),
            "{path}"
        );
    }
    // Once seat-1 expired, seat-2 takes a folder inside, and now no one else may take the one around it.
    leased(&mut book, "/mnt/worktrees/t1/sub", "seat-2", 24, HOUR);
    assert!(
        book.lease("/mnt/worktrees/t1", "seat-3", 1, "x", HOUR)
            .is_err()
    );
    assert!(
        book.lease("/mnt/worktrees/t1-other", "seat-3", 1, "x", HOUR)
            .is_ok()
    );
}

#[test]
fn one_folder_written_two_ways_is_one_lease() {
    let mut book = book();
    leased(&mut book, "/mnt/worktrees/t1/sub", "seat-2", 24, 0);
    for path in ["/mnt/worktrees/t1/sub/", "/mnt/worktrees//t1/sub"] {
        assert!(book.lease(path, "seat-3", 1, "x", 0).is_err(), "{path}");
        assert!(book.renew(path, "seat-2", 1, 0).is_ok(), "{path}");
    }
    leased(&mut book, "/mnt/worktrees//t1/sub/", "seat-2", 2, 0);
    book.apply(&FolderChange::Renewed {
        path: "/mnt/worktrees/t1//sub/".into(),
        until_ms: 9,
    });
    assert_eq!(
        book.leases(),
        [FolderLease {
            path: "/mnt/worktrees/t1/sub".into(),
            holder: "seat-2".into(),
            until_ms: 9
        }]
    );
}

#[test]
fn the_event_carries_the_folder_in_its_one_form() {
    let change = book()
        .lease("/mnt/worktrees//t9/", "seat-1", 1, "x", 0)
        .unwrap();
    assert_eq!(change.path(), "/mnt/worktrees/t9");
}
