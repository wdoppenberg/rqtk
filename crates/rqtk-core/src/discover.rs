//! Finding requirement trees: the one a command runs in, and the ones nested inside a tree.
//!
//! Without `--repo-root`, a command runs in the nearest tree at or above the working
//! directory. The search goes no higher than the top of the git working tree, or outside git
//! [`MAX_LEVELS`] levels and never as far as the home directory, so a stray `.rqtk/`
//! elsewhere is never picked up.

use crate::repository::CONFIG_PATH;
use std::path::{Path, PathBuf};

/// How many directories above the working directory the search goes outside git.
pub const MAX_LEVELS: usize = 16;

/// Whether `dir` holds a requirement tree (`.rqtk/config.toml`).
pub fn is_tree(dir: &Path) -> bool {
    dir.join(CONFIG_PATH).is_file()
}

/// The nearest tree at or above `start`. The path returned is `start` joined with `..` as
/// often as needed, so a relative `start` gives a relative path.
pub fn find_tree(start: &Path) -> Option<PathBuf> {
    search_dirs(start).into_iter().find(|dir| is_tree(dir))
}

/// The directories to search from `start`, nearest first: up to and including the top of
/// the git working tree, or outside git at most [`MAX_LEVELS`] above `start` and none at or
/// above the home directory.
fn search_dirs(start: &Path) -> Vec<PathBuf> {
    let Ok(absolute) = std::path::absolute(start) else {
        return vec![start.to_path_buf()];
    };
    let ancestors: Vec<&Path> = absolute.ancestors().collect();
    let git_top = ancestors.iter().position(|dir| dir.join(".git").exists());
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let mut dirs = Vec::new();
    let mut dir = start.to_path_buf();
    for (level, ancestor) in ancestors.iter().enumerate() {
        match git_top {
            Some(top) if level > top => break,
            None if level > MAX_LEVELS => break,
            None if level > 0 && home.as_deref() == Some(*ancestor) => break,
            _ => {}
        }
        dirs.push(dir.clone());
        dir = if dir == Path::new(".") {
            PathBuf::from("..")
        } else {
            dir.join("..")
        };
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree(dir: &Path) {
        fs::create_dir_all(dir.join(".rqtk")).unwrap();
        fs::write(dir.join(CONFIG_PATH), "schema_version = 1\n").unwrap();
    }

    #[test]
    fn search_stops_at_the_git_top() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("outer/repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(repo.join("a/b")).unwrap();
        tree(&dir.path().join("outer"));
        assert_eq!(find_tree(&repo.join("a/b")), None);
        tree(&repo);
        assert_eq!(find_tree(&repo.join("a/b")), Some(repo.join("a/b/../..")));
    }

    #[test]
    fn search_outside_git_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        // Only meaningful when the temporary directory is outside every git repository.
        if dir.path().ancestors().any(|a| a.join(".git").exists()) {
            return;
        }
        tree(dir.path());
        let too_deep: PathBuf = std::iter::repeat_n("d", MAX_LEVELS + 1).collect();
        fs::create_dir_all(dir.path().join(&too_deep)).unwrap();
        assert_eq!(find_tree(&dir.path().join(&too_deep)), None);
        let deep: PathBuf = std::iter::repeat_n("d", MAX_LEVELS).collect();
        assert!(find_tree(&dir.path().join(&deep)).is_some());
    }

    #[test]
    fn a_relative_start_gives_a_relative_path() {
        assert_eq!(
            search_dirs(Path::new("."))[..2],
            [PathBuf::from("."), PathBuf::from("..")]
        );
    }
}
