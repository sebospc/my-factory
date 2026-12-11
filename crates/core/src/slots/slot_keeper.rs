use std::collections::HashSet;

use crate::slots::{Lease, MINUTE_MS, SlotChange, SlotCommand, SlotError, Unit, Waiter};

/// Who holds what and who waits. It decides with the time given and never reads a clock; its state is only ever
/// changed by [`SlotKeeper::apply`], one [`SlotChange`] at a time, the same way a restart replays them.
#[derive(Debug, Clone)]
pub struct SlotKeeper {
    units: Vec<Unit>,
    leases: Vec<Lease>,
    waiting: Vec<Waiter>,
}

impl SlotKeeper {
    #[must_use]
    pub fn new(units: Vec<Unit>) -> Self {
        Self {
            units,
            leases: Vec::new(),
            waiting: Vec::new(),
        }
    }

    #[must_use]
    pub fn leases(&self) -> &[Lease] {
        &self.leases
    }

    /// In the order they would be served now.
    #[must_use]
    pub fn waiting(&self, now_ms: i64) -> Vec<&Waiter> {
        let mut ranked: Vec<&Waiter> = self.waiting.iter().collect();
        // Stable sort: equal priority keeps the order of asking.
        ranked.sort_by_key(|waiter| std::cmp::Reverse(waiter.priority_at(now_ms)));
        ranked
    }

    pub fn apply(&mut self, at_ms: i64, change: &SlotChange) {
        let holder = change.holder();
        match change {
            SlotChange::Requested {
                wants,
                priority,
                minutes,
                ..
            } => self.waiting.push(Waiter {
                holder: holder.to_owned(),
                wants: wants.clone(),
                priority: *priority,
                minutes: *minutes,
                asked_at_ms: at_ms,
            }),
            SlotChange::Granted {
                units, until_ms, ..
            } => {
                self.waiting.retain(|waiter| waiter.holder != holder);
                self.leases.push(Lease {
                    holder: holder.to_owned(),
                    units: units.clone(),
                    until_ms: *until_ms,
                });
            }
            SlotChange::Renewed { until_ms, .. } => {
                for lease in self
                    .leases
                    .iter_mut()
                    .filter(|lease| lease.holder == holder)
                {
                    lease.until_ms = *until_ms;
                }
            }
            SlotChange::Freed { .. } | SlotChange::Expired { .. } => {
                self.leases.retain(|lease| lease.holder != holder);
            }
            SlotChange::Withdrawn { .. } => self.waiting.retain(|waiter| waiter.holder != holder),
        }
    }

    /// The changes the command makes, then those settling makes after it, in the order to record them.
    ///
    /// # Errors
    /// A request with a bad name, an unknown label, no minutes or more slots than exist, or from a seat already in;
    /// a renewal from a seat that holds nothing; a free from a seat the keeper does not know.
    pub fn handle(&self, command: SlotCommand, now_ms: i64) -> Result<Vec<SlotChange>, SlotError> {
        let mut next = self.clone();
        // Expiry first: a renewal that comes after its lease ended is refused, not revived.
        let mut changes = next.expire(now_ms);
        let made = match command {
            SlotCommand::Request {
                holder,
                wants,
                priority,
                minutes,
                why,
            } => {
                next.check_request(&holder, &wants, minutes)?;
                Some(SlotChange::Requested {
                    holder,
                    wants,
                    priority,
                    minutes,
                    why,
                })
            }
            SlotCommand::Renew { holder, minutes } => {
                if minutes == 0 {
                    return Err(SlotError::NoMinutes);
                }
                if !next.leases.iter().any(|lease| lease.holder == holder) {
                    return Err(SlotError::NotHolding(holder));
                }
                Some(SlotChange::Renewed {
                    holder,
                    until_ms: now_ms + i64::from(minutes) * MINUTE_MS,
                })
            }
            SlotCommand::Free { holder } => Some(next.free(holder)?),
            SlotCommand::Settle => None,
        };
        if let Some(change) = made {
            next.apply(now_ms, &change);
            changes.push(change);
        }
        changes.extend(next.grant(now_ms));
        Ok(changes)
    }

    fn check_request(&self, holder: &str, wants: &[String], minutes: u32) -> Result<(), SlotError> {
        if let Some(bad) = std::iter::once(holder)
            .chain(wants.iter().map(String::as_str))
            .find(|name| !is_name(name))
        {
            return Err(SlotError::BadName(bad.to_owned()));
        }
        if minutes == 0 {
            return Err(SlotError::NoMinutes);
        }
        if wants.is_empty() || wants.len() > self.units.len() {
            return Err(SlotError::TooMany {
                asked: wants.len(),
                units: self.units.len(),
            });
        }
        if let Some(unknown) = wants
            .iter()
            .find(|label| !self.units.iter().any(|unit| unit.answers(label)))
        {
            return Err(SlotError::UnknownLabel(unknown.clone()));
        }
        if self.leases.iter().any(|lease| lease.holder == holder)
            || self.waiting.iter().any(|waiter| waiter.holder == holder)
        {
            return Err(SlotError::AlreadyIn(holder.to_owned()));
        }
        Ok(())
    }

    fn free(&self, holder: String) -> Result<SlotChange, SlotError> {
        if self.leases.iter().any(|lease| lease.holder == holder) {
            Ok(SlotChange::Freed { holder })
        } else if self.waiting.iter().any(|waiter| waiter.holder == holder) {
            Ok(SlotChange::Withdrawn { holder })
        } else {
            Err(SlotError::NotKnown(holder))
        }
    }

    fn expire(&mut self, now_ms: i64) -> Vec<SlotChange> {
        let ended: Vec<SlotChange> = self
            .leases
            .iter()
            .filter(|lease| lease.until_ms <= now_ms)
            .map(|lease| SlotChange::Expired {
                holder: lease.holder.clone(),
            })
            .collect();
        for change in &ended {
            self.apply(now_ms, change);
        }
        ended
    }

    /// Serves waiters in rank order. One that can not have all it asks for takes nothing, and the units it could
    /// use are kept from everyone ranked after it: a heavy+gpu request is never starved by heavy-only ones.
    fn grant(&mut self, now_ms: i64) -> Vec<SlotChange> {
        let mut kept_back: HashSet<String> = HashSet::new();
        let mut granted = Vec::new();
        let ranked: Vec<Waiter> = self.waiting(now_ms).into_iter().cloned().collect();
        for waiter in ranked {
            match self.pick(&waiter.wants, &kept_back) {
                Some(units) => {
                    let change = SlotChange::Granted {
                        holder: waiter.holder,
                        units,
                        until_ms: now_ms + i64::from(waiter.minutes) * MINUTE_MS,
                    };
                    self.apply(now_ms, &change);
                    granted.push(change);
                }
                None => kept_back.extend(
                    self.units
                        .iter()
                        .filter(|unit| waiter.wants.iter().any(|label| unit.answers(label)))
                        .map(|unit| unit.name.clone()),
                ),
            }
        }
        granted
    }

    // ponytail: greedy, first free unit per label; a true matching only if one request mixes overlapping labels.
    fn pick(&self, wants: &[String], kept_back: &HashSet<String>) -> Option<Vec<String>> {
        let held: HashSet<&str> = self
            .leases
            .iter()
            .flat_map(|lease| lease.units.iter().map(String::as_str))
            .collect();
        let mut chosen: Vec<String> = Vec::new();
        for label in wants {
            let unit = self.units.iter().find(|unit| {
                unit.answers(label)
                    && !held.contains(unit.name.as_str())
                    && !kept_back.contains(&unit.name)
                    && !chosen.contains(&unit.name)
            })?;
            chosen.push(unit.name.clone());
        }
        Some(chosen)
    }
}

/// Names go into the Ledger's `key=value` data, so they carry no space, comma or `=`.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}
