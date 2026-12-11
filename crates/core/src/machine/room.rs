/// Ordered from best to worst, so the worst finding of a probe is the largest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Room,
    NoHeavyStart,
    CleanAndDrain,
}

impl Verdict {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Room => "room",
            Self::NoHeavyStart => "no-heavy-start",
            Self::CleanAndDrain => "clean-and-drain",
        }
    }
}

/// What a probe means for the node: the worst verdict, the paths to clean now and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Room {
    pub verdict: Verdict,
    pub clean_now: Vec<String>,
    pub reasons: Vec<String>,
}
