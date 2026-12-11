use proptest::prelude::*;

use crate::slots::{SlotChange, SlotCommand, SlotError, SlotKeeper, Unit};

const MIN: i64 = 60_000;

fn team_units() -> Vec<Unit> {
    vec![
        Unit::new("heavy", &[]),
        Unit::new("gpu", &[]),
        Unit::new("phone-android", &["phone", "android"]),
        Unit::new("phone-ios", &["phone", "ios"]),
    ]
}

fn ask(holder: &str, wants: &[&str], priority: i32, minutes: u32) -> SlotCommand {
    SlotCommand::Request {
        holder: holder.into(),
        wants: wants.iter().map(|&w| w.to_owned()).collect(),
        priority,
        minutes,
        why: "test".into(),
    }
}

/// Records each command's changes, as the binary does, and gives back who was granted.
fn run(keeper: &mut SlotKeeper, command: SlotCommand, now: i64) -> Result<Vec<String>, SlotError> {
    let changes = keeper.handle(command, now)?;
    for change in &changes {
        keeper.apply(now, change);
    }
    Ok(changes
        .iter()
        .filter(|change| matches!(change, SlotChange::Granted { .. }))
        .map(|change| change.holder().to_owned())
        .collect())
}

fn holders(keeper: &SlotKeeper) -> Vec<&str> {
    keeper
        .leases()
        .iter()
        .map(|lease| lease.holder.as_str())
        .collect()
}

#[test]
fn a_free_slot_is_granted_and_the_next_asker_waits_until_it_is_freed() {
    let mut keeper = SlotKeeper::new(team_units());
    assert_eq!(
        vec!["a"],
        run(&mut keeper, ask("a", &["heavy"], 0, 15), 0).unwrap()
    );
    assert_eq!(
        Vec::<String>::new(),
        run(&mut keeper, ask("b", &["heavy"], 0, 15), 1).unwrap()
    );
    assert_eq!(
        vec!["b"],
        run(&mut keeper, SlotCommand::Free { holder: "a".into() }, 2).unwrap()
    );
    assert_eq!(vec!["b"], holders(&keeper));
}

#[test]
fn a_request_for_two_slots_holds_nothing_while_it_waits_and_is_not_starved() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("emulator", &["gpu"], 0, 30), 0).unwrap();
    assert_eq!(
        Vec::<String>::new(),
        run(&mut keeper, ask("both", &["heavy", "gpu"], 0, 15), 1).unwrap()
    );
    assert_eq!(
        vec!["emulator"],
        holders(&keeper),
        "heavy stays free, not half-held"
    );
    assert_eq!(
        Vec::<String>::new(),
        run(&mut keeper, ask("build", &["heavy"], 0, 15), 2).unwrap(),
        "a later heavy-only request does not jump the one waiting for heavy and gpu"
    );
    assert_eq!(
        vec!["both"],
        run(
            &mut keeper,
            SlotCommand::Free {
                holder: "emulator".into()
            },
            3
        )
        .unwrap()
    );
    let still_waiting: Vec<&str> = keeper
        .waiting(3)
        .iter()
        .map(|waiter| waiter.holder.as_str())
        .collect();
    assert_eq!(vec!["build"], still_waiting);
}

#[test]
fn a_holder_that_dies_loses_its_lease_when_it_ends_and_the_next_waiter_gets_it() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("killed", &["heavy"], 0, 10), 0).unwrap();
    run(&mut keeper, ask("next", &["heavy"], 0, 10), MIN).unwrap();
    assert_eq!(
        Vec::<String>::new(),
        run(&mut keeper, SlotCommand::Settle, 10 * MIN - 1).unwrap(),
        "not before its end"
    );
    assert_eq!(
        vec!["next"],
        run(&mut keeper, SlotCommand::Settle, 10 * MIN).unwrap()
    );
    assert_eq!(
        Err(SlotError::NotHolding("killed".into())),
        run(
            &mut keeper,
            SlotCommand::Renew {
                holder: "killed".into(),
                minutes: 10
            },
            10 * MIN + 1
        )
    );
}

#[test]
fn a_renewal_moves_the_end_of_the_lease() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("a", &["gpu"], 0, 10), 0).unwrap();
    run(
        &mut keeper,
        SlotCommand::Renew {
            holder: "a".into(),
            minutes: 10,
        },
        9 * MIN,
    )
    .unwrap();
    run(&mut keeper, SlotCommand::Settle, 18 * MIN).unwrap();
    assert_eq!(vec!["a"], holders(&keeper));
    assert_eq!(19 * MIN, keeper.leases()[0].until_ms);
}

#[test]
fn equal_priority_is_served_in_asking_order_and_a_long_wait_climbs() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("holder", &["heavy"], 0, 60), 0).unwrap();
    run(&mut keeper, ask("first", &["heavy"], 0, 5), 1).unwrap();
    run(&mut keeper, ask("second", &["heavy"], 0, 5), 2).unwrap();
    run(&mut keeper, ask("urgent", &["heavy"], 1, 60), 3).unwrap();
    let order = |keeper: &SlotKeeper, now| -> Vec<String> {
        keeper
            .waiting(now)
            .iter()
            .map(|waiter| waiter.holder.clone())
            .collect()
    };
    assert_eq!(vec!["urgent", "first", "second"], order(&keeper, 4));
    assert_eq!(
        vec!["urgent", "first", "second"],
        order(&keeper, 5 * MIN + 2),
        "one wait of the asked time is not yet a level"
    );
    // first and second have waited twice their 5 minutes: one level up each, level with urgent (which asked for
    // 60), so asking order decides again.
    assert_eq!(
        vec!["first", "second", "urgent"],
        order(&keeper, 10 * MIN + 2)
    );
}

#[test]
fn a_label_is_served_by_any_unit_that_carries_it() {
    let mut keeper = SlotKeeper::new(team_units());
    assert_eq!(
        vec!["a"],
        run(&mut keeper, ask("a", &["phone"], 0, 5), 0).unwrap()
    );
    assert_eq!(
        vec!["b"],
        run(&mut keeper, ask("b", &["phone"], 0, 5), 0).unwrap()
    );
    assert_eq!(
        Vec::<String>::new(),
        run(&mut keeper, ask("c", &["ios"], 0, 5), 0).unwrap()
    );
    let units: Vec<&str> = keeper
        .leases()
        .iter()
        .map(|lease| lease.units[0].as_str())
        .collect();
    assert_eq!(vec!["phone-android", "phone-ios"], units);
}

#[test]
fn bad_requests_are_refused() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("a", &["heavy"], 0, 5), 0).unwrap();
    run(&mut keeper, ask("w", &["heavy"], 0, 5), 0).unwrap();
    for (command, refused) in [
        (ask("a", &["gpu"], 0, 5), SlotError::AlreadyIn("a".into())),
        (ask("w", &["gpu"], 0, 5), SlotError::AlreadyIn("w".into())),
        (
            ask("b", &["fpga"], 0, 5),
            SlotError::UnknownLabel("fpga".into()),
        ),
        (ask("b c", &["gpu"], 0, 5), SlotError::BadName("b c".into())),
        (
            ask("b", &["gpu,heavy"], 0, 5),
            SlotError::BadName("gpu,heavy".into()),
        ),
        (ask("b", &["gpu"], 0, 0), SlotError::NoMinutes),
        (
            ask("b", &[], 0, 5),
            SlotError::TooMany { asked: 0, units: 4 },
        ),
        (
            ask("b", &["phone"; 5], 0, 5),
            SlotError::TooMany { asked: 5, units: 4 },
        ),
        (
            SlotCommand::Free {
                holder: "nobody".into(),
            },
            SlotError::NotKnown("nobody".into()),
        ),
        (
            SlotCommand::Renew {
                holder: "a".into(),
                minutes: 0,
            },
            SlotError::NoMinutes,
        ),
    ] {
        assert_eq!(Err(refused), keeper.handle(command, 1));
    }
}

#[test]
fn freeing_a_wait_withdraws_it() {
    let mut keeper = SlotKeeper::new(team_units());
    run(&mut keeper, ask("a", &["heavy"], 0, 5), 0).unwrap();
    run(&mut keeper, ask("b", &["heavy"], 0, 5), 0).unwrap();
    let changes = keeper
        .handle(SlotCommand::Free { holder: "b".into() }, 1)
        .unwrap();
    assert_eq!(vec![SlotChange::Withdrawn { holder: "b".into() }], changes);
}

#[derive(Debug, Clone)]
enum Step {
    Ask(usize, Vec<usize>, u32),
    Renew(usize),
    Free(usize),
    Wait(i64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (0..6usize, prop::collection::vec(0..5usize, 1..3), 1..30u32)
            .prop_map(|(h, w, m)| Step::Ask(h, w, m)),
        (0..6usize).prop_map(Step::Renew),
        (0..6usize).prop_map(Step::Free),
        (0..40 * MIN).prop_map(Step::Wait),
    ]
}

proptest! {
    /// Whatever seats do and however time passes: a unit has at most one holder, nobody both holds and waits, a
    /// waiter holds nothing, and replaying the recorded changes gives the same state.
    #[test]
    fn grants_never_overlap_and_replay_rebuilds_the_same_state(steps in prop::collection::vec(step(), 1..60)) {
        let labels = ["heavy", "gpu", "phone", "ios", "android"];
        let mut keeper = SlotKeeper::new(team_units());
        let mut recorded: Vec<(i64, SlotChange)> = Vec::new();
        let mut now = 0;
        for step in steps {
            let command = match step {
                Step::Ask(h, wants, minutes) => ask(&format!("s{h}"), &wants.iter().map(|&w| labels[w]).collect::<Vec<_>>(), 0, minutes),
                Step::Renew(h) => SlotCommand::Renew { holder: format!("s{h}"), minutes: 10 },
                Step::Free(h) => SlotCommand::Free { holder: format!("s{h}") },
                Step::Wait(ms) => { now += ms; SlotCommand::Settle }
            };
            if let Ok(changes) = keeper.handle(command, now) {
                for change in changes {
                    keeper.apply(now, &change);
                    recorded.push((now, change));
                }
            }
            let held: Vec<&String> = keeper.leases().iter().flat_map(|lease| &lease.units).collect();
            let distinct: std::collections::HashSet<_> = held.iter().collect();
            prop_assert_eq!(held.len(), distinct.len(), "a unit with two holders");
            for waiter in keeper.waiting(now) {
                prop_assert!(!holders(&keeper).contains(&waiter.holder.as_str()), "{} holds and waits", waiter.holder);
            }
        }
        let mut replayed = SlotKeeper::new(team_units());
        for (at, change) in &recorded {
            replayed.apply(*at, change);
        }
        prop_assert_eq!(keeper.leases(), replayed.leases());
        prop_assert_eq!(keeper.waiting(now), replayed.waiting(now));
    }
}
