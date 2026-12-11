use std::collections::HashMap;

use crate::{Event, EventError};

pub const RESTARTED_KIND: &str = "doctor.restarted";
pub const RESTART_FAILED_KIND: &str = "doctor.restart_failed";
const ACTOR: &str = "doctor";

/// Decides which components need a restart from the time of their last heartbeat.
#[derive(Debug)]
pub struct Patrol {
    quiet_after_ms: i64,
    restarted_at_ms: HashMap<String, i64>,
}

impl Patrol {
    #[must_use]
    pub fn new(quiet_after_ms: i64) -> Self {
        Self {
            quiet_after_ms,
            restarted_at_ms: HashMap::new(),
        }
    }

    /// Why `component` needs a restart now, or None. A component just restarted gets the same quiet time to beat
    /// again before the next restart, so a slow start is not killed over and over. A beat a little ahead of the clock
    /// is fresh, so a small step back does not restart every component; one more than the quiet time ahead is quiet,
    /// since a broken writer or a big step back would otherwise hold that component forever.
    pub fn quiet(
        &mut self,
        component: &str,
        last_beat_ms: Option<i64>,
        now_ms: i64,
    ) -> Option<String> {
        let why = match last_beat_ms {
            None => "no heartbeat".to_owned(),
            Some(beat) if now_ms - beat > self.quiet_after_ms => {
                format!("heartbeat {} s old", (now_ms - beat) / 1000)
            }
            Some(beat) if beat - now_ms > self.quiet_after_ms => {
                format!("heartbeat {} s ahead of the clock", (beat - now_ms) / 1000)
            }
            Some(_) => return None,
        };
        // A restart "in the future" is from before the clock stepped back; waiting for the clock to pass it again
        // could hold every restart for hours.
        let restarted_lately = self
            .restarted_at_ms
            .get(component)
            .is_some_and(|&restarted| (0..=self.quiet_after_ms).contains(&(now_ms - restarted)));
        if restarted_lately {
            return None;
        }
        // shortcut: a component that dies after every restart is restarted forever, once per quiet time; quarantine
        // it after a few restarts in an hour when one flaps.
        self.restarted_at_ms.insert(component.to_owned(), now_ms);
        Some(why)
    }

    /// The Ledger's line for one restart: `restart` is what the service manager said.
    ///
    /// # Errors
    /// When the component name is blank.
    pub fn restart_event(
        component: &str,
        why: &str,
        restart: Result<(), String>,
        now_ms: i64,
    ) -> Result<Event, EventError> {
        if component.trim().is_empty() {
            return Err(EventError::Missing("component"));
        }
        match restart {
            Ok(()) => Event::new(now_ms, ACTOR, RESTARTED_KIND, component, why),
            Err(failure) => Event::new(
                now_ms,
                ACTOR,
                RESTART_FAILED_KIND,
                component,
                &format!("{why}; restart failed: {failure}"),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_component_is_restarted_once_then_given_the_quiet_time_to_beat() {
        let mut patrol = Patrol::new(60_000);
        assert_eq!(patrol.quiet("watch", Some(0), 60_000), None);
        assert_eq!(
            patrol.quiet("watch", Some(0), 60_001).as_deref(),
            Some("heartbeat 60 s old")
        );
        assert_eq!(patrol.quiet("watch", Some(0), 90_000), None);
        assert_eq!(patrol.quiet("watch", Some(0), 120_001), None);
        assert_eq!(
            patrol.quiet("watch", Some(0), 120_002).as_deref(),
            Some("heartbeat 120 s old")
        );
    }

    #[test]
    fn no_heartbeat_is_quiet_and_components_are_kept_apart() {
        let mut patrol = Patrol::new(60_000);
        assert_eq!(
            patrol.quiet("watch", None, 0).as_deref(),
            Some("no heartbeat")
        );
        assert_eq!(
            patrol.quiet("foreman", None, 0).as_deref(),
            Some("no heartbeat")
        );
        assert_eq!(patrol.quiet("watch", Some(60_000), 0), None);
    }

    #[test]
    fn a_heartbeat_far_ahead_of_the_clock_is_quiet() {
        let mut patrol = Patrol::new(60_000);
        assert_eq!(patrol.quiet("watch", Some(160_000), 100_000), None);
        assert_eq!(
            patrol.quiet("watch", Some(160_001), 100_000).as_deref(),
            Some("heartbeat 60 s ahead of the clock")
        );
    }

    #[test]
    fn a_clock_stepped_back_since_a_restart_does_not_hold_the_next_one() {
        let mut patrol = Patrol::new(60_000);
        assert!(patrol.quiet("watch", None, 500_000).is_some());
        assert_eq!(
            patrol.quiet("watch", None, 10_000).as_deref(),
            Some("no heartbeat")
        );
    }

    #[test]
    fn a_restart_and_a_failed_one_are_told_apart() {
        let done = Patrol::restart_event("watch", "no heartbeat", Ok(()), 5).unwrap();
        assert_eq!(
            (
                done.kind.as_str(),
                done.actor.as_str(),
                done.subject.as_str()
            ),
            (RESTARTED_KIND, "doctor", "watch")
        );
        let failed =
            Patrol::restart_event("watch", "no heartbeat", Err("no such unit".into()), 5).unwrap();
        assert_eq!(failed.kind, RESTART_FAILED_KIND);
        assert_eq!(failed.reason, "no heartbeat; restart failed: no such unit");
        assert!(Patrol::restart_event(" ", "x", Ok(()), 5).is_err());
    }
}
