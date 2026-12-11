use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::pi_events::final_answer;
use crate::{RunOutcome, Runner};

/// Only these reach the agent: its own sign-in lives under HOME, so no key from our environment is needed or sent.
const PASSED_ENV: [&str; 5] = ["PATH", "HOME", "USER", "LANG", "TERM"];
/// The agent keeps only the web tools: pi's read, bash, edit and write could reach HOME (keys, other repos), and a page
/// that carries an injection could then send them out in a search. No MCP, context files, skills or prompt templates.
const ONLY_WEB_TOOLS: [&str; 8] = [
    "--no-builtin-tools",
    "--tools",
    "web_search,fetch_content,get_search_content",
    "--no-mcp",
    "--no-context-files",
    "--no-skills",
    "--no-prompt-templates",
    "--no-session",
];
const POLL: Duration = Duration::from_millis(200);
const GRACE: Duration = Duration::from_secs(3);

/// Runs `<program> <leading args> -- -p --mode json <only the web tools> --thinking <level> <prompt>` in a fresh empty folder that is
/// removed afterwards, so the agent sees no repo and no project file.
pub struct GentleShell {
    program: OsString,
    leading_args: Vec<OsString>,
    folders_under: PathBuf,
}

impl GentleShell {
    #[must_use]
    pub fn new(
        program: impl Into<OsString>,
        leading_args: Vec<OsString>,
        folders_under: PathBuf,
    ) -> Self {
        Self {
            program: program.into(),
            leading_args,
            folders_under,
        }
    }

    fn fresh_folder(&self) -> io::Result<PathBuf> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        let folder = self
            .folders_under
            .join(format!("codex-utility-{}-{nanos}", std::process::id()));
        fs::create_dir(&folder)?;
        Ok(folder)
    }

    fn start(&self, folder: &Path, prompt: &str, thinking: &str) -> io::Result<Child> {
        Command::new(&self.program)
            .args(&self.leading_args)
            .args(["--", "-p", "--mode", "json"])
            .args(ONLY_WEB_TOOLS)
            .args(["--thinking", thinking, prompt])
            .current_dir(folder)
            .env_clear()
            .envs(
                PASSED_ENV
                    .iter()
                    .filter_map(|name| std::env::var_os(name).map(|value| (name, value))),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Its own group, so a timeout stops the agent's children too, not only the launcher.
            .process_group(0)
            .spawn()
    }
}

impl Runner for GentleShell {
    fn run(&self, prompt: &str, thinking: &str, timeout: Duration) -> io::Result<RunOutcome> {
        let folder = self.fresh_folder()?;
        let outcome = self
            .start(&folder, prompt, thinking)
            .and_then(|child| wait_with_timeout(child, timeout));
        let removed = fs::remove_dir_all(&folder);
        let outcome = outcome?;
        removed?;
        Ok(outcome)
    }
}

fn wait_with_timeout(mut child: Child, timeout: Duration) -> io::Result<RunOutcome> {
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        let polled = child.try_wait();
        if polled.is_err() {
            stop_group(child.id(), "KILL");
        }
        if let Some(status) = polled? {
            break status;
        }
        if !timed_out && started.elapsed() >= timeout {
            timed_out = true;
            stop_group(child.id(), "TERM");
        }
        if timed_out && started.elapsed() >= timeout + GRACE {
            stop_group(child.id(), "KILL");
            break child.wait()?;
        }
        thread::sleep(POLL);
    };
    // A child the launcher left behind still holds the pipes open; without this the readers wait for it forever.
    // The id cannot point at a stranger while any of our group lives. Only when the whole group is already gone can
    // the kernel hand the id to a new process that leads its own group within these milliseconds; we accept that
    // window, since closing it needs pidfd or a cgroup, which the no-unsafe rule and the Mac do not give us here.
    stop_group(child.id(), "KILL");
    Ok(RunOutcome {
        stdout: final_answer(&joined(stdout)),
        stderr: joined(stderr),
        exit_code: status.code(),
        timed_out,
    })
}

fn stop_group(group: u32, signal: &str) {
    // The kill command, not libc: the workspace forbids unsafe code. A group already gone is not an error here.
    let _ = Command::new("kill")
        .args(["-s", signal, "--", &format!("-{group}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn read_all(stream: Option<impl Read + Send + 'static>) -> JoinHandle<String> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut stream) = stream {
            let _ = stream.read_to_end(&mut bytes);
        }
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

fn joined(reader: JoinHandle<String>) -> String {
    reader.join().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str, under: &Path) -> GentleShell {
        GentleShell::new(
            "sh",
            vec!["-c".into(), script.into(), "sh".into()],
            under.to_path_buf(),
        )
    }

    fn scratch(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("utility-codex-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let _ = fs::create_dir_all(&folder);
        folder
    }

    #[test]
    fn the_agent_gets_the_prompt_in_an_empty_folder_without_our_environment_and_the_folder_goes() {
        let under = scratch("empty");
        // cargo sets CARGO_MANIFEST_DIR for every test run; the agent must not see it, as it must not see a key.
        let script = concat!(
            r#"printf '{"type":"message_end","message":{"role":"assistant","content":"#,
            r#"[{"type":"text","text":"%s|%s|%s"}]}}' "$*" "$(ls -A | wc -l)" "#,
            r#""${CARGO_MANIFEST_DIR:-none}""#
        );
        let outcome = shell(script, &under).run("Find X", "low", Duration::from_secs(10));
        assert_eq!(
            outcome.ok().map(|run| (run.stdout, run.exit_code)),
            Some((
                "-- -p --mode json --no-builtin-tools --tools web_search,fetch_content,get_search_content \
                 --no-mcp --no-context-files --no-skills --no-prompt-templates --no-session --thinking low \
                 Find X|0|none"
                    .into(),
                Some(0)
            ))
        );
        assert_eq!(fs::read_dir(&under).map(Iterator::count).ok(), Some(0));
    }

    #[test]
    fn a_child_left_holding_the_output_does_not_outlive_the_run() {
        let under = scratch("leftover");
        let started = Instant::now();
        let outcome =
            shell("sleep 20 & echo x", &under).run("q", "low", Duration::from_millis(500));
        assert_eq!(outcome.ok().map(|run| run.exit_code), Some(Some(0)));
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_run_past_its_timeout_is_stopped_with_its_children() {
        let under = scratch("timeout");
        let started = Instant::now();
        let outcome = shell("sleep 30 & wait", &under).run("q", "low", Duration::from_millis(300));
        assert_eq!(
            outcome.ok().map(|run| (run.timed_out, run.exit_code)),
            Some((true, None))
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_failing_agent_keeps_its_exit_code_and_stderr() {
        let under = scratch("fail");
        let outcome =
            shell("echo broke >&2; exit 4", &under).run("q", "low", Duration::from_secs(10));
        assert_eq!(
            outcome.ok().map(|run| (run.stderr, run.exit_code)),
            Some(("broke\n".into(), Some(4)))
        );
    }
}
