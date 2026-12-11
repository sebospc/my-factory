//! The command line of `my-factory folder`.
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderAction {
    Lease {
        path: PathBuf,
        holder: String,
        hours: u32,
        why: String,
    },
    Renew {
        path: PathBuf,
        holder: String,
        hours: u32,
    },
    Clean {
        dry_run: bool,
    },
    Show,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FolderOptions {
    pub ledger: PathBuf,
    pub roots: Vec<PathBuf>,
    pub action: FolderAction,
}

impl FolderOptions {
    pub fn parse(words: &[String]) -> Result<Self> {
        let (action, rest) = words
            .split_first()
            .context("folder takes lease, renew, clean or show")?;
        let (mut ledger, mut roots, mut path, mut holder, mut hours, mut why) =
            (None, Vec::new(), None, None, None, None);
        let mut dry_run = false;
        let mut words = rest.iter();
        while let Some(flag) = words.next() {
            if flag == "--dry-run" {
                dry_run = true;
                continue;
            }
            let value = words
                .next()
                .with_context(|| format!("{flag} needs a value"))?
                .clone();
            match flag.as_str() {
                "--ledger" => ledger = Some(value.into()),
                "--root" => roots.push(value.into()),
                "--path" => path = Some(PathBuf::from(value)),
                "--holder" => holder = Some(value),
                "--hours" => {
                    hours = Some(
                        value
                            .parse()
                            .with_context(|| format!("{value} is not whole hours"))?,
                    );
                }
                "--why" => why = Some(value),
                _ => bail!("unknown option {flag}"),
            }
        }
        let (Some(ledger), false) = (ledger, roots.is_empty()) else {
            bail!("folder needs --ledger FILE and at least one --root FOLDER");
        };
        let action = match (action.as_str(), path, holder, hours, why, dry_run) {
            ("lease", Some(path), Some(holder), Some(hours), Some(why), false) => {
                FolderAction::Lease {
                    path,
                    holder,
                    hours,
                    why,
                }
            }
            ("renew", Some(path), Some(holder), Some(hours), None, false) => FolderAction::Renew {
                path,
                holder,
                hours,
            },
            ("clean", None, None, None, None, dry_run) => FolderAction::Clean { dry_run },
            ("show", None, None, None, None, false) => FolderAction::Show,
            _ => bail!(
                "lease needs --path, --holder, --hours and --why; renew --path, --holder and --hours; \
                        clean takes only --dry-run; show nothing more"
            ),
        };
        Ok(Self {
            ledger,
            roots,
            action,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<FolderOptions> {
        FolderOptions::parse(&line.split(' ').map(String::from).collect::<Vec<_>>())
    }

    #[test]
    fn each_action_reads_its_own_options() {
        let lease = parsed("lease --ledger l --root /mnt/a --root /mnt/b --path /mnt/a/t --holder s --hours 2 --why w")
            .unwrap();
        assert_eq!(
            lease.roots,
            [PathBuf::from("/mnt/a"), PathBuf::from("/mnt/b")]
        );
        assert_eq!(
            lease.action,
            FolderAction::Lease {
                path: "/mnt/a/t".into(),
                holder: "s".into(),
                hours: 2,
                why: "w".into()
            }
        );
        assert_eq!(
            parsed("clean --ledger l --root /mnt/a --dry-run")
                .unwrap()
                .action,
            FolderAction::Clean { dry_run: true }
        );
        assert_eq!(
            parsed("clean --ledger l --root /mnt/a").unwrap().action,
            FolderAction::Clean { dry_run: false }
        );
        assert_eq!(
            parsed("renew --ledger l --root /mnt/a --path /mnt/a/t --holder s --hours 1")
                .unwrap()
                .action,
            FolderAction::Renew {
                path: "/mnt/a/t".into(),
                holder: "s".into(),
                hours: 1
            }
        );
        assert_eq!(
            parsed("show --ledger l --root /mnt/a").unwrap().action,
            FolderAction::Show
        );
    }

    #[test]
    fn a_missing_ledger_or_root_a_wrong_mix_or_an_unknown_word_is_refused() {
        for line in [
            "show --root /mnt/a",
            "show --ledger l",
            "lease --ledger l --root /mnt/a --path /mnt/a/t --holder s --hours 2",
            "renew --ledger l --root /mnt/a --path /mnt/a/t --holder s --hours 1 --why w",
            "clean --ledger l --root /mnt/a --path /mnt/a/t",
            "lease --ledger l --root /mnt/a --path /mnt/a/t --holder s --hours 2 --why w --dry-run",
            "renew --ledger l --root /mnt/a --path /mnt/a/t --holder s --hours x",
            "show --ledger l --root /mnt/a --color red",
            "show --ledger l --root",
            "move --ledger l --root /mnt/a",
        ] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
