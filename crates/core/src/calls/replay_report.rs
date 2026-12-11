use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::calls::Comparison;

#[derive(Debug, Default, PartialEq)]
pub struct ReplayReport {
    pub same: usize,
    pub different: Vec<Comparison>,
    pub asked_and_ran: Vec<Comparison>,
    pub unknown: Vec<Comparison>,
}

impl ReplayReport {
    /// Every difference on its own line for review, then the ask-and-ran calls, then counts by deciding rule.
    #[must_use]
    pub fn render(&self) -> String {
        let mut said = String::new();
        for comparison in self.different.iter().chain(&self.asked_and_ran) {
            let _ = writeln!(said, "{}", comparison.line());
        }
        let mut by_rule: BTreeMap<&str, usize> = BTreeMap::new();
        for comparison in &self.different {
            *by_rule.entry(comparison.answer.rule()).or_default() += 1;
        }
        for (rule, count) in by_rule {
            let _ = writeln!(said, "rule {rule}: {count} different");
        }
        let _ = writeln!(
            said,
            "replay: {} same, {} different, {} asked and ran, {} unknown",
            self.same,
            self.different.len(),
            self.asked_and_ran.len(),
            self.unknown.len()
        );
        said
    }
}
