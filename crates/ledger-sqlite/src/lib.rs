//! The Ledger on `SQLite`: WAL, append-only events, schema by `PRAGMA user_version`.
use std::path::Path;

use my_factory_core::{Event, EventLog};
use rusqlite::{Connection, params};
use thiserror::Error;

/// Each entry moves the schema one version up; entries are never edited once released.
const MIGRATIONS: &[&str] = &["CREATE TABLE events (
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
        BEGIN SELECT RAISE(ABORT, 'events are append-only'); END;"];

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
        connection.pragma_update(None, "foreign_keys", true)?;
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
            "INSERT INTO events (at_unix_ms, actor, kind, subject, reason) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![event.at_unix_ms, event.actor, event.kind, event.subject, event.reason],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    fn since(&self, after_seq: i64, limit: usize) -> Result<Vec<(i64, Event)>, LedgerError> {
        let mut statement = self.connection.prepare(
            "SELECT seq, at_unix_ms, actor, kind, subject, reason FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2",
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
                known: 1
            })
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
