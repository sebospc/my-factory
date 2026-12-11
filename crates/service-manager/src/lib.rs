//! Restarts a component through the OS service manager: systemd user units on Linux, launchd agents on a Mac.
use std::io;
use std::process::Command;

use my_factory_core::ServiceManager;

pub struct SystemServices;

impl ServiceManager for SystemServices {
    type Error = io::Error;

    fn restart(&mut self, unit: &str) -> io::Result<()> {
        succeeded(&mut restart_command(unit)?)
    }
}

#[cfg(target_os = "macos")]
fn restart_command(label: &str) -> io::Result<Command> {
    // kickstart -k stops the agent first when it still runs, so a hung one restarts too.
    let user_id = String::from_utf8_lossy(&run_for_output(Command::new("id").arg("-u"))?)
        .trim()
        .to_owned();
    let mut command = Command::new("launchctl");
    command.args(["kickstart", "-k", &format!("gui/{user_id}/{label}")]);
    Ok(command)
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::unnecessary_wraps)] // the Mac form can fail before it runs anything
fn restart_command(unit: &str) -> io::Result<Command> {
    let mut command = Command::new("systemctl");
    // "--" first: a unit name starting with '-' would be read as an option (-H host).
    command.args(["--user", "restart", "--", unit]);
    Ok(command)
}

fn succeeded(command: &mut Command) -> io::Result<()> {
    run_for_output(command).map(drop)
}

fn run_for_output(command: &mut Command) -> io::Result<Vec<u8>> {
    let output = command.output()?;
    if output.status.success() {
        return Ok(output.stdout);
    }
    Err(io::Error::other(format!(
        "{} said {}: {}",
        command.get_program().to_string_lossy(),
        output.status,
        String::from_utf8_lossy(&output.stderr).trim()
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_fails_gives_its_own_words() {
        let error = succeeded(Command::new("sh").args(["-c", "echo no such unit >&2; exit 5"]))
            .unwrap_err();
        let said = error.to_string();
        assert!(said.contains("exit status: 5"), "{said}");
        assert!(said.ends_with(": no such unit"), "{said}");
        assert!(succeeded(&mut Command::new("true")).is_ok());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_unit_name_is_never_read_as_an_option() {
        let command = restart_command("-H").unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["--user", "restart", "--", "-H"]);
    }
}
