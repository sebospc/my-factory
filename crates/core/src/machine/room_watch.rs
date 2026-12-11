use crate::{Event, EventError};

use super::{MachineReading, Room};

pub const VERDICT_KIND: &str = "node.verdict";
pub const READING_KIND: &str = "node.reading";
const UNREAD: &str = "unread";

/// Turns a node's probes into Ledger events: one when its verdict changes, and its reading on a fixed beat, so the
/// daily lows (free GB, swap) can be measured without an event every 15 s.
#[derive(Debug)]
pub struct RoomWatch {
    actor: String,
    reading_every_ms: i64,
    last_verdict: Option<String>,
    last_reading_at_ms: Option<i64>,
}

impl RoomWatch {
    /// # Errors
    /// When the node name is blank, so no event could say which machine wrote it.
    pub fn new(node: &str, reading_every_ms: i64) -> Result<Self, EventError> {
        if node.trim().is_empty() {
            return Err(EventError::Missing("node"));
        }
        Ok(Self {
            actor: format!("node:{}", node.trim()),
            reading_every_ms,
            last_verdict: None,
            last_reading_at_ms: None,
        })
    }

    /// A verdict event is written only when the verdict itself changes; new reasons under the same verdict (memory
    /// short, then disk short) are not, since nothing a reader acts on changed. The next reading carries the numbers.
    ///
    /// # Errors
    /// Never in practice: the actor and kind are set and the reason is never blank.
    pub fn observe(
        &mut self,
        at_unix_ms: i64,
        reading: &MachineReading,
        room: &Room,
    ) -> Result<Vec<Event>, EventError> {
        let reasons = if room.reasons.is_empty() {
            "every floor has room".to_owned()
        } else {
            room.reasons.join("; ")
        };
        let mut events = self.verdict_event(at_unix_ms, room.verdict.name(), &reasons)?;
        let reading_due = self
            .last_reading_at_ms
            // A clock that stepped back would otherwise hold every reading until it caught up again.
            .is_none_or(|last| at_unix_ms < last || at_unix_ms - last >= self.reading_every_ms);
        if reading_due {
            self.last_reading_at_ms = Some(at_unix_ms);
            events.push(Event::new(
                at_unix_ms,
                &self.actor,
                READING_KIND,
                room.verdict.name(),
                &reading.summary(),
            )?);
        }
        Ok(events)
    }

    /// A probe that failed counts as its own verdict, written once until the probe reads again.
    ///
    /// # Errors
    /// When the failure says nothing.
    pub fn unread(&mut self, at_unix_ms: i64, failure: &str) -> Result<Vec<Event>, EventError> {
        self.verdict_event(at_unix_ms, UNREAD, failure)
    }

    fn verdict_event(
        &mut self,
        at_unix_ms: i64,
        verdict: &str,
        reason: &str,
    ) -> Result<Vec<Event>, EventError> {
        if self.last_verdict.as_deref() == Some(verdict) {
            return Ok(Vec::new());
        }
        let event = Event::new(at_unix_ms, &self.actor, VERDICT_KIND, verdict, reason)?;
        self.last_verdict = Some(verdict.to_owned());
        Ok(vec![event])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{DriveReading, Verdict};

    const MINUTE: i64 = 60_000;

    fn reading() -> MachineReading {
        MachineReading {
            drives: vec![DriveReading {
                path: "/".into(),
                free_bytes: 32 << 30,
                total_bytes: 278 << 30,
            }],
            memory_available_bytes: 8 << 30,
            swap_used_bytes: 1 << 30,
            swap_total_bytes: 4 << 30,
            load_one_minute: 1.5,
        }
    }

    fn room(verdict: Verdict, reasons: &[&str]) -> Room {
        Room {
            verdict,
            clean_now: Vec::new(),
            reasons: reasons.iter().map(|reason| (*reason).to_owned()).collect(),
        }
    }

    fn kinds_and_subjects(events: &[Event]) -> Vec<(&str, &str)> {
        events
            .iter()
            .map(|event| (event.kind.as_str(), event.subject.as_str()))
            .collect()
    }

    #[test]
    fn the_first_probe_writes_the_verdict_and_the_reading() {
        let events = RoomWatch::new("pc", 15 * MINUTE)
            .unwrap()
            .observe(0, &reading(), &room(Verdict::Room, &[]))
            .unwrap();
        assert_eq!(
            kinds_and_subjects(&events),
            [(VERDICT_KIND, "room"), (READING_KIND, "room")]
        );
        assert_eq!(events[0].actor, "node:pc");
        assert_eq!(events[0].reason, "every floor has room");
        assert_eq!(
            events[1].reason,
            "memory 8.0 GB free; swap 1.0/4.0 GB used; load 1.50; / 32.0/278.0 GB free"
        );
    }

    #[test]
    fn the_same_verdict_writes_nothing_until_the_reading_is_due() {
        let mut watch = RoomWatch::new("pc", 15 * MINUTE).unwrap();
        let quiet = room(Verdict::Room, &[]);
        watch.observe(0, &reading(), &quiet).unwrap();
        assert_eq!(
            watch.observe(15 * MINUTE - 1, &reading(), &quiet).unwrap(),
            []
        );
        assert_eq!(
            kinds_and_subjects(&watch.observe(15 * MINUTE, &reading(), &quiet).unwrap()),
            [(READING_KIND, "room")]
        );
    }

    #[test]
    fn a_changed_verdict_is_written_at_once_with_its_reasons() {
        let mut watch = RoomWatch::new("mac", 15 * MINUTE).unwrap();
        watch
            .observe(0, &reading(), &room(Verdict::Room, &[]))
            .unwrap();
        let events = watch
            .observe(
                MINUTE,
                &reading(),
                &room(
                    Verdict::CleanAndDrain,
                    &["/ 14 GB free, under its stop floor 20 GB"],
                ),
            )
            .unwrap();
        assert_eq!(
            kinds_and_subjects(&events),
            [(VERDICT_KIND, "clean-and-drain")]
        );
        assert_eq!(events[0].reason, "/ 14 GB free, under its stop floor 20 GB");
    }

    #[test]
    fn a_failed_probe_is_written_once_and_the_next_good_probe_writes_its_verdict_again() {
        let mut watch = RoomWatch::new("mac", 15 * MINUTE).unwrap();
        watch
            .observe(0, &reading(), &room(Verdict::Room, &[]))
            .unwrap();
        assert_eq!(
            kinds_and_subjects(&watch.unread(MINUTE, "no drives").unwrap()),
            [(VERDICT_KIND, "unread")]
        );
        assert_eq!(watch.unread(2 * MINUTE, "no drives").unwrap(), []);
        assert_eq!(
            kinds_and_subjects(
                &watch
                    .observe(3 * MINUTE, &reading(), &room(Verdict::Room, &[]))
                    .unwrap()
            ),
            [(VERDICT_KIND, "room")]
        );
    }

    #[test]
    fn a_clock_that_steps_back_still_gets_a_reading() {
        let mut watch = RoomWatch::new("pc", 15 * MINUTE).unwrap();
        let quiet = room(Verdict::Room, &[]);
        watch.observe(60 * MINUTE, &reading(), &quiet).unwrap();
        assert_eq!(
            kinds_and_subjects(&watch.observe(MINUTE, &reading(), &quiet).unwrap()),
            [(READING_KIND, "room")]
        );
    }

    #[test]
    fn a_blank_node_name_is_refused() {
        assert_eq!(
            RoomWatch::new(" ", MINUTE).unwrap_err(),
            EventError::Missing("node")
        );
    }
}
