use std::path::{Component, Path, PathBuf};

use crate::folders::FolderError;

/// The only folders cleanup may touch: strictly inside one of these roots (worktrees, build drives, temp). Source,
/// home folders, the board, backups and secrets are never under a root, so no rule has to list them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupRoots {
    roots: Vec<PathBuf>,
}

impl CleanupRoots {
    /// # Errors
    /// When a root is not a plain absolute path or is the file system's root itself.
    pub fn new(roots: Vec<PathBuf>) -> Result<Self, FolderError> {
        for root in &roots {
            plain_absolute(root)?;
            if root.parent().is_none() {
                return Err(outside(root, "/ can not be a cleanup root"));
            }
        }
        Ok(Self { roots })
    }

    /// Checks the words of the path only. The caller resolves links first, so a link can not lead out of a root.
    ///
    /// # Errors
    /// When `path` is not strictly inside a root.
    pub fn allows(&self, path: &Path) -> Result<(), FolderError> {
        plain_absolute(path)?;
        if self
            .roots
            .iter()
            .any(|root| path.starts_with(root) && path != root)
        {
            Ok(())
        } else {
            Err(outside(path, "not inside a cleanup root"))
        }
    }
}

fn plain_absolute(path: &Path) -> Result<(), FolderError> {
    if !path.is_absolute() {
        return Err(outside(path, "not an absolute path"));
    }
    // "/root/a/../../home" starts with "/root" word by word but is not inside it.
    if path.components().any(|part| part == Component::ParentDir) {
        return Err(outside(path, "it has .. in it"));
    }
    Ok(())
}

fn outside(path: &Path, why: &'static str) -> FolderError {
    FolderError::OutsideRoots {
        path: path.display().to_string(),
        why,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> CleanupRoots {
        CleanupRoots::new(vec!["/mnt/worktrees".into(), "/mnt/build/".into()]).unwrap()
    }

    #[test]
    fn a_folder_inside_a_root_may_be_cleaned() {
        for path in ["/mnt/worktrees/t1", "/mnt/build/a/target", "/mnt/build/a/"] {
            assert_eq!(roots().allows(Path::new(path)), Ok(()), "{path}");
        }
    }

    #[test]
    fn a_root_itself_its_parents_its_lookalikes_and_escapes_may_not() {
        for path in [
            "/mnt/worktrees",
            "/mnt/worktrees/",
            "/mnt",
            "/",
            "/mnt/worktrees-old/t1",
            "/mnt/worktrees/../home",
            "mnt/worktrees/t1",
            "/mnt/source/t1",
        ] {
            assert!(roots().allows(Path::new(path)).is_err(), "{path}");
        }
    }

    #[test]
    fn a_root_must_be_plain_absolute_and_not_slash() {
        for root in ["/", "relative", "/mnt/../home"] {
            assert!(CleanupRoots::new(vec![root.into()]).is_err(), "{root}");
        }
    }
}
