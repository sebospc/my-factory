//! Composition root for `calls`: the recorder the agent CLI runs as a hook, and the replay that compares.
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use my_factory_core::calls::{civil_date, join_rows, post_row, pre_row, redact_hook, replay};
use serde_json::Value;

use crate::shell_hook::ShellHook;

pub const USAGE: &str =
    "  my-factory calls record [--dir DIR]   (hook for PreToolUse, PostToolUse, PostToolUseFailure)
  my-factory calls replay DIR --hook COMMAND";
const KEEP_DAYS: i64 = 14;
const DAY_MS: i64 = 86_400_000;

pub fn run(args: &[String]) -> ExitCode {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["record"] => record(&default_dir()),
        ["record", "--dir", dir] => record(Path::new(dir)),
        ["replay", dir, "--hook", command] => match replay_folder(Path::new(dir), command) {
            Ok(report) => {
                print!("{report}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("my-factory calls replay: {error}");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("usage:\n{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn default_dir() -> PathBuf {
    std::env::var_os("MY_FACTORY_CALLS_DIR").map_or_else(
        || {
            let home = std::env::var_os("HOME").unwrap_or_default();
            Path::new(&home).join(".local/state/my-factory/calls")
        },
        PathBuf::from,
    )
}

fn record(dir: &Path) -> ExitCode {
    let mut input = String::new();
    // Always exit 0 and print nothing: a recorder that fails must never change what the guards decide.
    let _ = io::stdin()
        .read_to_string(&mut input)
        .and_then(|_| record_call(dir, &input, now_unix_ms()));
    ExitCode::SUCCESS
}

fn record_call(dir: &Path, hook_input: &str, now_unix_ms: i64) -> io::Result<()> {
    let mut hook: Value = serde_json::from_str(hook_input)?;
    let line = match hook.get("hook_event_name").and_then(Value::as_str) {
        Some("PreToolUse") => {
            redact_hook(&mut hook);
            pre_row(now_unix_ms, &hook)
        }
        Some("PostToolUse" | "PostToolUseFailure") => post_row(
            now_unix_ms,
            hook.get("tool_use_id")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
        _ => return Ok(()),
    };
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    // The builder's mode only applies to a folder it makes; one that already exists is tightened here.
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let day_file = dir.join(format!("{}.jsonl", civil_date(now_unix_ms)));
    // One append-mode write per row, so rows from sessions recording at once do not interleave.
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(day_file)?
        .write_all(format!("{line}\n").as_bytes())?;
    forget_days_before(dir, &civil_date(now_unix_ms - KEEP_DAYS * DAY_MS))
}

fn forget_days_before(dir: &Path, oldest_kept_day: &str) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let day = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".jsonl"));
        if day.is_some_and(|day| is_day(day) && day < oldest_kept_day) {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

fn is_day(name: &str) -> bool {
    name.len() == 10
        && name.chars().enumerate().all(|(index, letter)| {
            if index == 4 || index == 7 {
                letter == '-'
            } else {
                letter.is_ascii_digit()
            }
        })
}

fn replay_folder(dir: &Path, command: &str) -> io::Result<String> {
    let mut day_files: Vec<PathBuf> = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<_>>()?;
    day_files.retain(|path| {
        path.extension()
            .is_some_and(|extension| extension == "jsonl")
    });
    day_files.sort();
    let texts = day_files
        .iter()
        .map(fs::read_to_string)
        .collect::<io::Result<Vec<_>>>()?;
    let calls = join_rows(texts.iter().flat_map(|text| text.lines()));
    let input_file =
        std::env::temp_dir().join(format!("my-factory-replay-{}.json", std::process::id()));
    let mut hook = ShellHook {
        command: command.to_owned(),
        input_file: input_file.clone(),
    };
    let report = replay(calls, &mut hook);
    let _ = fs::remove_file(input_file);
    Ok(report?.render())
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY_2026_12_11: i64 = 1_796_947_200_000;

    #[test]
    fn a_week_records_privately_forgets_old_days_and_replays() {
        let dir = std::env::temp_dir().join(format!("my-factory-calls-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let pre = |id: &str, command: &str| {
            format!(
                r#"{{"hook_event_name":"PreToolUse","session_id":"s","tool_use_id":"{id}","tool_name":"Bash","tool_input":{{"command":"{command}"}}}}"#
            )
        };
        record_call(&dir, &pre("a", "TOKEN=abc ls"), DAY_2026_12_11).unwrap();
        record_call(
            &dir,
            r#"{"hook_event_name":"PostToolUse","tool_use_id":"a"}"#,
            DAY_2026_12_11 + 1,
        )
        .unwrap();
        record_call(&dir, &pre("b", "rm -rf x"), DAY_2026_12_11 + 2).unwrap();
        record_call(&dir, &pre("c", "ls"), DAY_2026_12_11 + 3).unwrap();
        record_call(
            &dir,
            r#"{"hook_event_name":"PostToolUseFailure","tool_use_id":"c"}"#,
            DAY_2026_12_11 + 3,
        )
        .unwrap();
        record_call(
            &dir,
            r#"{"hook_event_name":"SessionStart"}"#,
            DAY_2026_12_11 + 4,
        )
        .unwrap();
        let today = dir.join("2026-12-11.jsonl");
        let text = fs::read_to_string(&today).unwrap();
        assert_eq!(5, text.lines().count(), "{text}");
        assert!(
            text.contains("TOKEN=<redacted> ls") && !text.contains("abc"),
            "{text}"
        );
        assert_eq!(
            0o600,
            fs::metadata(&today).unwrap().permissions().mode() & 0o777
        );
        assert_eq!(
            0o700,
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777
        );

        fs::write(dir.join("2026-11-27.jsonl"), "").unwrap();
        fs::write(dir.join("2026-11-26.jsonl"), "").unwrap();
        fs::write(dir.join("notes.jsonl"), "").unwrap();
        record_call(&dir, &pre("d", "ls"), DAY_2026_12_11 + 5).unwrap();
        assert!(
            dir.join("2026-11-27.jsonl").exists(),
            "14 days back is kept"
        );
        assert!(
            !dir.join("2026-11-26.jsonl").exists(),
            "15 days back is forgotten"
        );
        assert!(
            dir.join("notes.jsonl").exists(),
            "only day files are ever removed"
        );

        let report = replay_folder(
            &dir,
            r"grep -q 'rm -rf' && { echo '[rm.x] no' >&2; exit 2; }; exit 0",
        )
        .unwrap();
        assert!(
            report.ends_with("replay: 3 same, 0 different, 0 asked and ran, 1 unknown\n"),
            "{report}"
        );
        let report = replay_folder(&dir, "exit 0").unwrap();
        assert!(
            report.contains("\tb\trecorded stopped\tnow allow\t-\t"),
            "{report}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
