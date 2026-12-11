/// Free disk at a job's start minus the least free seen while it ran. Other work on the same drive counts too, which
/// only makes the number safer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiskPeak {
    start_free_gb: f64,
    least_free_gb: f64,
}

impl DiskPeak {
    #[must_use]
    pub fn new(start_free_gb: f64) -> Self {
        Self {
            start_free_gb,
            least_free_gb: start_free_gb,
        }
    }

    pub fn observe(&mut self, free_gb: f64) {
        // f64::min skips a NaN reading instead of keeping it.
        self.least_free_gb = self.least_free_gb.min(free_gb);
    }

    #[must_use]
    pub fn taken_gb(&self) -> f64 {
        self.start_free_gb - self.least_free_gb
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_peak_is_the_deepest_drop_not_the_last_reading() {
        let mut peak = DiskPeak::new(28.0);
        for free_gb in [25.0, 11.8, 20.0, f64::NAN, 26.0] {
            peak.observe(free_gb);
        }
        assert!((peak.taken_gb() - 16.2).abs() < 1e-9);
    }

    #[test]
    fn a_job_that_freed_room_took_nothing() {
        let mut peak = DiskPeak::new(28.0);
        peak.observe(30.0);
        assert!(peak.taken_gb().abs() < f64::EPSILON);
    }
}
