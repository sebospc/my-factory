//! `my-factory slot`: the Slot keeper on a Ledger file. Each call reads the slot events, decides and records its
//! changes inside one write transaction, so two seats asking at once are served one after the other.
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context, Result, bail};
use my_factory_core::EventLog;
use my_factory_core::slots::{SlotChange, SlotCommand, SlotKeeper, Unit};
use my_factory_ledger_sqlite::SqliteLedger;

use crate::factory_command::now_unix_ms;

pub const USAGE: &str =
    "  my-factory slot request <ledger file> <seat> <label,label...> <minutes> <priority> <why>
  my-factory slot renew <ledger file> <seat> <minutes>
  my-factory slot free <ledger file> <seat>
  my-factory slot show <ledger file>";

// ponytail: the plan's table (section 6) as code; it becomes Ledger events when the Balancer moves heavy to 2.
fn team_units() -> Vec<Unit> {
    vec![
        Unit::new("heavy", &[]),
        Unit::new("gpu", &[]),
        Unit::new("mac", &[]),
        Unit::new("phone-android", &["phone", "android"]),
        Unit::new("phone-ios", &["phone", "ios"]),
    ]
}

pub fn run(words: &[&str]) -> Result<String> {
    let (path, command) = match words {
        ["request", path, holder, wants, minutes, priority, why @ ..] if !why.is_empty() => (
            path,
            SlotCommand::Request {
                holder: (*holder).to_owned(),
                wants: wants.split(',').map(str::to_owned).collect(),
                priority: priority
                    .parse()
                    .with_context(|| format!("{priority} is not a priority"))?,
                minutes: minutes_of(minutes)?,
                why: why.join(" "),
            },
        ),
        ["renew", path, holder, minutes] => (
            path,
            SlotCommand::Renew {
                holder: (*holder).to_owned(),
                minutes: minutes_of(minutes)?,
            },
        ),
        ["free", path, holder] => (
            path,
            SlotCommand::Free {
                holder: (*holder).to_owned(),
            },
        ),
        ["show", path] => (path, SlotCommand::Settle),
        _ => bail!("usage:\n{USAGE}"),
    };
    let showing = words.first() == Some(&"show");
    let asker = match &command {
        SlotCommand::Request { holder, .. } => Some(holder.clone()),
        _ => None,
    };
    let mut ledger = SqliteLedger::open(Path::new(path))?;
    ledger.atomically(|ledger| {
        let mut keeper = keeper_from(ledger)?;
        let now = now_unix_ms()?;
        let mut said = String::new();
        for change in keeper.handle(command, now)? {
            let event = change.to_event(now)?;
            ledger.append(&event)?;
            keeper.apply(now, &change);
            writeln!(said, "{} {} {}", event.kind, event.subject, event.data)?;
        }
        if let Some(asker) = asker {
            if let Some(place) = keeper
                .waiting(now)
                .iter()
                .position(|waiter| waiter.holder == asker)
            {
                writeln!(said, "waiting: number {} in line", place + 1)?;
            }
        } else if showing {
            said.push_str(&shown(&keeper, now));
        }
        Ok(said)
    })
}

fn minutes_of(word: &str) -> Result<u32> {
    word.parse()
        .with_context(|| format!("{word} is not a number of minutes"))
}

fn keeper_from(ledger: &SqliteLedger) -> Result<SlotKeeper> {
    let mut keeper = SlotKeeper::new(team_units());
    // ponytail: replays every event on each call; a snapshot event when the Ledger grows past a few thousand.
    for (_, event) in ledger.since(0, usize::MAX)? {
        if let Some(change) = SlotChange::from_event(&event)? {
            keeper.apply(event.at_unix_ms, &change);
        }
    }
    Ok(keeper)
}

fn shown(keeper: &SlotKeeper, now: i64) -> String {
    let leases = keeper.leases().iter().map(|lease| {
        format!(
            "holds {} {} for {} more min\n",
            lease.holder,
            lease.units.join(","),
            (lease.until_ms - now).max(0) / 60_000
        )
    });
    let waiting = keeper.waiting(now).into_iter().map(|waiter| {
        format!(
            "waits {} {} priority {}\n",
            waiter.holder,
            waiter.wants.join(","),
            waiter.priority
        )
    });
    leases.chain(waiting).collect::<Vec<_>>().concat()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempLedger(std::path::PathBuf);

    impl TempLedger {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("slot-test-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn path(&self) -> String {
            self.0.join("ledger.sqlite").display().to_string()
        }
    }

    impl Drop for TempLedger {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn two_seats_claiming_the_same_slot_at_once_get_one_grant_and_one_wait() {
        let ledger = TempLedger::new("double");
        let path = ledger.path();
        SqliteLedger::open(Path::new(&path)).unwrap();
        let answers: Vec<String> = std::thread::scope(|scope| {
            let claims: Vec<_> = (0..8)
                .map(|seat| {
                    let path = &path;
                    scope.spawn(move || {
                        let seat = format!("seat{seat}");
                        run(&["request", path, &seat, "heavy", "15", "0", "build"]).unwrap()
                    })
                })
                .collect();
            claims
                .into_iter()
                .map(|claim| claim.join().unwrap())
                .collect()
        });
        let granted = answers
            .iter()
            .filter(|said| said.contains("slot.granted"))
            .count();
        assert_eq!(1, granted, "{answers:?}");
        let shown = run(&["show", &path]).unwrap();
        assert_eq!(1, shown.matches("holds ").count(), "{shown}");
        assert_eq!(7, shown.matches("waits ").count(), "{shown}");
    }

    #[test]
    fn a_grant_survives_a_restart_and_freeing_it_serves_the_next_seat() {
        let ledger = TempLedger::new("restart");
        let path = ledger.path();
        assert!(
            run(&[
                "request",
                &path,
                "a",
                "heavy,gpu",
                "15",
                "0",
                "build",
                "and",
                "emulator"
            ])
            .unwrap()
            .contains("slot.granted a units=heavy,gpu")
        );
        let waiting = run(&["request", &path, "b", "gpu", "15", "0", "emulator"]).unwrap();
        assert!(waiting.contains("waiting: number 1 in line"), "{waiting}");
        // Every call opens the file afresh, as a restarted Foreman does.
        assert!(
            run(&["show", &path])
                .unwrap()
                .contains("holds a heavy,gpu for 14 more min")
        );
        let freed = run(&["free", &path, "a"]).unwrap();
        assert!(freed.contains("slot.freed a"), "{freed}");
        assert!(freed.contains("slot.granted b units=gpu"), "{freed}");
    }

    #[test]
    fn a_refused_request_records_nothing() {
        let ledger = TempLedger::new("refused");
        let path = ledger.path();
        assert!(run(&["request", &path, "a", "fpga", "15", "0", "x"]).is_err());
        assert!(run(&["request", &path, "a", "heavy", "soon", "0", "x"]).is_err());
        let events = SqliteLedger::open(Path::new(&path))
            .unwrap()
            .since(0, 10)
            .unwrap();
        assert!(events.is_empty(), "{events:?}");
    }
}
