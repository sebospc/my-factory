//! The Ledger on `SQLite`: WAL, append-only events, schema by `PRAGMA user_version`.
use std::path::Path;

use my_factory_core::{Event, EventLog};
use rusqlite::{Connection, params};
use thiserror::Error;

/// Each entry moves the schema one version up; entries are never edited once released.
const MIGRATIONS: &[&str] = &[
    "CREATE TABLE events (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        at_unix_ms INTEGER NOT NULL,
        actor TEXT NOT NULL,
        kind TEXT NOT NULL,
        subject TEXT NOT NULL,
        reason TEXT NOT NULL
    );
    CREATE TRIGGER events_never_change BEFORE UPDATE ON events
        BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;
    CREATE TRIGGER events_never_go BEFORE DELETE ON events
        BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;",
    "ALTER TABLE events ADD COLUMN data TEXT NOT NULL DEFAULT '';",
];

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error("ledger: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error(
        "ledger: schema version {found} is newer than this binary's {known}; update the binary"
    )]
    NewerSchema { found: usize, known: usize },
}

pub struct SqliteLedger {
    connection: Connection,
}

impl SqliteLedger {
    /// Opens or creates the Ledger and brings its schema up to date.
    ///
    /// # Errors
    /// When the file can not be opened, or a newer binary already moved its schema on.
    pub fn open(path: &Path) -> Result<Self, LedgerError> {
        Self::migrated(Connection::open(path)?)
    }

    /// # Errors
    /// As [`SqliteLedger::open`].
    pub fn in_memory() -> Result<Self, LedgerError> {
        Self::migrated(Connection::open_in_memory()?)
    }

    fn migrated(mut connection: Connection) -> Result<Self, LedgerError> {
        connection.pragma_update(None, "journal_mode", "WAL")?;
        // Two writers at once wait for each other instead of one failing at once with "database is locked".
        connection.busy_timeout(std::time::Duration::from_secs(10))?;
        let found: usize = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if found > MIGRATIONS.len() {
            return Err(LedgerError::NewerSchema {
                found,
                known: MIGRATIONS.len(),
            });
        }
        let transaction = connection.transaction()?;
        for migration in &MIGRATIONS[found..] {
            transaction.execute_batch(migration)?;
        }
        transaction.pragma_update(None, "user_version", MIGRATIONS.len())?;
        transaction.commit()?;
        Ok(Self { connection })
    }
}

impl EventLog for SqliteLedger {
    type Error = LedgerError;

    fn append(&mut self, event: &Event) -> Result<i64, LedgerError> {
        self.connection.execute(
            "INSERT INTO events (at_unix_ms, actor, kind, subject, reason, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![event.at_unix_ms, event.actor, event.kind, event.subject, event.reason, event.data],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    fn atomically<T, E: From<LedgerError>>(
        &mut self,
        work: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        // IMMEDIATE takes the write lock before the first read, so two deciders never decide on the same state.
        self.connection
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(LedgerError::from)?;
        match work(self) {
            Ok(done) => {
                self.connection
                    .execute_batch("COMMIT")
                    .map_err(LedgerError::from)?;
                Ok(done)
            }
            Err(failed) => {
                // The work's own error is the one worth reporting; a failed rollback ends with the connection anyway.
                let _ = self.connection.execute_batch("ROLLBACK");
                Err(failed)
            }
        }
    }

    fn since(&self, after_seq: i64, limit: usize) -> Result<Vec<(i64, Event)>, LedgerError> {
        let mut statement = self.connection.prepare(
            "SELECT seq, at_unix_ms, actor, kind, subject, reason, data FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
        )?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = statement.query_map(params![after_seq, limit], |row| {
            Ok((
                row.get(0)?,
                Event {
                    at_unix_ms: row.get(1)?,
                    actor: row.get(2)?,
                    kind: row.get(3)?,
                    subject: row.get(4)?,
                    reason: row.get(5)?,
                    data: row.get(6)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(reason: &str) -> Event {
        Event::new(7, "foreman", "test.kind", "s", reason).unwrap()
    }

    #[test]
    fn data_comes_back_and_failed_work_leaves_nothing() {
        let mut ledger = SqliteLedger::in_memory().unwrap();
        ledger
            .append(&event("kept").with_data("units=heavy".into()))
            .unwrap();
        let failed: Result<(), LedgerError> = ledger.atomically(|ledger| {
            ledger.append(&event("rolled back"))?;
            Err(LedgerError::NewerSchema { found: 0, known: 0 })
        });
        assert!(failed.is_err());
        let kept = ledger.since(0, 10).unwrap();
        assert_eq!(1, kept.len(), "the failed work's event is gone");
        assert_eq!("units=heavy", kept[0].1.data);
    }

    #[test]
    fn events_come_back_in_order_after_a_sequence_number() {
        let mut ledger = SqliteLedger::in_memory().unwrap();
        let first = ledger.append(&event("one")).unwrap();
        let second = ledger.append(&event("two")).unwrap();
        ledger.append(&event("three")).unwrap();
        assert!(second > first);
        let reasons: Vec<String> = ledger
            .since(first, 10)
            .unwrap()
            .into_iter()
            .map(|(_, e)| e.reason)
            .collect();
        assert_eq!(vec!["two", "three"], reasons);
        assert_eq!(1, ledger.since(0, 1).unwrap().len(), "limit holds");
    }

    #[test]
    fn an_event_can_never_be_changed_or_removed() {
        let mut ledger = SqliteLedger::in_memory().unwrap();
        ledger.append(&event("kept")).unwrap();
        for sql in ["UPDATE events SET reason = 'x'", "DELETE FROM events"] {
            let refused = ledger.connection.execute(sql, []).unwrap_err().to_string();
            assert!(refused.contains("append-only"), "{sql}: {refused}");
        }
        assert_eq!("kept", ledger.since(0, 10).unwrap()[0].1.reason);
    }

    #[test]
    fn reopening_keeps_events_and_a_newer_schema_is_refused() {
        let folder = std::env::temp_dir().join(format!("ledger-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("ledger.sqlite");
        SqliteLedger::open(&path)
            .unwrap()
            .append(&event("survives"))
            .unwrap();
        assert_eq!(
            "survives",
            SqliteLedger::open(&path).unwrap().since(0, 10).unwrap()[0]
                .1
                .reason
        );
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 99)
            .unwrap();
        assert!(matches!(
            SqliteLedger::open(&path),
            Err(LedgerError::NewerSchema {
                found: 99,
                known: 2
            })
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
