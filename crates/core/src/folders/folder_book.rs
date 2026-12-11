use std::path::{Path, PathBuf};

use crate::folders::{
    CleanupRoots, FolderChange, FolderError, FolderLease, HOUR_MS, LONGEST_LEASE_HOURS,
};

/// Who holds which folder, and until when. Decides changes; `apply` is the only thing that changes it, so the book
/// read back from the Ledger is the book that made the events.
#[derive(Debug)]
pub struct FolderBook {
    roots: CleanupRoots,
    leases: Vec<FolderLease>,
}

impl FolderBook {
    #[must_use]
    pub fn new(roots: CleanupRoots) -> Self {
        Self {
            roots,
            leases: Vec::new(),
        }
    }

    #[must_use]
    pub fn leases(&self) -> &[FolderLease] {
        &self.leases
    }

    pub fn apply(&mut self, change: &FolderChange) {
        let path = &normal(change.path());
        match change {
            FolderChange::Leased {
                holder, until_ms, ..
            } => {
                self.leases.retain(|lease| &lease.path != path);
                self.leases.push(FolderLease {
                    path: path.clone(),
                    holder: holder.clone(),
                    until_ms: *until_ms,
                });
            }
            FolderChange::Renewed { until_ms, .. } => {
                if let Some(lease) = self.leases.iter_mut().find(|lease| &lease.path == path) {
                    lease.until_ms = *until_ms;
                }
            }
            FolderChange::Deleted { .. } => self.leases.retain(|lease| &lease.path != path),
        }
    }

    /// A folder only a cleanup root may hold; taken over once its old holder's lease expired. The path is kept in one
    /// form ("/a//b/" is "/a/b"), so one folder never has two holders.
    ///
    /// # Errors
    /// A bad holder name or length, a path outside the roots, or a live lease of another holder on it, inside it or
    /// above it.
    pub fn lease(
        &self,
        path: &str,
        holder: &str,
        hours: u32,
        why: &str,
        now_ms: i64,
    ) -> Result<FolderChange, FolderError> {
        check_holder(holder)?;
        let path = &normal(path);
        self.roots.allows(Path::new(path))?;
        if let Some(other) = self.leases.iter().find(|lease| {
            lease.holder != holder && lease.until_ms > now_ms && nested(&lease.path, path)
        }) {
            return Err(FolderError::HeldByOther {
                path: path.to_owned(),
                holder: other.holder.clone(),
            });
        }
        Ok(FolderChange::Leased {
            path: path.to_owned(),
            holder: holder.to_owned(),
            until_ms: until(now_ms, hours)?,
            why: why.to_owned(),
        })
    }

    /// # Errors
    /// No lease on `path`, or another holder's.
    pub fn renew(
        &self,
        path: &str,
        holder: &str,
        hours: u32,
        now_ms: i64,
    ) -> Result<FolderChange, FolderError> {
        let path = &normal(path);
        let lease = self
            .find(path)
            .ok_or_else(|| FolderError::NotLeased(path.to_owned()))?;
        if lease.holder != holder {
            return Err(FolderError::HeldByOther {
                path: path.to_owned(),
                holder: lease.holder.clone(),
            });
        }
        Ok(FolderChange::Renewed {
            path: path.to_owned(),
            until_ms: until(now_ms, hours)?,
        })
    }

    /// Expired leases inside the roots with no live lease in them or around them: the only folders cleanup may
    /// delete. Deleting a folder deletes what is in it, and a folder above a live one may be someone's build.
    #[must_use]
    pub fn due(&self, now_ms: i64) -> Vec<&FolderLease> {
        let live: Vec<&FolderLease> = self
            .leases
            .iter()
            .filter(|lease| lease.until_ms > now_ms)
            .collect();
        self.leases
            .iter()
            .filter(|lease| lease.until_ms <= now_ms)
            .filter(|lease| self.roots.allows(Path::new(&lease.path)).is_ok())
            .filter(|lease| !live.iter().any(|held| nested(&held.path, &lease.path)))
            .collect()
    }

    fn find(&self, path: &str) -> Option<&FolderLease> {
        self.leases.iter().find(|lease| lease.path == path)
    }
}

/// The same folder written one way: "/mnt/w//t1/" and "/mnt/w/t1" are one lease.
fn normal(path: &str) -> String {
    Path::new(path)
        .components()
        .collect::<PathBuf>()
        .display()
        .to_string()
}

/// One of the two is the other or inside it.
fn nested(one: &str, other: &str) -> bool {
    Path::new(one).starts_with(other) || Path::new(other).starts_with(one)
}

fn until(now_ms: i64, hours: u32) -> Result<i64, FolderError> {
    if !(1..=LONGEST_LEASE_HOURS).contains(&hours) {
        return Err(FolderError::BadHours(LONGEST_LEASE_HOURS));
    }
    Ok(now_ms.saturating_add(i64::from(hours) * HOUR_MS))
}

/// The holder is one word of the event's data, so a space would cut it.
fn check_holder(holder: &str) -> Result<(), FolderError> {
    let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-');
    if holder.is_empty() || !holder.chars().all(word) {
        return Err(FolderError::BadHolder(holder.to_owned()));
    }
    Ok(())
}

#[cfg(test)]
#[path = "folder_book_tests.rs"]
mod tests;
