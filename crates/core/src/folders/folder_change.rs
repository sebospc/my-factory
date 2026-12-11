use crate::Event;
use crate::folders::FolderError;

/// One change to the team's folders, one Ledger event each, so the leases are the fold of the events and a restart
/// rebuilds them exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderChange {
    Leased {
        path: String,
        holder: String,
        until_ms: i64,
        why: String,
    },
    Renewed {
        path: String,
        until_ms: i64,
    },
    Deleted {
        path: String,
        bytes: u64,
    },
}

const ACTOR: &str = "workspace-manager";

impl FolderChange {
    #[must_use]
    pub fn path(&self) -> &str {
        match self {
            Self::Leased { path, .. } | Self::Renewed { path, .. } | Self::Deleted { path, .. } => {
                path
            }
        }
    }

    /// # Errors
    /// When the path or the reason is blank.
    pub fn to_event(&self, at_unix_ms: i64) -> Result<Event, FolderError> {
        let (kind, reason, data) = match self {
            Self::Leased {
                holder,
                until_ms,
                why,
                ..
            } => (
                "folder.leased",
                why.clone(),
                format!("holder={holder} until_ms={until_ms}"),
            ),
            Self::Renewed { until_ms, .. } => (
                "folder.renewed",
                "the holder still uses it".to_owned(),
                format!("until_ms={until_ms}"),
            ),
            Self::Deleted { bytes, .. } => (
                "folder.deleted",
                "its lease expired".to_owned(),
                format!("bytes={bytes}"),
            ),
        };
        if self.path().trim().is_empty() {
            return Err(FolderError::BadEvent(format!("{kind} without a path")));
        }
        Event::new(at_unix_ms, ACTOR, kind, self.path(), &reason)
            .map(|event| event.with_data(data))
            .map_err(|_| FolderError::BadEvent(kind.to_owned()))
    }

    /// `Ok(None)` for an event that is not the Workspace manager's.
    ///
    /// # Errors
    /// A folder event whose data does not read back: the Ledger was written by something else.
    pub fn from_event(event: &Event) -> Result<Option<Self>, FolderError> {
        // Only the manager's own events count: one written by hand must not hand a folder to someone else.
        let Some(kind) = event
            .kind
            .strip_prefix("folder.")
            .filter(|_| event.actor == ACTOR)
        else {
            return Ok(None);
        };
        let bad = || FolderError::BadEvent(format!("{} {}", event.kind, event.data));
        let value = |key: &str| {
            event
                .data
                .split(' ')
                .find_map(|word| word.strip_prefix(key)?.strip_prefix('='))
                .ok_or_else(bad)
        };
        let path = event.subject.clone();
        Ok(Some(match kind {
            "leased" => Self::Leased {
                path,
                holder: value("holder")?.to_owned(),
                until_ms: value("until_ms")?.parse().map_err(|_| bad())?,
                why: event.reason.clone(),
            },
            "renewed" => Self::Renewed {
                path,
                until_ms: value("until_ms")?.parse().map_err(|_| bad())?,
            },
            "deleted" => Self::Deleted {
                path,
                bytes: value("bytes")?.parse().map_err(|_| bad())?,
            },
            _ => return Err(bad()),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_change_reads_back_from_its_event_even_with_a_space_in_the_path() {
        let path = || "/mnt/worktrees/my tree".to_owned();
        for change in [
            FolderChange::Leased {
                path: path(),
                holder: "seat-2".into(),
                until_ms: 7_200_000,
                why: "worktree for t-12".into(),
            },
            FolderChange::Renewed {
                path: path(),
                until_ms: 9_000_000,
            },
            FolderChange::Deleted {
                path: path(),
                bytes: 3 << 30,
            },
        ] {
            let event = change.to_event(5).unwrap();
            assert_eq!(Some(change), FolderChange::from_event(&event).unwrap());
        }
    }

    #[test]
    fn other_and_hand_written_events_are_skipped_and_broken_ones_refused() {
        let other = Event::new(1, ACTOR, "slot.freed", "s", "r").unwrap();
        assert_eq!(None, FolderChange::from_event(&other).unwrap());
        let by_hand = Event::new(1, "seat-2", "folder.deleted", "/mnt/w/t", "r")
            .unwrap()
            .with_data("bytes=1".into());
        assert_eq!(None, FolderChange::from_event(&by_hand).unwrap());
        let broken = Event::new(1, ACTOR, "folder.leased", "/mnt/w/t", "r")
            .unwrap()
            .with_data("holder=seat-2".into());
        assert!(FolderChange::from_event(&broken).is_err());
        let unknown = Event::new(1, ACTOR, "folder.moved", "/mnt/w/t", "r").unwrap();
        assert!(FolderChange::from_event(&unknown).is_err());
        let no_path = FolderChange::Renewed {
            path: " ".into(),
            until_ms: 1,
        };
        assert!(no_path.to_event(1).is_err());
    }
}
