/// One thing a slot grants: `heavy`, or `phone-ios` with the labels `phone` and `ios`. A request names labels; its
/// own name counts as one. Two units sharing a label make that label's quantity two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub name: String,
    pub labels: Vec<String>,
}

impl Unit {
    #[must_use]
    pub fn new(name: &str, labels: &[&str]) -> Self {
        Self {
            name: name.to_owned(),
            labels: labels.iter().map(|&label| label.to_owned()).collect(),
        }
    }

    #[must_use]
    pub fn answers(&self, label: &str) -> bool {
        self.name == label || self.labels.iter().any(|own| own == label)
    }
}
