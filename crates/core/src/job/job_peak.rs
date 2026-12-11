use crate::{Event, EventError};

pub const PEAK_KIND: &str = "job.peak";
const TOOK: &str = "took ";
const GB: &str = " GB";

/// What one finished job of a kind took from the disk at most, and when it finished.
#[derive(Debug, Clone, PartialEq)]
pub struct JobPeak {
    pub at_unix_ms: i64,
    pub kind: String,
    pub taken_gb: f64,
}

impl JobPeak {
    /// The Ledger event that keeps this peak across a runner restart.
    ///
    /// # Errors
    /// When the node name or the job kind is blank, so the peak could not be read back for the right jobs.
    pub fn to_event(&self, node: &str) -> Result<Event, EventError> {
        if node.trim().is_empty() {
            return Err(EventError::Missing("node"));
        }
        if self.kind.trim().is_empty() {
            return Err(EventError::Missing("job kind"));
        }
        Event::new(
            self.at_unix_ms,
            &node_actor(node),
            PEAK_KIND,
            &self.kind,
            &format!("{TOOK}{:.1}{GB}", self.taken_gb),
        )
    }

    /// The peak `node` wrote in `event`; None for any other event, including another node's peaks.
    #[must_use]
    pub fn from_event(event: &Event, node: &str) -> Option<Self> {
        if event.kind != PEAK_KIND || event.actor != node_actor(node) {
            return None;
        }
        let taken_gb = event
            .reason
            .strip_prefix(TOOK)?
            .strip_suffix(GB)?
            .parse()
            .ok()?;
        Some(Self {
            at_unix_ms: event.at_unix_ms,
            kind: event.subject.clone(),
            taken_gb,
        })
    }
}

/// The actor of every event a node writes about its own jobs.
#[must_use]
pub fn node_actor(node: &str) -> String {
    format!("node:{}", node.trim())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak() -> JobPeak {
        JobPeak {
            at_unix_ms: 7,
            kind: "test".into(),
            taken_gb: 16.2,
        }
    }

    #[test]
    fn a_peak_comes_back_from_its_event() {
        let event = peak().to_event("mac").unwrap();
        assert_eq!(event.actor, "node:mac");
        assert_eq!(event.reason, "took 16.2 GB");
        assert_eq!(JobPeak::from_event(&event, " mac "), Some(peak()));
    }

    #[test]
    fn another_nodes_peak_or_another_event_is_not_read_back() {
        let event = peak().to_event("mac").unwrap();
        assert_eq!(JobPeak::from_event(&event, "pc"), None);
        let mut other = event.clone();
        other.kind = "job.refused".into();
        assert_eq!(JobPeak::from_event(&other, "mac"), None);
        other = event;
        other.reason = "took a lot".into();
        assert_eq!(JobPeak::from_event(&other, "mac"), None);
    }

    #[test]
    fn a_peak_needs_a_node_and_a_kind() {
        assert_eq!(peak().to_event(" "), Err(EventError::Missing("node")));
        let mut blank_kind = peak();
        blank_kind.kind = " ".into();
        assert_eq!(
            blank_kind.to_event("mac"),
            Err(EventError::Missing("job kind"))
        );
    }
}
