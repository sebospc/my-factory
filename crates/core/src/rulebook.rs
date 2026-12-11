use thiserror::Error;

/// How a rule is proven to hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckKind {
    /// Blocks an action before it happens.
    Guard,
    /// Measures a state on a schedule.
    Probe,
    /// Runs in the gate.
    Test,
    /// Allowed, ask lead, ask owner or off, per action and role.
    Policy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub kind: CheckKind,
    pub name: String,
    pub runs_on: String,
}

/// One owner rule. A rule with no check shows as "no check" until it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub source: String,
    pub text: String,
    pub check: Option<Check>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RulebookError {
    #[error("line {line}: expected id, source, rule and check separated by tabs")]
    Shape { line: usize },
    #[error("line {line}: check {check:?} is not kind:name@where, or - for none")]
    Check { line: usize, check: String },
    #[error("line {line}: rule id {id} is already on line {first}")]
    Duplicate {
        line: usize,
        id: String,
        first: usize,
    },
}

/// Every rule of a project, read from its rulebook file.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    pub rules: Vec<Rule>,
}

impl Inventory {
    /// Reads one rule per line: `id<TAB>source<TAB>rule<TAB>check`, where check is `kind:name@where` or `-`.
    /// Blank lines and lines starting with `#` are skipped.
    ///
    /// # Errors
    /// On the first line that does not have that shape, or an id used twice.
    pub fn parse(text: &str) -> Result<Self, RulebookError> {
        let mut rules: Vec<Rule> = Vec::new();
        let mut first_line_of = std::collections::HashMap::new();
        for (index, raw) in text.lines().enumerate() {
            let line = index + 1;
            if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
                continue;
            }
            let fields: Vec<&str> = raw.split('\t').map(str::trim).collect();
            let [id, source, rule_text, check] = fields.as_slice() else {
                return Err(RulebookError::Shape { line });
            };
            if id.is_empty() || rule_text.is_empty() {
                return Err(RulebookError::Shape { line });
            }
            if let Some(first) = first_line_of.insert((*id).to_owned(), line) {
                return Err(RulebookError::Duplicate {
                    line,
                    id: (*id).to_owned(),
                    first,
                });
            }
            rules.push(Rule {
                id: (*id).to_owned(),
                source: (*source).to_owned(),
                text: (*rule_text).to_owned(),
                check: parse_check(check, line)?,
            });
        }
        Ok(Self { rules })
    }

    pub fn without_check(&self) -> impl Iterator<Item = &Rule> {
        self.rules.iter().filter(|rule| rule.check.is_none())
    }

    /// The inventory's daily line, then one line per rule that has no check yet.
    #[must_use]
    pub fn report(&self) -> String {
        let missing: Vec<&Rule> = self.without_check().collect();
        let mut report = format!(
            "rulebook: {} rules, {} have a check, {} have none\n",
            self.rules.len(),
            self.rules.len() - missing.len(),
            missing.len()
        );
        report.extend(
            missing
                .iter()
                .map(|rule| format!("no check: {} {} ({})\n", rule.id, rule.text, rule.source)),
        );
        report
    }
}

/// `Ok(None)` for `-`, a rule that has no check yet.
fn parse_check(field: &str, line: usize) -> Result<Option<Check>, RulebookError> {
    let malformed = || RulebookError::Check {
        line,
        check: field.to_owned(),
    };
    if field == "-" {
        return Ok(None);
    }
    let (kind, rest) = field.split_once(':').ok_or_else(malformed)?;
    let (name, runs_on) = rest.split_once('@').ok_or_else(malformed)?;
    let kind = match kind {
        "guard" => CheckKind::Guard,
        "probe" => CheckKind::Probe,
        "test" => CheckKind::Test,
        "policy" => CheckKind::Policy,
        _ => return Err(malformed()),
    };
    if name.is_empty() || runs_on.is_empty() {
        return Err(malformed());
    }
    Ok(Some(Check {
        kind,
        name: name.to_owned(),
        runs_on: runs_on.to_owned(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOOK: &str = "# id\tsource\trule\tcheck\n\
        mac-trace\towner 2026-11-24\tThe Mac keeps nothing over 2 days\tprobe:mac-age@mac\n\
        \n\
        one-ticket\tteam rule\tOne ticket in progress per seat\t-\n\
        no-delete-asks\towner 2026-12-10\tNo delete questions\tguard:ask-gate@foreman\n";

    #[test]
    fn rules_with_and_without_a_check_are_counted_and_the_missing_ones_named() {
        let inventory = Inventory::parse(BOOK).unwrap();
        assert_eq!(3, inventory.rules.len());
        assert_eq!(
            Some(Check {
                kind: CheckKind::Probe,
                name: "mac-age".into(),
                runs_on: "mac".into()
            }),
            inventory.rules[0].check
        );
        assert_eq!(
            "rulebook: 3 rules, 2 have a check, 1 have none\n\
             no check: one-ticket One ticket in progress per seat (team rule)\n",
            inventory.report()
        );
    }

    #[test]
    fn every_check_kind_is_read() {
        for (word, kind) in [
            ("guard", CheckKind::Guard),
            ("probe", CheckKind::Probe),
            ("test", CheckKind::Test),
            ("policy", CheckKind::Policy),
        ] {
            let inventory = Inventory::parse(&format!("r\ts\ttext\t{word}:n@pc\n")).unwrap();
            assert_eq!(
                Some(kind),
                inventory.rules[0].check.as_ref().map(|check| check.kind),
                "{word}"
            );
        }
    }

    #[test]
    fn a_bad_line_says_which_line_and_why() {
        assert_eq!(
            Err(RulebookError::Shape { line: 2 }),
            Inventory::parse("a\ts\tt\t-\nonly\tthree\tfields\n")
        );
        assert_eq!(
            Err(RulebookError::Shape { line: 1 }),
            Inventory::parse("\ts\tt\t-\n"),
            "blank id"
        );
        assert_eq!(
            Err(RulebookError::Shape { line: 1 }),
            Inventory::parse("a\ts\t\t-\n"),
            "blank rule"
        );
        for bad in ["guard", "guard:name", "magic:n@pc", "guard:@pc", "guard:n@"] {
            assert_eq!(
                Err(RulebookError::Check {
                    line: 1,
                    check: bad.into()
                }),
                Inventory::parse(&format!("a\ts\tt\t{bad}\n")),
                "{bad}"
            );
        }
        assert_eq!(
            Err(RulebookError::Duplicate {
                line: 3,
                id: "a".into(),
                first: 1
            }),
            Inventory::parse("a\ts\tt\t-\nb\ts\tt\t-\na\ts\tt\t-\n")
        );
    }
}
