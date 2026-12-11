use thiserror::Error;

use super::JobPeak;

/// Only peaks this recent count: one bad run must not hold a kind of job back for good.
pub const PEAKS_COUNT_FOR_MS: i64 = 24 * 60 * 60 * 1000;

/// A job starts only while free disk minus the largest peak a job of its kind took in the last 24 hours stays at
/// `leave_free_gb` or more: one iOS test run took the Mac from 28 to 11.8 GB free, so a second one could fail half
/// way. The check runs once, when a job asks to start; a running job is never stopped by it.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakRule {
    leave_free_gb: f64,
    peaks: Vec<JobPeak>,
}

#[derive(Debug, Error, PartialEq)]
pub enum PeakRuleError {
    #[error("the room to leave {0} GB must be a number of GB, zero or more")]
    LeaveFree(f64),
}

#[derive(Debug, Error, PartialEq)]
#[error(
    "{free_gb:.1} GB free and a {kind} job took up to {largest_peak_gb:.1} GB in the last 24 hours, which would \
     leave under {leave_free_gb} GB: no {kind} job starts until room is freed"
)]
pub struct PeakRefusal {
    pub kind: String,
    pub free_gb: f64,
    pub largest_peak_gb: f64,
    pub leave_free_gb: f64,
}

impl PeakRule {
    /// `read_back` are the peaks from the record of past jobs, so a restart keeps them.
    ///
    /// # Errors
    /// When `leave_free_gb` is negative or not a number: NaN compares false with everything, so the rule would
    /// refuse every job.
    pub fn new(
        leave_free_gb: f64,
        read_back: impl IntoIterator<Item = JobPeak>,
        now_unix_ms: i64,
    ) -> Result<Self, PeakRuleError> {
        if !(leave_free_gb.is_finite() && leave_free_gb >= 0.0) {
            return Err(PeakRuleError::LeaveFree(leave_free_gb));
        }
        let mut rule = Self {
            leave_free_gb,
            peaks: Vec::new(),
        };
        for peak in read_back {
            rule.record(peak, now_unix_ms);
        }
        Ok(rule)
    }

    /// Drops peaks that no longer count at `now_unix_ms`, never at the new peak's own stamp: one peak stamped ahead
    /// would drop every real one.
    pub fn record(&mut self, peak: JobPeak, now_unix_ms: i64) {
        // A NaN peak would hide every real one from the largest.
        if !peak.taken_gb.is_finite() {
            return;
        }
        self.peaks.push(peak);
        self.peaks.retain(|kept| counts_at(kept, now_unix_ms));
    }

    #[must_use]
    pub fn largest_peak_gb(&self, kind: &str, now_unix_ms: i64) -> f64 {
        self.peaks
            .iter()
            .filter(|peak| peak.kind == kind && counts_at(peak, now_unix_ms))
            .map(|peak| peak.taken_gb)
            .fold(0.0, f64::max)
    }

    /// # Errors
    /// When a job of `kind` could leave less than `leave_free_gb` free; a NaN reading refuses too.
    pub fn admits(&self, kind: &str, free_gb: f64, now_unix_ms: i64) -> Result<(), PeakRefusal> {
        let largest_peak_gb = self.largest_peak_gb(kind, now_unix_ms);
        if free_gb - largest_peak_gb >= self.leave_free_gb {
            return Ok(());
        }
        Err(PeakRefusal {
            kind: kind.to_owned(),
            free_gb,
            largest_peak_gb,
            leave_free_gb: self.leave_free_gb,
        })
    }
}

/// A peak stamped after `now` still counts: a clock stepping back must not free room that was never freed.
fn counts_at(peak: &JobPeak, now_unix_ms: i64) -> bool {
    now_unix_ms.saturating_sub(peak.at_unix_ms) < PEAKS_COUNT_FOR_MS
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: i64 = 60 * 60 * 1000;

    fn peak(at_unix_ms: i64, kind: &str, taken_gb: f64) -> JobPeak {
        JobPeak {
            at_unix_ms,
            kind: kind.to_owned(),
            taken_gb,
        }
    }

    #[test]
    fn a_job_starts_only_while_its_kinds_largest_peak_leaves_the_room() {
        let rule = PeakRule::new(5.0, [peak(0, "test", 16.0), peak(0, "test", 3.0)], 0).unwrap();
        assert_eq!(rule.admits("test", 21.0, HOUR_MS), Ok(()));
        assert_eq!(
            rule.admits("test", 20.9, HOUR_MS),
            Err(PeakRefusal {
                kind: "test".into(),
                free_gb: 20.9,
                largest_peak_gb: 16.0,
                leave_free_gb: 5.0,
            })
        );
    }

    #[test]
    fn another_kinds_peak_does_not_count() {
        let rule = PeakRule::new(5.0, [peak(0, "test", 16.0)], 0).unwrap();
        assert_eq!(rule.admits("build", 5.0, HOUR_MS), Ok(()));
        assert!(rule.admits("build", 4.9, HOUR_MS).is_err());
    }

    #[test]
    fn a_peak_counts_for_24_hours_and_then_ages_out() {
        let rule = PeakRule::new(5.0, [peak(0, "test", 16.0)], 0).unwrap();
        assert!(rule.admits("test", 10.0, PEAKS_COUNT_FOR_MS - 1).is_err());
        assert_eq!(rule.admits("test", 10.0, PEAKS_COUNT_FOR_MS), Ok(()));
    }

    #[test]
    fn a_peak_from_after_now_still_counts() {
        let rule = PeakRule::new(5.0, [peak(2 * PEAKS_COUNT_FOR_MS, "test", 16.0)], 0).unwrap();
        assert!(rule.admits("test", 10.0, 0).is_err());
    }

    #[test]
    fn peaks_read_back_that_no_longer_count_are_not_kept() {
        let rule = PeakRule::new(5.0, [peak(0, "test", 16.0)], PEAKS_COUNT_FOR_MS).unwrap();
        assert_eq!(rule.peaks, Vec::new());
    }

    #[test]
    fn a_peak_stamped_ahead_drops_no_real_peak() {
        let now = 100 * HOUR_MS;
        let mut rule = PeakRule::new(5.0, [peak(now - HOUR_MS, "build", 16.0)], now).unwrap();
        rule.record(peak(now + 2 * PEAKS_COUNT_FOR_MS, "test", 1.0), now);
        assert!(rule.admits("build", 20.0, now).is_err());
    }

    #[test]
    fn recording_drops_peaks_older_than_the_window_only() {
        let mut rule =
            PeakRule::new(5.0, [peak(0, "test", 16.0), peak(HOUR_MS, "build", 2.0)], 0).unwrap();
        rule.record(peak(PEAKS_COUNT_FOR_MS, "test", 1.0), PEAKS_COUNT_FOR_MS);
        assert_eq!(
            rule.peaks,
            vec![
                peak(HOUR_MS, "build", 2.0),
                peak(PEAKS_COUNT_FOR_MS, "test", 1.0)
            ]
        );
    }

    #[test]
    fn a_peak_that_is_not_a_number_is_skipped_also_when_read_back() {
        let mut rule =
            PeakRule::new(5.0, [peak(0, "test", f64::NAN), peak(0, "test", 16.0)], 0).unwrap();
        rule.record(peak(0, "test", f64::INFINITY), 0);
        assert_eq!(rule.peaks, vec![peak(0, "test", 16.0)]);
    }

    #[test]
    fn a_reading_that_is_not_a_number_refuses() {
        let rule = PeakRule::new(5.0, [], 0).unwrap();
        assert!(rule.admits("test", f64::NAN, 0).is_err());
    }

    #[test]
    fn the_room_to_leave_must_be_a_number_zero_or_more() {
        for leave_free_gb in [-1.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                PeakRule::new(leave_free_gb, [], 0),
                Err(PeakRuleError::LeaveFree(_))
            ));
        }
    }

    #[test]
    fn the_refusal_says_the_numbers() {
        let refusal = PeakRule::new(5.0, [peak(0, "test", 16.2)], 0)
            .unwrap()
            .admits("test", 20.0, 0)
            .unwrap_err();
        assert_eq!(
            refusal.to_string(),
            "20.0 GB free and a test job took up to 16.2 GB in the last 24 hours, which would leave under 5 GB: \
             no test job starts until room is freed"
        );
    }
}
