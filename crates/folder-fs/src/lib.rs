//! `FolderDisk` on the local file system.
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use my_factory_core::FolderDisk;

pub struct FsFolders;

impl FolderDisk for FsFolders {
    type Error = io::Error;

    fn resolve(&self, path: &Path) -> io::Result<Option<PathBuf>> {
        match fs::canonicalize(path) {
            Ok(real) => Ok(Some(real)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    // A plain loop: a build folder holds 100k files, and a stack of folders still to read keeps it flat.
    fn size_bytes(&self, path: &Path) -> io::Result<u64> {
        let mut total = 0_u64;
        let mut folders = vec![path.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let meta = fs::symlink_metadata(&folder)?;
            if !meta.is_dir() {
                total = total.saturating_add(meta.len());
                continue;
            }
            for entry in fs::read_dir(&folder)? {
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    folders.push(entry.path());
                } else {
                    total = total.saturating_add(entry.metadata()?.len());
                }
            }
        }
        Ok(total)
    }

    fn remove(&mut self, path: &Path) -> io::Result<()> {
        // remove_dir_all never follows a link it meets; the top itself is checked so a link there goes alone.
        if fs::symlink_metadata(path)?.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mf-folder-fs-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    #[test]
    fn a_folder_counts_its_files_and_not_what_its_links_point_to() {
        let base = scratch("size");
        let tree = base.join("tree");
        let outside = base.join("outside");
        fs::create_dir_all(tree.join("a/b")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(tree.join("one"), [0_u8; 1000]).unwrap();
        fs::write(tree.join("a/b/two"), [0_u8; 24]).unwrap();
        fs::write(outside.join("big"), vec![0_u8; 100_000]).unwrap();
        std::os::unix::fs::symlink(&outside, tree.join("a/link")).unwrap();

        let bytes = FsFolders.size_bytes(&tree).unwrap();

        let link_bytes = fs::symlink_metadata(tree.join("a/link")).unwrap().len();
        assert_eq!(bytes, 1024 + link_bytes);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn removing_a_folder_leaves_what_its_links_point_to() {
        let base = scratch("remove");
        let tree = base.join("tree");
        let outside = base.join("outside");
        fs::create_dir_all(tree.join("a")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep"), "kept").unwrap();
        std::os::unix::fs::symlink(&outside, tree.join("a/link")).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("top-link")).unwrap();

        FsFolders.remove(&tree).unwrap();
        FsFolders.remove(&base.join("top-link")).unwrap();

        assert!(!tree.exists());
        assert!(!base.join("top-link").exists());
        assert_eq!(fs::read_to_string(outside.join("keep")).unwrap(), "kept");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_link_resolves_to_its_target_and_a_missing_path_to_none() {
        let base = scratch("resolve");
        fs::create_dir_all(base.join("real")).unwrap();
        std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
        assert_eq!(
            FsFolders.resolve(&base.join("link")).unwrap(),
            Some(base.join("real"))
        );
        assert_eq!(FsFolders.resolve(&base.join("none")).unwrap(), None);
        fs::remove_dir_all(&base).unwrap();
    }
}
