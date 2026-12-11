use std::path::PathBuf;
use std::time::Duration;

use utility_codex::Template;

#[derive(Debug, PartialEq, Eq)]
pub struct ResearchArgs {
    pub out: PathBuf,
    pub template: Template,
    pub thinking: String,
    pub timeout: Duration,
    pub question: String,
}

const DEFAULT_TIMEOUT: Duration = Duration::from_mins(15);

impl ResearchArgs {
    /// # Errors
    /// A missing value, an unknown flag or template, no --out, or no question.
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut out = None;
        let mut template = Template::Research;
        let mut thinking = "medium".to_owned();
        let mut timeout = DEFAULT_TIMEOUT;
        let mut words = Vec::new();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let mut value = || rest.next().cloned().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--out" => out = Some(PathBuf::from(value()?)),
                "--template" => {
                    let name = value()?;
                    template =
                        Template::named(&name).ok_or(format!("unknown template {name:?}"))?;
                }
                "--thinking" => thinking = value()?,
                "--timeout-secs" => {
                    let seconds = value()?;
                    timeout = Duration::from_secs(
                        seconds
                            .parse()
                            .map_err(|_| format!("bad --timeout-secs {seconds:?}"))?,
                    );
                }
                flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
                word => words.push(word.to_owned()),
            }
        }
        let question = words.join(" ");
        if question.trim().is_empty() {
            return Err("no question given".into());
        }
        Ok(Self {
            out: out.ok_or("--out FILE is required")?,
            template,
            thinking,
            timeout,
            question,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<ResearchArgs, String> {
        ResearchArgs::parse(&line.split(' ').map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn flags_and_the_question_words_are_read_in_any_order() {
        let args =
            parsed("Is X true? --template fact-check --out a.md --thinking low --timeout-secs 60");
        assert_eq!(
            args,
            Ok(ResearchArgs {
                out: "a.md".into(),
                template: Template::FactCheck,
                thinking: "low".into(),
                timeout: Duration::from_secs(60),
                question: "Is X true?".into()
            })
        );
    }

    #[test]
    fn defaults_are_research_medium_and_fifteen_minutes() {
        let args = parsed("--out a.md why").ok();
        assert_eq!(
            args.map(|args| (args.template, args.thinking, args.timeout)),
            Some((Template::Research, "medium".into(), DEFAULT_TIMEOUT))
        );
    }

    #[test]
    fn bad_lines_are_refused_with_the_reason() {
        let errors: Vec<String> = [
            "why",
            "--out a.md",
            "--out a.md --template web why",
            "--out a.md --fast why",
            "--out",
        ]
        .iter()
        .map(|line| parsed(line).err().unwrap_or_default())
        .collect();
        assert_eq!(
            errors,
            [
                "--out FILE is required",
                "no question given",
                "unknown template \"web\"",
                "unknown flag --fast",
                "--out needs a value"
            ]
        );
    }
}
