use thiserror::Error;

pub const PHASES_KIND: &str = "job.phases";

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PhaseMarksError {
    #[error("a phase needs a name and a text to wait for, as NAME=TEXT")]
    Blank,
    #[error("the phase {0} is given twice")]
    Twice(String),
}

/// When a job first printed each phase's text, in ms since the job started: where a long job's time goes (Mac test
/// job 2026-12-11: 694 s, of it 49 s build and 188 s fixed floor, read back by hand from kept logs).
#[derive(Debug)]
pub struct PhaseMarks {
    phases: Vec<Phase>,
    /// The end of each stream's last chunk, so a text cut across two chunks is still found; one per stream, so the
    /// two streams never join into a false match.
    tails: [Vec<u8>; 2],
    tail_bytes: usize,
}

#[derive(Debug)]
struct Phase {
    name: String,
    text: Vec<u8>,
    first_seen_ms: Option<u64>,
}

impl PhaseMarks {
    /// # Errors
    /// When a name or a text is blank, or a name is given twice.
    pub fn new(name_and_text: &[(String, String)]) -> Result<Self, PhaseMarksError> {
        let mut phases: Vec<Phase> = Vec::with_capacity(name_and_text.len());
        for (name, text) in name_and_text {
            let name = name.trim();
            if name.is_empty() || text.is_empty() {
                return Err(PhaseMarksError::Blank);
            }
            if phases.iter().any(|phase| phase.name == name) {
                return Err(PhaseMarksError::Twice(name.to_owned()));
            }
            phases.push(Phase {
                name: name.to_owned(),
                text: text.as_bytes().to_vec(),
                first_seen_ms: None,
            });
        }
        let longest = phases
            .iter()
            .map(|phase| phase.text.len())
            .max()
            .unwrap_or(1);
        Ok(Self {
            phases,
            tails: [Vec::new(), Vec::new()],
            tail_bytes: longest - 1,
        })
    }

    pub fn see(&mut self, from_stderr: bool, chunk: &[u8], since_start_ms: u64) {
        if self
            .phases
            .iter()
            .all(|phase| phase.first_seen_ms.is_some())
        {
            return;
        }
        let tail = &mut self.tails[usize::from(from_stderr)];
        tail.extend_from_slice(chunk);
        for phase in self
            .phases
            .iter_mut()
            .filter(|phase| phase.first_seen_ms.is_none())
        {
            if tail
                .windows(phase.text.len())
                .any(|window| window == phase.text)
            {
                phase.first_seen_ms = Some(since_start_ms);
            }
        }
        let cut = tail.len().saturating_sub(self.tail_bytes);
        tail.drain(..cut);
    }

    /// "testing at 49.0 s, launch not seen, end at 694.2 s", in the order the phases were given.
    #[must_use]
    pub fn summary(&self, end_ms: u64) -> String {
        self.phases
            .iter()
            .map(|phase| match phase.first_seen_ms {
                Some(ms) => format!("{} at {}", phase.name, seconds(ms)),
                None => format!("{} not seen", phase.name),
            })
            .chain([format!("end at {}", seconds(end_ms))])
            .collect::<Vec<_>>()
            .join(", ")
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.phases.is_empty()
    }
}

fn seconds(ms: u64) -> String {
    format!("{}.{} s", ms / 1000, ms % 1000 / 100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marks(pairs: &[(&str, &str)]) -> PhaseMarks {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
            .collect();
        PhaseMarks::new(&owned).unwrap()
    }

    #[test]
    fn each_phase_keeps_the_time_its_text_first_showed() {
        let mut phases = marks(&[("testing", "Testing started"), ("launch", "Launch")]);
        phases.see(false, b"Build ok\nTesting started\n", 49_050);
        phases.see(false, b"Testing started again\n", 60_000);
        phases.see(true, b"Launch clone 1\n", 143_999);
        assert_eq!(
            phases.summary(694_210),
            "testing at 49.0 s, launch at 143.9 s, end at 694.2 s"
        );
    }

    #[test]
    fn a_text_cut_across_two_chunks_of_one_stream_is_found_when_its_end_comes() {
        let mut phases = marks(&[("testing", "Testing started")]);
        // All but the last byte first: the longest cut a kept tail must still bridge.
        phases.see(false, b"... Testing starte", 1_000);
        phases.see(false, b"d\n", 2_000);
        assert_eq!(phases.summary(3_000), "testing at 2.0 s, end at 3.0 s");
    }

    #[test]
    fn halves_on_two_streams_are_no_match() {
        let mut phases = marks(&[("testing", "Testing started")]);
        phases.see(false, b"Testing st", 1_000);
        phases.see(true, b"arted", 2_000);
        assert_eq!(phases.summary(3_000), "testing not seen, end at 3.0 s");
    }

    #[test]
    fn a_long_job_output_keeps_only_a_short_tail() {
        let mut phases = marks(&[("done", "all done")]);
        phases.see(false, &vec![b'x'; 100_000], 1);
        assert_eq!(phases.tails[0].len(), "all done".len() - 1);
        phases.see(false, b"all done", 2);
        assert_eq!(phases.summary(5), "done at 0.0 s, end at 0.0 s");
    }

    #[test]
    fn a_blank_or_repeated_phase_is_refused() {
        for pairs in [
            vec![("", "x")],
            vec![(" ", "x")],
            vec![("a", "")],
            vec![("a", "x"), (" a ", "y")],
        ] {
            let owned: Vec<(String, String)> = pairs
                .iter()
                .map(|(name, text)| ((*name).to_owned(), (*text).to_owned()))
                .collect();
            assert!(PhaseMarks::new(&owned).is_err(), "{pairs:?}");
        }
    }
}
