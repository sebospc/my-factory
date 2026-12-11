use crate::Event;
use crate::slots::SlotError;

/// One change to who holds or waits for a slot. Each is one Ledger event, so the Slot keeper's state is the fold of
/// its events and a restart rebuilds it exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotChange {
    Requested {
        holder: String,
        wants: Vec<String>,
        priority: i32,
        minutes: u32,
        why: String,
    },
    Granted {
        holder: String,
        units: Vec<String>,
        until_ms: i64,
    },
    Renewed {
        holder: String,
        until_ms: i64,
    },
    Freed {
        holder: String,
    },
    Expired {
        holder: String,
    },
    Withdrawn {
        holder: String,
    },
}

const ACTOR: &str = "slot-keeper";

impl SlotChange {
    #[must_use]
    pub fn holder(&self) -> &str {
        match self {
            Self::Requested { holder, .. }
            | Self::Granted { holder, .. }
            | Self::Renewed { holder, .. }
            | Self::Freed { holder }
            | Self::Expired { holder }
            | Self::Withdrawn { holder } => holder,
        }
    }

    /// # Errors
    /// Never for a change the keeper made; the check stays because an event without a reason is refused.
    pub fn to_event(&self, at_unix_ms: i64) -> Result<Event, SlotError> {
        let (kind, reason, data) = match self {
            Self::Requested {
                wants,
                priority,
                minutes,
                why,
                ..
            } => (
                "slot.requested",
                why.clone(),
                format!(
                    "wants={} priority={priority} minutes={minutes}",
                    wants.join(",")
                ),
            ),
            Self::Granted {
                units, until_ms, ..
            } => (
                "slot.granted",
                "free in queue order".to_owned(),
                format!("units={} until_ms={until_ms}", units.join(",")),
            ),
            Self::Renewed { until_ms, .. } => (
                "slot.renewed",
                "the holder is still working".to_owned(),
                format!("until_ms={until_ms}"),
            ),
            Self::Freed { .. } => ("slot.freed", "the holder is done".to_owned(), String::new()),
            Self::Expired { .. } => (
                "slot.expired",
                "the lease ended without a renewal".to_owned(),
                String::new(),
            ),
            Self::Withdrawn { .. } => (
                "slot.withdrawn",
                "the waiter no longer needs it".to_owned(),
                String::new(),
            ),
        };
        Event::new(at_unix_ms, ACTOR, kind, self.holder(), &reason)
            .map(|event| event.with_data(data))
            .map_err(|_| SlotError::BadEvent(kind.to_owned()))
    }

    /// `Ok(None)` for an event that is not about slots.
    ///
    /// # Errors
    /// A slot event whose data does not read back: the Ledger was written by something else.
    pub fn from_event(event: &Event) -> Result<Option<Self>, SlotError> {
        // Only the keeper's own events count: one written by hand would otherwise end another seat's lease or, not
        // reading back, stop every slot command for good, since the Ledger can not drop it.
        let Some(kind) = event
            .kind
            .strip_prefix("slot.")
            .filter(|_| event.actor == ACTOR)
        else {
            return Ok(None);
        };
        let bad = || SlotError::BadEvent(format!("{} {}", event.kind, event.data));
        let value = |key: &str| {
            event
                .data
                .split(' ')
                .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
                .ok_or_else(bad)
        };
        let list =
            |key: &str| value(key).map(|found| found.split(',').map(str::to_owned).collect());
        let number = |key: &str| value(key)?.parse::<i64>().map_err(|_| bad());
        let holder = event.subject.clone();
        Ok(Some(match kind {
            "requested" => Self::Requested {
                holder,
                wants: list("wants")?,
                priority: value("priority")?.parse().map_err(|_| bad())?,
                minutes: value("minutes")?.parse().map_err(|_| bad())?,
                why: event.reason.clone(),
            },
            "granted" => Self::Granted {
                holder,
                units: list("units")?,
                until_ms: number("until_ms")?,
            },
            "renewed" => Self::Renewed {
                holder,
                until_ms: number("until_ms")?,
            },
            "freed" => Self::Freed { holder },
            "expired" => Self::Expired { holder },
            "withdrawn" => Self::Withdrawn { holder },
            _ => return Err(bad()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_reads_back_from_its_event() {
        let holder = || "cockpit".to_owned();
        for change in [
            SlotChange::Requested {
                holder: holder(),
                wants: vec!["heavy".into(), "gpu".into()],
                priority: -2,
                minutes: 15,
                why: "a cargo build".into(),
            },
            SlotChange::Granted {
                holder: holder(),
                units: vec!["heavy".into()],
                until_ms: 900,
            },
            SlotChange::Renewed {
                holder: holder(),
                until_ms: 1800,
            },
            SlotChange::Freed { holder: holder() },
            SlotChange::Expired { holder: holder() },
            SlotChange::Withdrawn { holder: holder() },
        ] {
            let event = change.to_event(5).unwrap();
            assert_eq!(Some(change), SlotChange::from_event(&event).unwrap());
        }
    }

    #[test]
    fn other_events_are_skipped_and_broken_slot_events_refused() {
        let other = Event::new(1, "a", "ledger.note", "s", "r").unwrap();
        assert_eq!(None, SlotChange::from_event(&other).unwrap());
        let by_hand = Event::new(1, "a", "slot.freed", "s", "r").unwrap();
        assert_eq!(None, SlotChange::from_event(&by_hand).unwrap());
        let broken = Event::new(1, ACTOR, "slot.granted", "s", "r")
            .unwrap()
            .with_data("units=heavy".into());
        assert!(SlotChange::from_event(&broken).is_err());
        let unknown = Event::new(1, ACTOR, "slot.stolen", "s", "r").unwrap();
        assert!(SlotChange::from_event(&unknown).is_err());
    }
}
