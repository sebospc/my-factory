//! `my-factory folder`: the Workspace manager on a Ledger file. Folders are leased by their real path, links
//! resolved, and cleanup deletes only what the book says is due, checked again inside the write lock of each delete.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use my_factory_core::folders::{CleanupRoots, FolderBook, FolderChange};
use my_factory_core::{EventLog, FolderDisk};
use my_factory_folder_fs::FsFolders;
use my_factory_ledger_sqlite::SqliteLedger;

use crate::factory_command::now_unix_ms;
use crate::folder_options::{FolderAction, FolderOptions};

pub const USAGE: &str = "  my-factory folder lease --ledger FILE --root FOLDER... --path FOLDER --holder NAME --hours N \
--why TEXT
  my-factory folder renew --ledger FILE --root FOLDER... --path FOLDER --holder NAME --hours N
  my-factory folder clean --ledger FILE --root FOLDER... [--dry-run]
  my-factory folder show --ledger FILE --root FOLDER...
    only a folder strictly inside a --root is leased or deleted; clean deletes expired leases with no live lease
    in or around them; exit 1 refused, 64 bad command line";

const HOUR_MS: i64 = 3_600_000;

pub fn run(words: &[String]) -> ExitCode {
    let options = match FolderOptions::parse(words) {
        Ok(options) => options,
        Err(error) => {
            eprintln!("my-factory folder: {error:#}\n{USAGE}");
            return ExitCode::from(64);
        }
    };
    let done = SqliteLedger::open(&options.ledger)
        .map_err(anyhow::Error::from)
        .and_then(|mut ledger| run_folder(&options, &mut FsFolders, &mut ledger, now_unix_ms()?));
    match done {
        Ok(said) => {
            print!("{said}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("my-factory folder: {error:#}");
            ExitCode::from(1)
        }
    }
}

fn run_folder<D, L>(
    options: &FolderOptions,
    disk: &mut D,
    ledger: &mut L,
    now_ms: i64,
) -> Result<String>
where
    D: FolderDisk,
    D::Error: Send + Sync + 'static,
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    let roots = cleanup_roots(disk, &options.roots)?;
    match &options.action {
        FolderAction::Lease {
            path,
            holder,
            hours,
            why,
        } => {
            let path = real_path(disk, path)?;
            ledger.atomically(|ledger| {
                let change =
                    book_from(ledger, &roots)?.lease(&path, holder, *hours, why, now_ms)?;
                recorded(ledger, &change, now_ms)
            })
        }
        FolderAction::Renew {
            path,
            holder,
            hours,
        } => {
            let path = real_path(disk, path)?;
            ledger.atomically(|ledger| {
                let change = book_from(ledger, &roots)?.renew(&path, holder, *hours, now_ms)?;
                recorded(ledger, &change, now_ms)
            })
        }
        FolderAction::Clean { dry_run } => clean(disk, ledger, &roots, now_ms, *dry_run),
        FolderAction::Show => Ok(shown(&book_from(ledger, &roots)?, now_ms)),
    }
}

/// Roots are resolved like folders, so a root reached through a link still matches the real paths in the book.
pub fn cleanup_roots<D>(disk: &D, roots: &[PathBuf]) -> Result<CleanupRoots>
where
    D: FolderDisk,
    D::Error: Send + Sync + 'static,
{
    Ok(CleanupRoots::new(
        roots
            .iter()
            .map(|root| {
                disk.resolve(root)?
                    .with_context(|| format!("the root {} is not there", root.display()))
            })
            .collect::<Result<_>>()?,
    )?)
}

/// Deletes every due folder it can; the error lists the ones it could not, after the lines of those it did.
pub fn clean<D, L>(
    disk: &mut D,
    ledger: &mut L,
    roots: &CleanupRoots,
    now_ms: i64,
    dry_run: bool,
) -> Result<String>
where
    D: FolderDisk,
    D::Error: Send + Sync + 'static,
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    let due: Vec<String> = book_from(ledger, roots)?
        .due(now_ms)
        .into_iter()
        .map(|lease| lease.path.clone())
        .collect();
    // A folder that can not be deleted is said and skipped: it keeps its lease and stays first in line, so stopping
    // there would stop every later cleanup too.
    let mut said = String::new();
    let mut failed = 0_usize;
    for path in &due {
        match clean_one(disk, ledger, roots, path, now_ms, dry_run) {
            Ok(line) => said.push_str(&line),
            Err(error) => {
                failed += 1;
                let _ = writeln!(said, "{path}: not deleted: {error:#}");
            }
        }
    }
    if failed > 0 {
        bail!("{said}{failed} folder(s) not deleted");
    }
    Ok(said)
}

/// One lock per folder: a lease taken since the due list was made is seen here, and a long delete does not hold
/// every other seat's slot and folder calls.
fn clean_one<D, L>(
    disk: &mut D,
    ledger: &mut L,
    roots: &CleanupRoots,
    path: &str,
    now_ms: i64,
    dry_run: bool,
) -> Result<String>
where
    D: FolderDisk,
    D::Error: Send + Sync + 'static,
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    ledger.atomically(|ledger| -> Result<String> {
        if !book_from(ledger, roots)?
            .due(now_ms)
            .iter()
            .any(|lease| lease.path == path)
        {
            return Ok(format!("{path}: leased again, left alone\n"));
        }
        let bytes = match disk.resolve(Path::new(&path))? {
            None => 0,
            Some(real) if real != Path::new(&path) => {
                return Ok(format!(
                    "{path}: now leads to {}, left alone\n",
                    real.display()
                ));
            }
            Some(real) => {
                let bytes = disk.size_bytes(&real)?;
                if dry_run {
                    return Ok(format!("{path}: would delete {}\n", gb(bytes)));
                }
                disk.remove(&real)?;
                bytes
            }
        };
        recorded(
            ledger,
            &FolderChange::Deleted {
                path: path.to_owned(),
                bytes,
            },
            now_ms,
        )
    })
}

/// A folder not made yet is leased by its real parent: the lease comes before the folder.
fn real_path<D>(disk: &D, path: &Path) -> Result<String>
where
    D: FolderDisk,
    D::Error: Send + Sync + 'static,
{
    if let Some(real) = disk.resolve(path)? {
        return Ok(real.display().to_string());
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        bail!("{} is not a folder path", path.display());
    };
    let parent = disk
        .resolve(parent)?
        .with_context(|| format!("{} is not there: make it first", parent.display()))?;
    Ok(parent.join(name).display().to_string())
}

fn recorded<L>(ledger: &mut L, change: &FolderChange, now_ms: i64) -> Result<String>
where
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    let event = change.to_event(now_ms)?;
    ledger.append(&event)?;
    Ok(format!("{} {} {}\n", event.kind, event.subject, event.data))
}

fn book_from<L>(ledger: &L, roots: &CleanupRoots) -> Result<FolderBook>
where
    L: EventLog,
    L::Error: Send + Sync + 'static,
{
    let mut book = FolderBook::new(roots.clone());
    // shortcut: replays every event on each call, as the Slot keeper does; a snapshot event past a few thousand.
    for (_, event) in ledger.since(0, usize::MAX)? {
        if let Some(change) = FolderChange::from_event(&event)? {
            book.apply(&change);
        }
    }
    Ok(book)
}

fn shown(book: &FolderBook, now_ms: i64) -> String {
    let due: Vec<&str> = book
        .due(now_ms)
        .iter()
        .map(|lease| lease.path.as_str())
        .collect();
    book.leases().iter().fold(String::new(), |mut said, lease| {
        let state = if due.contains(&lease.path.as_str()) {
            "due for cleanup".to_owned()
        } else if lease.until_ms <= now_ms {
            "expired, kept: a live lease is in or around it, or it left the roots".to_owned()
        } else {
            format!(
                "{} h left",
                (lease.until_ms - now_ms + HOUR_MS - 1) / HOUR_MS
            )
        };
        let _ = writeln!(said, "{} held by {}: {state}", lease.path, lease.holder);
        said
    })
}

#[allow(clippy::cast_precision_loss)] // a byte count past 2^53 is 8 PB
fn gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
}

#[cfg(test)]
#[path = "folder_command_tests.rs"]
mod tests;
