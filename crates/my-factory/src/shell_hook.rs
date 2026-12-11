use std::fs::{self, File};
use std::io;
use std::path::PathBuf;
use std::process::Command;

use my_factory_core::PreToolHook;
use my_factory_core::calls::HookAnswer;

/// The hook under replay, run through sh exactly as the agent CLI runs a hook command.
pub struct ShellHook {
    pub command: String,
    /// The call goes to the hook's stdin from this file, not a pipe: a hook that answers before reading a big
    /// input can then never leave both sides waiting.
    pub input_file: PathBuf,
}

impl PreToolHook for ShellHook {
    type Error = io::Error;

    fn ask(&mut self, hook_json: &str, now_unix_ms: i64) -> io::Result<HookAnswer> {
        fs::write(&self.input_file, hook_json)?;
        let output = Command::new("sh")
            .args(["-c", &self.command])
            .env("MY_FACTORY_REPLAY", "1")
            .env("MY_FACTORY_NOW", now_unix_ms.to_string())
            .stdin(File::open(&self.input_file)?)
            .output()?;
        Ok(HookAnswer::read(
            output.status.code(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        ))
    }
}

#[cfg(test)]
mod tests {
    use my_factory_core::calls::Decision;

    use super::*;

    #[test]
    fn the_hook_learns_it_is_a_replay_and_its_time() {
        let input_file =
            std::env::temp_dir().join(format!("my-factory-hook-{}", std::process::id()));
        let mut hook = ShellHook {
            command: r#"read input; [ "$MY_FACTORY_REPLAY" = 1 ] && [ "$MY_FACTORY_NOW" = 42 ] && [ "$input" = '{"a":1}' ] && { echo "[t.ok] seen" >&2; exit 2; }; exit 0"#.to_owned(),
            input_file: input_file.clone(),
        };
        let answer = hook.ask(r#"{"a":1}"#, 42).unwrap();
        assert_eq!((Decision::Deny, "t.ok"), (answer.decision, answer.rule()));
        assert_eq!(
            Decision::Allow,
            hook.ask(r#"{"a":2}"#, 42).unwrap().decision
        );
        fs::remove_file(input_file).unwrap();
    }
}
