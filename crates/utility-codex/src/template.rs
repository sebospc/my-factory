/// A few-shot prompt: rules plus two worked examples of the exact answer shape. `None` asks the bare question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Template {
    Research,
    FactCheck,
    DocsLookup,
    ImagePrompt,
    None,
}

const QUESTION_SLOT: &str = "{{question}}";

impl Template {
    pub const NAMES: [&str; 5] = ["research", "fact-check", "docs", "image", "none"];

    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "research" => Some(Self::Research),
            "fact-check" => Some(Self::FactCheck),
            "docs" => Some(Self::DocsLookup),
            "image" => Some(Self::ImagePrompt),
            "none" => Some(Self::None),
            _ => None,
        }
    }

    #[must_use]
    pub fn prompt(self, question: &str) -> String {
        let body = match self {
            Self::Research => include_str!("../templates/research.md"),
            Self::FactCheck => include_str!("../templates/fact_check.md"),
            Self::DocsLookup => include_str!("../templates/docs_lookup.md"),
            Self::ImagePrompt => include_str!("../templates/image_prompt.md"),
            Self::None => return question.to_owned(),
        };
        body.replace(QUESTION_SLOT, question.trim())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_reads_back_and_every_template_carries_the_question_once() {
        for name in Template::NAMES {
            let prompt =
                Template::named(name).map(|template| template.prompt("  Is the sky blue? "));
            let prompt = prompt.unwrap_or_default();
            assert_eq!(prompt.matches("Is the sky blue?").count(), 1, "{name}");
            assert!(!prompt.contains(QUESTION_SLOT), "{name}");
        }
    }

    #[test]
    fn a_bare_question_has_no_rules_and_a_template_has_two_worked_examples() {
        assert_eq!(Template::None.prompt("Why?"), "Why?");
        for template in [
            Template::Research,
            Template::FactCheck,
            Template::DocsLookup,
            Template::ImagePrompt,
        ] {
            assert_eq!(
                template.prompt("Why?").matches("<example>").count(),
                2,
                "{template:?}"
            );
        }
    }

    #[test]
    fn an_unknown_name_is_refused() {
        assert_eq!(Template::named("search"), None);
    }
}
