//! Workspaces: several requirement trees in one repository, listed in
//! `.rqtk/workspace.toml` and checked together with `--workspace`; and finding the tree a
//! command runs in from a subdirectory.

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

    fn write(&self, path: &str, text: &str) -> &Self {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        self
    }

    /// A tree in `dir` with ID prefix `prefix` and one System requirement whose activity a
    /// test in the tree verifies.
    fn tree(&self, dir: &str, prefix: &str) -> &Self {
        let tree = self.root.join(dir);
        fs::create_dir_all(&tree).unwrap();
        rqtk_in(&tree).arg("init").assert().success();
        let config = tree.join(".rqtk/config.toml");
        let text = fs::read_to_string(&config).unwrap();
        let text = regex_prefix(&text, prefix);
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
        let test = format!("boots_{}", prefix.to_lowercase());
        self.write(
            &format!("{dir}/tests/boot.rs"),
            &format!(
                "#[{}(\"VA-SYS-0001-01\")]\n#[test]\nfn {test}() {{}}\n",
                "verifies"
            ),
        )
    }

    fn workspace(&self, toml: &str) -> &Self {
        self.write(
            ".rqtk/workspace.toml",
            &format!("schema_version = 1\n{toml}"),
        )
    }

    /// One JUnit file in which the given tests passed (or failed).
    fn junit(&self, cases: &[(&str, bool)]) -> PathBuf {
        let body: String = cases
            .iter()
            .map(|(name, passed)| {
                if *passed {
                    format!("<testcase classname=\"boot\" name=\"{name}\"/>")
                } else {
                    format!("<testcase classname=\"boot\" name=\"{name}\"><failure/></testcase>")
                }
            })
            .collect();
        let path = self.root.join("junit.xml");
        fs::write(
            &path,
            format!(
                "<?xml version=\"1.0\"?><testsuites><testsuite name=\"t\">{body}</testsuite></testsuites>"
            ),
        )
        .unwrap();
        path
    }
}

/// `text` (a config written by `rqtk init`) with its ID prefix replaced.
fn regex_prefix(text: &str, prefix: &str) -> String {
    text.lines()
        .map(|line| {
            if line.starts_with("prefix = ") {
                format!("prefix = \"{prefix}\"")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

fn codes(doc: &Value) -> Vec<String> {
    let mut codes: Vec<String> = doc["workspace"]["diagnostics"]
        .as_array()
        .or_else(|| doc["diagnostics"].as_array())
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect();
    codes.sort();
    codes
}

fn member_paths(doc: &Value) -> Vec<String> {
    doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["path"].as_str().unwrap().to_owned())
        .collect()
}

// ── members ──────────────────────────────────────────────────────────────────

#[verifies("VA-CORE-0041-01")]
#[verifies("VA-CLI-0052-01")]
#[test]
fn members_resolve_paths_globs_and_excludes() {
    let repo = Repo::new();
    repo.tree(".", "TOP")
        .tree("services/billing", "BIL")
        .tree("services/portal", "PRT")
        .tree("services/fixture", "FIX")
        .write("services/docs/README.md", "not a tree\n")
        .workspace(
            r#"members = [".", "services/*", "libs/missing"]
exclude = ["services/fixture"]
"#,
        );
    let doc = json(rqtk_in(&repo.root).args(["workspace", "list"]));
    assert_eq!(
        member_paths(&doc),
        [".", "services/billing", "services/portal"],
        "{doc}"
    );
    let billing = &doc["members"][1];
    assert_eq!(billing["prefix"], "BIL");
    assert_eq!(billing["project"], "billing");
    // A glob skips directories that are not trees; a plain path that is not one is RQ051.
    assert_eq!(codes(&doc), ["RQ051"], "{doc}");
    assert!(
        doc["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("libs/missing")
    );
    rqtk_in(&repo.root)
        .args(["workspace", "list"])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("services/portal"))
        .stdout(predicate::str::contains("PRT"));
}

// ── scanning ─────────────────────────────────────────────────────────────────

#[verifies("VA-CORE-0042-01")]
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
    // The outer tree's lint no longer sees the inner tree's annotation at all.
    rqtk_in(&repo.root).arg("lint").assert().success();
}

// ── finding the tree ─────────────────────────────────────────────────────────

#[verifies("VA-CORE-0043-01")]
#[test]
fn commands_find_the_nearest_tree_within_the_repository() {
    let repo = Repo::new();
    repo.tree("services/billing", "BIL");
    let deep = repo.root.join("services/billing/src/handlers");
    fs::create_dir_all(&deep).unwrap();
    let doc = json(rqtk_in(&deep).args(["context", "BIL-SYS-0001"]));
    assert_eq!(doc["requirement"]["id"], "BIL-SYS-0001", "{doc}");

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

#[verifies("VA-CLI-0055-01")]
#[test]
fn a_plain_command_at_a_workspace_top_without_a_tree_says_what_to_do() {
    let repo = Repo::new();
    repo.tree("services/billing", "BIL")
        .tree("services/portal", "PRT")
        .workspace(r#"members = ["services/*"]"#);
    rqtk_in(&repo.root)
        .arg("lint")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--workspace"))
        .stderr(predicate::str::contains(
            "services/billing, services/portal",
        ));
}

// ── --workspace ──────────────────────────────────────────────────────────────

#[verifies("VA-SYS-0009-01")]
#[verifies("VA-CLI-0050-01")]
#[test]
fn lint_coverage_and_verify_run_on_every_member() {
    let repo = Repo::new();
    repo.tree("services/billing", "BIL")
        .tree("services/portal", "PRT")
        .workspace(r#"members = ["services/*"]"#);
    let services = repo.root.join("services");

    let lint = json(rqtk_in(&services).args(["lint", "--workspace"]));
    assert_eq!(lint["schema"], "rqtk/workspace-lint/2", "{lint}");
    assert_eq!(member_paths(&lint), ["services/billing", "services/portal"]);
    assert_eq!(lint["members"][0]["result"]["schema"], "rqtk/lint/2");
    assert_eq!(lint["exit_code"], 0);

    // One test run, one results file: each member records the evidence for its own tests.
    let junit = repo.junit(&[("boots_bil", true), ("boots_prt", true)]);
    let verify = json(rqtk_in(&repo.root).args([
        "verify",
        "--workspace",
        "--results",
        junit.to_str().unwrap(),
    ]));
    assert_eq!(verify["exit_code"], 0, "{verify}");
    for member in ["services/billing", "services/portal"] {
        assert!(repo.root.join(member).join(".rqtk/evidence.toml").is_file());
    }
    let coverage = json(rqtk_in(&repo.root).args(["coverage", "--workspace", "--strict"]));
    assert_eq!(coverage["exit_code"], 0, "{coverage}");
    assert_eq!(
        coverage["members"][1]["result"]["summary"]["verified"], 1,
        "{coverage}"
    );

    // One failing member fails the whole command.
    let junit = repo.junit(&[("boots_bil", true), ("boots_prt", false)]);
    rqtk_in(&repo.root)
        .args([
            "verify",
            "--workspace",
            "--results",
            junit.to_str().unwrap(),
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("── services/portal"));
    rqtk_in(&repo.root)
        .args(["coverage", "--workspace", "--strict"])
        .assert()
        .code(1);
    rqtk_in(&repo.root)
        .args(["coverage", "--workspace"])
        .assert()
        .success();
}

#[verifies("VA-CLI-0051-01")]
#[test]
fn clashing_prefixes_and_sources_outside_the_workspace_are_reported() {
    let repo = Repo::new();
    repo.tree("services/billing", "BIL")
        .tree("services/portal", "BIL")
        .tree("third-party/payments", "PAY")
        .workspace(r#"members = ["services/*"]"#);
    let config = repo.root.join("services/portal/.rqtk/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{text}\n[interfaces.payments]\npath = \"../../third-party/payments\"\n"),
    )
    .unwrap();

    let doc = json(rqtk_in(&repo.root).args(["lint", "--workspace"]));
    assert_eq!(codes(&doc), ["RQ049", "RQ050"], "{doc}");
    assert_eq!(doc["exit_code"], 1);
    for d in doc["workspace"]["diagnostics"].as_array().unwrap() {
        assert!(
            d["location"]["path"]
                .as_str()
                .unwrap()
                .ends_with(".rqtk/workspace.toml")
        );
    }
    // A plain lint of one member knows nothing of the others.
    rqtk_in(&repo.root.join("services/portal"))
        .arg("lint")
        .assert()
        .success();
}

// ── creating ─────────────────────────────────────────────────────────────────

#[verifies("VA-CLI-0053-01")]
#[test]
fn workspace_init_lists_every_tree_and_refuses_to_overwrite() {
    let repo = Repo::new();
    repo.tree("services/billing", "BIL")
        .tree("tests/fixture", "FIX");
    let doc = json(rqtk_in(&repo.root.join("services")).args(["workspace", "init"]));
    assert_eq!(
        doc["members"],
        serde_json::json!(["services/billing", "tests/fixture"])
    );
    let text = fs::read_to_string(repo.root.join(".rqtk/workspace.toml")).unwrap();
    assert!(text.contains("\"services/billing\""), "{text}");
    let listed = json(rqtk_in(&repo.root).args(["workspace", "list"]));
    assert_eq!(member_paths(&listed), ["services/billing", "tests/fixture"]);
    rqtk_in(&repo.root)
        .args(["workspace", "init"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("already exists"));
}

#[verifies("VA-CLI-0054-01")]
#[test]
fn init_says_whether_the_workspace_includes_the_new_tree() {
    let repo = Repo::new();
    repo.workspace(
        r#"members = ["services/*"]
exclude = ["services/scratch"]
"#,
    );
    let covered = repo.root.join("services/billing");
    fs::create_dir_all(&covered).unwrap();
    let doc = json(rqtk_in(&covered).arg("init"));
    assert_eq!(doc["workspace"]["member"], true, "{doc}");

    for dir in ["libs/core", "services/scratch"] {
        let tree = repo.root.join(dir);
        fs::create_dir_all(&tree).unwrap();
        let doc = json(rqtk_in(&tree).args(["init", "--dry-run"]));
        assert_eq!(doc["workspace"]["member"], false, "{doc}");
        assert_eq!(doc["workspace"]["entry"], dir);
    }
    let tree = repo.root.join("libs/core");
    rqtk_in(&tree)
        .arg("init")
        .assert()
        .success()
        .stderr(predicate::str::contains("add \"libs/core\" to `members`"));
}
