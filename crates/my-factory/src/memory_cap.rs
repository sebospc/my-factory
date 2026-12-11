//! A job's memory cap, kept by a systemd user scope: when the job goes over it, the kernel kills only the job, not
//! the session or the emulator next to it (PC 2026-12-11: swap 15.5 of 15.5 GB used, builds had no cap).
use std::path::Path;

/// `systemd-run --user` finds the user's service manager through this; the job's cleared environment drops it.
pub const USER_BUS_VARIABLE: &str = "XDG_RUNTIME_DIR";
const SCOPE_RUNNER: &str = "systemd-run";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryCap {
    pub memory_max_gb: u32,
    pub swap_max_gb: u32,
}

impl MemoryCap {
    /// The scope runs the job in this same process, so its pid and process group stay the ones the runner stops.
    pub fn scoped(self, argv: &[String]) -> Vec<String> {
        [
            SCOPE_RUNNER,
            "--user",
            "--scope",
            "--quiet",
            "--collect",
            "-p",
            &format!("MemoryMax={}G", self.memory_max_gb),
            "-p",
            &format!("MemorySwapMax={}G", self.swap_max_gb),
            // By default the kernel kills only the biggest process; cargo then exits with its own 101 and the cap
            // looks like a build failure. Killing the whole scope ends the job with 125.
            "-p",
            "OOMPolicy=kill",
            "--",
        ]
        .into_iter()
        .map(String::from)
        .chain(argv.iter().cloned())
        .collect()
    }
}

/// A Mac has no systemd: there the cap waits for the memory watchdog, and the job runs without it.
pub fn scopes_available(search_path: Option<&std::ffi::OsStr>) -> bool {
    search_path.is_some_and(|dirs| {
        std::env::split_paths(dirs).any(|dir| Path::new(&dir).join(SCOPE_RUNNER).is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_capped_job_runs_inside_a_scope_with_both_limits_and_its_own_argv_last() {
        let argv: Vec<String> = ["cargo", "build", "--", "-p"].map(String::from).into();
        let cap = MemoryCap {
            memory_max_gb: 8,
            swap_max_gb: 2,
        };
        assert_eq!(
            cap.scoped(&argv),
            [
                "systemd-run",
                "--user",
                "--scope",
                "--quiet",
                "--collect",
                "-p",
                "MemoryMax=8G",
                "-p",
                "MemorySwapMax=2G",
                "-p",
                "OOMPolicy=kill",
                "--",
                "cargo",
                "build",
                "--",
                "-p",
            ]
        );
    }

    #[test]
    fn scopes_are_found_only_where_the_search_path_holds_systemd_run() {
        let dir = std::env::temp_dir().join(format!("mf-scope-runner-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = std::env::join_paths([Path::new("/mnt/no/such/dir"), &dir]).unwrap();
        assert!(!scopes_available(Some(&path)));
        std::fs::write(dir.join(SCOPE_RUNNER), "").unwrap();
        assert!(scopes_available(Some(&path)));
        assert!(!scopes_available(None));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
