use std::time::Duration;

use crate::{Answer, AskError, Runner, Template};

pub const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// # Errors
/// An unknown thinking level, a run that could not start, timed out, failed, or came back empty.
pub fn ask(
    runner: &impl Runner,
    template: Template,
    question: &str,
    thinking: &str,
    timeout: Duration,
) -> Result<Answer, AskError> {
    if !THINKING_LEVELS.contains(&thinking) {
        return Err(AskError::UnknownThinking(thinking.to_owned()));
    }
    let outcome = runner
        .run(&template.prompt(question), thinking, timeout)
        .map_err(AskError::CouldNotStart)?;
    let log = outcome.stderr;
    if outcome.timed_out {
        return Err(AskError::TimedOut {
            after: timeout,
            log,
        });
    }
    if outcome.exit_code != Some(0) {
        return Err(AskError::Failed {
            exit_code: outcome.exit_code,
            log,
        });
    }
    if outcome.stdout.trim().is_empty() {
        return Err(AskError::EmptyAnswer { log });
    }
    Ok(Answer {
        markdown: outcome.stdout,
        log,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::io;

    use super::*;
    use crate::RunOutcome;

    struct ScriptedRunner {
        outcome: RunOutcome,
        prompts: RefCell<Vec<String>>,
    }

    impl Runner for ScriptedRunner {
        fn run(&self, prompt: &str, _thinking: &str, _timeout: Duration) -> io::Result<RunOutcome> {
            self.prompts.borrow_mut().push(prompt.to_owned());
            Ok(self.outcome.clone())
        }
    }

    fn runner(stdout: &str, exit_code: Option<i32>, timed_out: bool) -> ScriptedRunner {
        let outcome = RunOutcome {
            stdout: stdout.into(),
            stderr: "trace".into(),
            exit_code,
            timed_out,
        };
        ScriptedRunner {
            outcome,
            prompts: RefCell::new(Vec::new()),
        }
    }

    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn a_clean_run_hands_back_the_markdown_and_sent_the_templated_question() {
        let scripted = runner("# Answer\n", Some(0), false);
        let answer = ask(
            &scripted,
            Template::FactCheck,
            "Is water wet?",
            "low",
            MINUTE,
        );
        assert_eq!(
            answer.ok(),
            Some(Answer {
                markdown: "# Answer\n".into(),
                log: "trace".into()
            })
        );
        assert_eq!(
            scripted.prompts.borrow().as_slice(),
            [Template::FactCheck.prompt("Is water wet?")]
        );
    }

    #[test]
    fn a_timeout_a_failure_and_an_empty_answer_are_errors_that_keep_the_log() {
        let cases = [
            runner("half", None, true),
            runner("", Some(3), false),
            runner(" \n", Some(0), false),
        ];
        let errors: Vec<String> = cases
            .iter()
            .map(|scripted| ask(scripted, Template::None, "q", "low", MINUTE))
            .map(|result| {
                result
                    .err()
                    .map_or_default(|error| format!("{error} / {}", error.log()))
            })
            .collect();
        assert_eq!(
            errors,
            [
                "no answer after 60 s, stopped / trace",
                "the agent exited with 3 / trace",
                "the agent exited cleanly with an empty answer / trace"
            ]
        );
    }

    #[test]
    fn an_unknown_thinking_level_never_reaches_the_runner() {
        let scripted = runner("x", Some(0), false);
        assert!(matches!(
            ask(&scripted, Template::None, "q", "huge", MINUTE),
            Err(AskError::UnknownThinking(_))
        ));
        assert!(scripted.prompts.borrow().is_empty());
    }
}
