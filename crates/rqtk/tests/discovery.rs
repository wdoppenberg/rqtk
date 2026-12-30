//! Several requirement trees in one repository: finding the tree a command runs in from a
//! subdirectory, and leaving nested trees out of a tree's scan.

use assert_cmd::Command;
use predicates::prelude::*;
use rqtk_macros::verifies;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// `rqtk` run in `dir`, without `--repo-root`.
fn rqtk_in(dir: &Path) -> Command {
    let mut cmd = Command::cargo_bin("rqtk").unwrap();
    cmd.current_dir(dir).env("NO_COLOR", "1");
    cmd
}

fn json(cmd: &mut Command) -> Value {
    let out = cmd.arg("--json").output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// A git repository in a temporary directory.
struct Repo {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Repo {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&root)
            .status()
            .expect("git runs");
        assert!(status.success());
        Self { _dir: dir, root }
    }

    /// A tree in `dir` with ID prefix `prefix` and one System requirement whose activity a
    /// test in the tree verifies.
    fn tree(&self, dir: &str, prefix: &str) -> &Self {
        let tree = self.root.join(dir);
        fs::create_dir_all(&tree).unwrap();
        rqtk_in(&tree)
            .arg("init")
            .assert()
            .success()
            .stderr(predicate::str::contains("not inside a git repository").not());
        let config = tree.join(".rqtk/config.toml");
        let text: String = fs::read_to_string(&config)
            .unwrap()
            .lines()
            .map(|line| {
                if line.starts_with("prefix = ") {
                    format!("prefix = \"{prefix}\"\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        fs::write(&config, text).unwrap();
        rqtk_in(&tree)
            .args([
                "add",
                "--category",
                "SYS",
                "--type",
                "Functional",
                "--title",
                "Boot",
                "--statement",
                "The system shall boot.",
                "--rationale",
                "It has to start.",
                "--criteria",
                "It boots.",
                "--activity",
                "Boot test",
            ])
            .assert()
            .success();
        let tests = tree.join("tests");
        fs::create_dir_all(&tests).unwrap();
        fs::write(
            tests.join("boot.rs"),
            format!(
                "#[{}(\"VA-SYS-0001-01\")]\n#[test]\nfn boots_{}() {{}}\n",
                "verifies",
                prefix.to_lowercase()
            ),
        )
        .unwrap();
        self
    }
}

#[verifies("VA-CORE-0041-01")]
#[test]
fn a_tree_does_not_scan_the_trees_inside_it() {
    let repo = Repo::new();
    repo.tree(".", "TOP").tree("services/billing", "BIL");
    let scan = |dir: &Path| -> Vec<String> {
        let doc = json(rqtk_in(dir).arg("scan"));
        doc["links"]
            .as_array()
            .unwrap_or_else(|| panic!("{doc}"))
            .iter()
            .map(|l| l["path"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(scan(&repo.root), ["tests/boot.rs"]);
    assert_eq!(scan(&repo.root.join("services/billing")), ["tests/boot.rs"]);
    // The outer tree's lint no longer sees the inner tree's annotation (RQ028) at all.
    rqtk_in(&repo.root)
        .arg("lint")
        .assert()
        .stdout(predicate::str::contains("RQ028").not());
}

#[verifies("VA-CORE-0042-01")]
#[test]
fn commands_find_the_nearest_tree_within_the_repository() {
    let repo = Repo::new();
    repo.tree(".", "TOP").tree("services/billing", "BIL");
    let deep = repo.root.join("services/billing/src/handlers");
    fs::create_dir_all(&deep).unwrap();
    let doc = json(rqtk_in(&deep).args(["context", "BIL-SYS-0001"]));
    assert_eq!(doc["requirement"]["id"], "BIL-SYS-0001", "{doc}");
    let doc = json(rqtk_in(&repo.root.join("services")).args(["context", "TOP-SYS-0001"]));
    assert_eq!(doc["requirement"]["id"], "TOP-SYS-0001", "{doc}");

    // The search stops at the top of the git working tree: a tree above it is not used.
    let outer = tempfile::tempdir().unwrap();
    let outer = outer.path().canonicalize().unwrap();
    let inner = outer.join("checkout");
    fs::create_dir_all(inner.join(".git")).unwrap();
    fs::create_dir_all(inner.join("src")).unwrap();
    rqtk_in(&outer).arg("init").assert().success();
    rqtk_in(&inner.join("src"))
        .arg("lint")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("config.toml"));
}

#[test]
fn a_command_outside_every_tree_says_how_to_get_one() {
    let repo = Repo::new();
    rqtk_in(&repo.root)
        .arg("lint")
        .assert()
        .code(3)
        .stderr(predicate::str::contains("Run `rqtk init`"));
}
