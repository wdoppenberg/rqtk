//! Workspaces: several requirement trees in one repository, checked together.
//!
//! A workspace is declared by `.rqtk/workspace.toml` in its top directory. Each member is an
//! ordinary tree; the workspace only says which trees belong together, so `--workspace` can
//! run a command on all of them and check what only shows between them (RQ049, RQ050).
//!
//! This module also finds the tree or workspace a command runs in when no `--repo-root` is
//! given: the nearest one at or above the working directory, searching no higher than the top
//! of the git working tree, or outside git [`MAX_LEVELS`] levels and never above the home
//! directory.

use crate::diagnostic::Diagnostic;
use crate::error::RqtkError;
use crate::repository::{CONFIG_PATH, load_config};
use globset::GlobBuilder;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

/// The workspace file, relative to the workspace's top directory.
pub const WORKSPACE_PATH: &str = ".rqtk/workspace.toml";

/// The schema version of `.rqtk/workspace.toml` this rqtk reads.
pub const WORKSPACE_SCHEMA_VERSION: u32 = 1;

/// How many directories above the working directory the search for a tree goes outside git.
pub const MAX_LEVELS: usize = 16;

/// `.rqtk/workspace.toml`: which trees of the repository form the workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkspaceConfig {
    pub schema_version: u32,
    /// Member trees: directories holding `.rqtk/config.toml`, relative to the workspace's top
    /// directory (`"."` is the top directory itself). An entry may be a glob over path
    /// components (`services/*`); a glob keeps only the directories that are trees, while a
    /// plain path that is not a tree is reported (RQ051).
    #[serde(default)]
    pub members: Vec<String>,
    /// Globs of directories to leave out of `members`, such as test fixture trees.
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// One member tree of a workspace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Member {
    /// `/`-separated, relative to the workspace's top directory; `.` for the top itself.
    pub path: String,
    /// The tree's directory: the workspace root joined with `path`.
    pub dir: PathBuf,
}

/// A workspace with its members resolved.
#[derive(Debug, Clone)]
pub struct Workspace {
    /// The top directory, holding `.rqtk/workspace.toml`.
    pub root: PathBuf,
    pub config: WorkspaceConfig,
    /// Member trees, sorted by path.
    pub members: Vec<Member>,
    /// Problems resolving the members (RQ051), reported against the workspace file.
    pub diagnostics: Vec<Diagnostic>,
}

impl Workspace {
    /// Read `.rqtk/workspace.toml` in `root` and resolve its members.
    pub fn load(root: &Path) -> Result<Self, RqtkError> {
        let path = root.join(WORKSPACE_PATH);
        let text = std::fs::read_to_string(&path).map_err(|source| RqtkError::Io {
            path: path.clone(),
            source,
        })?;
        let config: WorkspaceConfig =
            toml::from_str(&text).map_err(|source| RqtkError::TomlParse {
                path: path.clone(),
                source,
            })?;
        if config.schema_version != WORKSPACE_SCHEMA_VERSION {
            return Err(RqtkError::UnsupportedSchemaVersion {
                path,
                found: config.schema_version,
                supported: WORKSPACE_SCHEMA_VERSION,
            });
        }
        let mut workspace = Self {
            root: root.to_path_buf(),
            config,
            members: Vec::new(),
            diagnostics: Vec::new(),
        };
        workspace.resolve()?;
        Ok(workspace)
    }

    /// The workspace file's path.
    pub fn file(&self) -> PathBuf {
        self.root.join(WORKSPACE_PATH)
    }

    fn resolve(&mut self) -> Result<(), RqtkError> {
        let exclude = globs(&self.config.exclude)?;
        let mut found = BTreeSet::new();
        for entry in &self.config.members {
            let Some(parts) = clean(entry) else {
                self.diagnostics.push(
                    Diagnostic::new(
                        "RQ051",
                        format!(
                            "member `{entry}` must be a relative path inside the workspace, without `..`"
                        ),
                    )
                    .file(self.file()),
                );
                continue;
            };
            if parts.iter().any(|p| is_glob(p)) {
                for path in expand(&self.root, &parts)? {
                    if is_tree(&self.root.join(&path)) {
                        found.insert(path);
                    }
                }
            } else {
                let path = join(&parts);
                if is_tree(&self.root.join(&path)) {
                    found.insert(path);
                } else {
                    self.diagnostics.push(
                        Diagnostic::new(
                            "RQ051",
                            format!("member `{entry}` has no {CONFIG_PATH}; it is not a tree"),
                        )
                        .file(self.file()),
                    );
                }
            }
        }
        self.members = found
            .into_iter()
            .filter(|path| !exclude.is_match(path))
            .map(|path| Member {
                dir: if path == "." {
                    self.root.clone()
                } else {
                    self.root.join(&path)
                },
                path,
            })
            .collect();
        Ok(())
    }

    /// Whether a tree at `path` (relative to the top, `/`-separated) would be a member: an
    /// entry of `members` names or matches it and no `exclude` entry does. Unlike
    /// [`Self::contains`], the tree need not exist yet.
    pub fn covers(&self, path: &str) -> bool {
        let Some(path) = clean(path).map(|p| join(&p)) else {
            return false;
        };
        let named = self.config.members.iter().any(|entry| {
            clean(entry).is_some_and(|parts| {
                let pattern = join(&parts);
                pattern == path
                    || (is_glob(&pattern) && globs(&[pattern]).is_ok_and(|g| g.is_match(&path)))
            })
        });
        named && !globs(&self.config.exclude).is_ok_and(|g| g.is_match(&path))
    }

    /// Whether the members include the tree in `dir`.
    pub fn contains(&self, dir: &Path) -> bool {
        let dir = canonical(dir);
        self.members.iter().any(|m| canonical(&m.dir) == dir)
    }

    /// `dir`, relative to the workspace's top directory and `/`-separated, if it is inside.
    pub fn relative(&self, dir: &Path) -> Option<String> {
        let rel = canonical(dir)
            .strip_prefix(canonical(&self.root))
            .ok()?
            .to_path_buf();
        let path = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        Some(if path.is_empty() { ".".into() } else { path })
    }

    /// Findings that only show between members: two members with one ID prefix (RQ049), a
    /// path source naming a tree that is not a member (RQ050). Members whose configuration
    /// does not load are skipped: their own lint reports that.
    pub fn check(&self) -> Vec<Diagnostic> {
        let mut issues = self.diagnostics.clone();
        let mut prefixes: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for member in &self.members {
            let Ok(config) = load_config(&member.dir.join(CONFIG_PATH)) else {
                continue;
            };
            prefixes
                .entry(config.identification.prefix.clone())
                .or_default()
                .push(&member.path);
            for (alias, source) in &config.interfaces {
                let Some(path) = &source.path else { continue };
                let target = member.dir.join(path);
                if is_tree(&target) && !self.contains(&target) {
                    let shown = self.relative(&target).unwrap_or_else(|| path.clone());
                    issues.push(
                        Diagnostic::new(
                            "RQ050",
                            format!(
                                "member `{}` consumes `{shown}` (interface source `{alias}`), which is not a member, so the workspace never checks it",
                                member.path
                            ),
                        )
                        .file(self.file()),
                    );
                }
            }
        }
        for (prefix, members) in prefixes {
            if members.len() > 1 {
                issues.push(
                    Diagnostic::new(
                        "RQ049",
                        format!(
                            "members {} share the ID prefix `{prefix}`, so their IDs clash",
                            members
                                .iter()
                                .map(|m| format!("`{m}`"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                    )
                    .file(self.file()),
                );
            }
        }
        issues
    }
}

/// Whether `dir` holds a tree.
pub fn is_tree(dir: &Path) -> bool {
    dir.join(CONFIG_PATH).is_file()
}

/// Whether `dir` is a workspace's top directory.
pub fn is_workspace(dir: &Path) -> bool {
    dir.join(WORKSPACE_PATH).is_file()
}

/// What the search from a working directory found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    /// A tree, in this directory.
    Tree(PathBuf),
    /// A workspace's top directory that holds no tree of its own.
    WorkspaceTop(PathBuf),
}

/// The nearest tree at or above `start`, or the workspace top that stopped the search.
/// Returned paths are `start` joined with `..` as often as needed, so a relative `start`
/// gives relative paths.
pub fn find_tree(start: &Path) -> Option<Found> {
    for dir in search_dirs(start) {
        if is_tree(&dir) {
            return Some(Found::Tree(dir));
        }
        if is_workspace(&dir) {
            return Some(Found::WorkspaceTop(dir));
        }
    }
    None
}

/// The nearest workspace top at or above `start`, searched as [`find_tree`] does.
pub fn find_workspace(start: &Path) -> Option<PathBuf> {
    search_dirs(start).into_iter().find(|dir| is_workspace(dir))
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
            None if level > 0 && home.as_deref() == Some(ancestor) => break,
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

/// Every tree below `top`, skipping what git ignores and `.git` itself, as `/`-separated
/// paths relative to `top` (`.` for `top`), sorted.
pub fn find_trees(top: &Path) -> Vec<String> {
    let mut trees = Vec::new();
    let walk = ignore::WalkBuilder::new(top)
        .hidden(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    for entry in walk.flatten() {
        if !entry.file_type().is_some_and(|t| t.is_dir()) || !is_tree(entry.path()) {
            continue;
        }
        let rel = entry.path().strip_prefix(top).unwrap_or(entry.path());
        let path = rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        trees.push(if path.is_empty() { ".".into() } else { path });
    }
    trees.sort();
    trees
}

fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// `entry`'s normal components, or `None` if it is absolute or climbs out with `..`.
fn clean(entry: &str) -> Option<Vec<String>> {
    let path = Path::new(entry);
    let mut parts = Vec::new();
    for c in path.components() {
        match c {
            Component::Normal(p) => parts.push(p.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts)
}

fn join(parts: &[String]) -> String {
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

fn is_glob(part: &str) -> bool {
    part.contains(['*', '?', '[', '{'])
}

/// The directories below `root` that match `parts`, one path component per part.
fn expand(root: &Path, parts: &[String]) -> Result<Vec<String>, RqtkError> {
    let mut paths = vec![Vec::<String>::new()];
    for part in parts {
        let mut next = Vec::new();
        if is_glob(part) {
            let matcher = GlobBuilder::new(part)
                .literal_separator(true)
                .build()
                .map_err(|e| RqtkError::InvalidScanPattern(part.clone(), e.to_string()))?
                .compile_matcher();
            for path in &paths {
                let Ok(entries) = std::fs::read_dir(root.join(path.join("/"))) else {
                    continue;
                };
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|name| name != ".git" && matcher.is_match(name))
                    .collect();
                names.sort();
                for name in names {
                    let mut p = path.clone();
                    p.push(name);
                    next.push(p);
                }
            }
        } else {
            for path in &paths {
                let mut p = path.clone();
                p.push(part.clone());
                next.push(p);
            }
        }
        paths = next;
    }
    Ok(paths.iter().map(|p| join(p)).collect())
}

fn globs(patterns: &[String]) -> Result<globset::GlobSet, RqtkError> {
    let mut set = globset::GlobSetBuilder::new();
    for pattern in patterns {
        let glob = GlobBuilder::new(pattern.trim_end_matches('/'))
            .literal_separator(true)
            .build()
            .map_err(|e| RqtkError::InvalidScanPattern(pattern.clone(), e.to_string()))?;
        set.add(glob);
    }
    set.build()
        .map_err(|e| RqtkError::InvalidScanPattern(patterns.join(", "), e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree(root: &Path, dir: &str, prefix: &str) {
        let d = root.join(dir).join(".rqtk");
        fs::create_dir_all(&d).unwrap();
        fs::write(
            d.join("config.toml"),
            format!("schema_version = 1\n[identification]\nprefix = \"{prefix}\"\n"),
        )
        .unwrap();
    }

    #[test]
    fn clean_refuses_absolute_and_parent_paths() {
        assert_eq!(
            clean("services/*"),
            Some(vec!["services".into(), "*".into()])
        );
        assert_eq!(clean("."), Some(vec![]));
        assert_eq!(clean("../x"), None);
        assert_eq!(clean("/x"), None);
    }

    #[test]
    fn search_stops_at_the_git_top() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("outer/repo");
        fs::create_dir_all(repo.join(".git")).unwrap();
        fs::create_dir_all(repo.join("a/b")).unwrap();
        tree(dir.path(), "outer", "OUT");
        assert_eq!(find_tree(&repo.join("a/b")), None);
        tree(&repo, ".", "IN");
        assert_eq!(
            find_tree(&repo.join("a/b")),
            Some(Found::Tree(repo.join("a/b/../..")))
        );
    }

    #[test]
    fn search_outside_git_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        tree(dir.path(), ".", "TOP");
        let deep: PathBuf = std::iter::repeat_n("d", MAX_LEVELS + 1).collect();
        fs::create_dir_all(dir.path().join(&deep)).unwrap();
        // Outside git (unless the temp dir is inside a repository): 17 levels down is too far.
        if dir.path().ancestors().any(|a| a.join(".git").exists()) {
            return;
        }
        assert_eq!(find_tree(&dir.path().join(&deep)), None);
        let shallow: PathBuf = std::iter::repeat_n("d", MAX_LEVELS).collect();
        assert!(matches!(
            find_tree(&dir.path().join(&shallow)),
            Some(Found::Tree(_))
        ));
    }
}
