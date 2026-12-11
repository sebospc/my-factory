//! The factory's own commands: the Rulebook report and the Ledger.
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use my_factory_core::{Event, EventLog, Inventory};
use my_factory_ledger_sqlite::SqliteLedger;

const PAGE: usize = 1000;

const USAGE: &str = "  my-factory rules <rulebook file>
  my-factory ledger append <ledger file> <actor> <kind> <subject> <reason>
  my-factory ledger since <ledger file> <sequence number>";

pub fn run(words: &[&str]) -> Result<String> {
    match words {
        ["rules", path] => {
            let text = std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?;
            Ok(Inventory::parse(&text)?.report())
        }
        ["ledger", "append", _, _, kind, _, _] if written_only_by_a_command(kind) => {
            bail!(
                "{}: only their own commands write slot, job, dispatch and folder events",
                kind.trim()
            )
        }
        ["ledger", "append", path, actor, kind, subject, reason] => {
            let event = Event::new(now_unix_ms()?, actor, kind, subject, reason)?;
            let sequence = SqliteLedger::open(&PathBuf::from(path))?.append(&event)?;
            Ok(format!("{sequence}\n"))
        }
        ["ledger", "since", path, after] => {
            let after: i64 = after
                .parse()
                .with_context(|| format!("{after} is not a sequence number"))?;
            let events = SqliteLedger::open(&PathBuf::from(path))?.since(after, PAGE)?;
            let mut said = String::new();
            for (sequence, event) in &events {
                writeln!(
                    said,
                    "{sequence}\t{}\t{}\t{}\t{}\t{}{}",
                    event.at_unix_ms,
                    event.actor,
                    event.kind,
                    event.subject,
                    event.reason,
                    if event.data.is_empty() {
                        String::new()
                    } else {
                        format!("\t{}", event.data)
                    }
                )?;
            }
            if let (PAGE, Some((last, _))) = (events.len(), events.last()) {
                writeln!(said, "more after {last}")?;
            }
            Ok(said)
        }
        ["slot", rest @ ..] => crate::slot_command::run(rest),
        _ => bail!("usage:\n{USAGE}\n{}", crate::slot_command::USAGE),
    }
}

pub(crate) fn now_unix_ms() -> Result<i64> {
    Ok(i64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

/// Kinds whose events decide what runs: a slot event by hand could end another seat's lease, a job peak by hand could
/// hold a kind of job back for 24 hours, an offer by hand could keep a seat from its ticket for the reoffer window, a
/// folder lease by hand could free a folder in use for cleanup or hold one forever.
/// Checked trimmed, as `Event::new` stores the kind.
fn written_only_by_a_command(kind: &str) -> bool {
    let kind = kind.trim();
    ["slot.", "job.", "dispatch.", "folder."]
        .iter()
        .any(|prefix| kind.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_appended_event_reads_back_after_its_predecessor() {
        let folder = std::env::temp_dir().join(format!("my-factory-cli-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let ledger = folder.join("ledger.sqlite");
        let path = ledger.to_str().unwrap();
        assert_eq!(
            "1\n",
            run(&[
                "ledger",
                "append",
                path,
                "lead",
                "rule.added",
                "r1",
                "owner asked"
            ])
            .unwrap()
        );
        assert_eq!(
            "2\n",
            run(&[
                "ledger",
                "append",
                path,
                "lead",
                "rule.added",
                "r2",
                "owner asked"
            ])
            .unwrap()
        );
        let after_first = run(&["ledger", "since", path, "1"]).unwrap();
        assert!(after_first.starts_with("2\t"), "{after_first}");
        assert!(
            after_first.ends_with("\tlead\trule.added\tr2\towner asked\n"),
            "{after_first}"
        );
        assert!(
            run(&["ledger", "append", path, "lead", "k", "s", " "]).is_err(),
            "no reason, no event"
        );
        for kind in [
            "slot.freed",
            " slot.freed",
            "job.peak",
            " job.peak ",
            " dispatch.offered",
            "folder.deleted",
        ] {
            assert!(
                run(&["ledger", "append", path, "a", kind, "b", "typo"]).is_err(),
                "{kind:?} by hand could end a lease, hold a kind of job for 24 hours, hold back an offer or free a folder"
            );
        }
        assert_eq!(
            run(&["ledger", "since", path, "2"]).unwrap(),
            "",
            "nothing was written"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_rules_report_reads_a_rulebook_file_and_unknown_words_get_the_usage() {
        let folder = std::env::temp_dir().join(format!("my-factory-rules-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let book = folder.join("rulebook.tsv");
        std::fs::write(&book, "a\towner\tKeep it\t-\n").unwrap();
        assert_eq!(
            "rulebook: 1 rules, 0 have a check, 1 have none\nno check: a Keep it (owner)\n",
            run(&["rules", book.to_str().unwrap()]).unwrap()
        );
        assert!(
            run(&["nope"])
                .unwrap_err()
                .to_string()
                .starts_with("usage:")
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
