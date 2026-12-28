use std::{collections::BTreeMap, path::PathBuf};

use console::style;
use rqtk_core::evidence::{self, ActivityRun, EVIDENCE_PATH};
use rqtk_core::{Evidence, EvidenceChange, Outcome, RequirementSet, SourceLink, scan};
use serde::Serialize;

use crate::cli::error::CliError;
use crate::cli::output::{self, Ctx, Exit};

pub struct VerifyArgs {
    pub results: Vec<PathBuf>,
    pub check: bool,
    pub dry_run: bool,
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct Report<'a> {
    test_results: usize,
    activities: &'a BTreeMap<String, ActivityRun>,
    changes: &'a [EvidenceChange],
    written: bool,
    up_to_date: bool,
    /// Commit the evidence was recorded at; `None` before the first commit or outside git.
    commit: Option<&'a str>,
    /// `verifies` annotations with no test declaration below them (RQ030); no result can
    /// ever match them.
    unattached_links: Vec<&'a SourceLink>,
    /// Linked tests with no result in these files: normal for a partial run, otherwise a
    /// sign the runner names them differently.
    not_in_results: Vec<&'a SourceLink>,
}

/// Match JUnit results to `verifies` links and record the outcomes in `.rqtk/evidence.toml`.
///
/// Exits 1 if a linked test failed, if a linked test matched several distinct tests, if the
/// results matched no linked test at all, or with `--check` if the evidence file is out of
/// date.
pub fn run(ctx: &Ctx, args: VerifyArgs) -> Result<Exit, CliError> {
    let verified = evaluate(&ctx.root, &args)?;
    if ctx.json() {
        output::document("verify", &verified.report())?;
    } else {
        print(&verified, &args);
    }
    Ok(verified.exit)
}

/// What `rqtk verify` found and did in one tree.
pub(crate) struct Verified {
    results: usize,
    runs: BTreeMap<String, ActivityRun>,
    changes: Vec<EvidenceChange>,
    write: bool,
    commit: Option<String>,
    links: Vec<SourceLink>,
    nothing_matched: bool,
    pub(crate) exit: Exit,
}

impl Verified {
    pub(crate) fn report(&self) -> Report<'_> {
        Report {
            test_results: self.results,
            activities: &self.runs,
            changes: &self.changes,
            written: self.write,
            up_to_date: self.changes.is_empty(),
            commit: self.commit.as_deref(),
            unattached_links: self.unattached(),
            not_in_results: self.not_in_results(),
        }
    }

    fn unattached(&self) -> Vec<&SourceLink> {
        self.links
            .iter()
            .filter(|l| l.test_name.is_none())
            .collect()
    }

    fn not_in_results(&self) -> Vec<&SourceLink> {
        self.links
            .iter()
            .filter(|l| l.test_name.is_some() && !self.runs.contains_key(&l.activity))
            .collect()
    }
}

/// Match the results to the tree at `root`'s links and record the evidence (unless
/// `--check` or `--dry-run`).
pub(crate) fn evaluate(root: &std::path::Path, args: &VerifyArgs) -> Result<Verified, CliError> {
    let (set, _) = RequirementSet::load_from_repo_root(root)?.validate();
    let links = scan::scan(set.repo_root(), &set.config().scan)?;
    let mut results = Vec::new();
    for path in &args.results {
        results.extend(evidence::read_junit(path)?);
    }

    let runs = evidence::match_results(&links, &results);
    let mut recorded = Evidence::load(set.repo_root())?;
    let commit = set.git().head_commit().map(|c| c.full().to_owned());
    let changes = recorded.apply(&set, &runs, commit.as_deref());
    let write = (!changes.is_empty() || recorded.refreshed) && !args.check && !args.dry_run;
    if write {
        recorded.save(set.repo_root(), env!("CARGO_PKG_VERSION"))?;
    }

    let any_failed = runs.values().any(|r| r.outcome() == Some(Outcome::Failed));
    let any_ambiguous = runs.values().any(|r| !r.ambiguous.is_empty());
    let nothing_matched = !results.is_empty() && runs.is_empty();
    let exit = Exit::findings_if(
        any_failed || any_ambiguous || nothing_matched || (args.check && !changes.is_empty()),
    );
    Ok(Verified {
        results: results.len(),
        runs,
        changes,
        write,
        commit,
        links,
        nothing_matched,
        exit,
    })
}

/// Print `verified` as text.
pub(crate) fn print(verified: &Verified, args: &VerifyArgs) {
    let Verified {
        runs,
        changes,
        write,
        commit,
        nothing_matched,
        ..
    } = verified;
    let (write, nothing_matched) = (*write, *nothing_matched);
    let results_len = verified.results;
    let unattached = verified.unattached();
    let not_in_results = verified.not_in_results();
    let count = |o: Option<Outcome>| runs.values().filter(|r| r.outcome() == o).count();
    println!(
        "\n  {} test results  ·  {} activities matched  ·  {} passed  ·  {} failed",
        style(results_len).bold(),
        style(runs.len()).bold(),
        style(count(Some(Outcome::Passed))).bold(),
        style(count(Some(Outcome::Failed))).bold(),
    );
    let incomplete: Vec<String> = runs
        .iter()
        .filter(|(_, run)| run.outcome().is_none() && run.ambiguous.is_empty())
        .map(|(id, run)| format!("{id}  (no result for {})", run.missing.join(", ")))
        .collect();
    let ambiguous: Vec<(&String, &ActivityRun)> = runs
        .iter()
        .filter(|(_, r)| !r.ambiguous.is_empty())
        .collect();
    if !ambiguous.is_empty() {
        output::section(
            "Ambiguous",
            "(a linked test matches several tests in the results; evidence unchanged)",
        );
        for (id, run) in ambiguous {
            for a in &run.ambiguous {
                output::item(&format!(
                    "{id}  {} matches {}",
                    a.link,
                    a.candidates.join(", ")
                ));
            }
        }
    }
    if !unattached.is_empty() {
        output::section(
            "Unattached",
            "(no test declaration below the annotation, RQ030; `rqtk lint` shows where)",
        );
        for link in &unattached {
            output::item(&format!(
                "{}  {}:{}",
                link.activity,
                link.path.display(),
                link.line
            ));
        }
    }
    if !incomplete.is_empty() {
        output::section(
            "Incomplete",
            "(not all linked tests ran; evidence unchanged)",
        );
        for line in &incomplete {
            output::item(line);
        }
    }
    if !not_in_results.is_empty() {
        println!(
            "\n  {} linked tests have no result in these files {}",
            style(not_in_results.len()).bold(),
            style("(expected for a partial run; `--json` lists them)").dim()
        );
    }
    if !changes.is_empty() {
        output::section("Evidence changes", "");
        for change in changes {
            output::item(&describe(change));
        }
    }
    println!();

    if nothing_matched {
        output::failure(&format!(
            "none of the {} test results matched a linked test; check the results file and that `rqtk scan` finds the tests",
            results_len
        ));
    } else if changes.is_empty() && !write {
        output::success("Evidence is up to date", &[]);
    } else if write {
        output::success(
            "Evidence recorded",
            &[
                ("file", EVIDENCE_PATH),
                ("changes", &changes.len().to_string()),
            ],
        );
        if commit.is_none() {
            output::warning(
                "no commit to record it against (no commits yet, or not a git repository); run `rqtk verify` again after committing",
            );
        }
    } else if args.check {
        output::failure(&format!(
            "{EVIDENCE_PATH} is out of date; run `rqtk verify` without --check and commit it"
        ));
    } else {
        output::success("Dry run: evidence not written", &[]);
    }
}

fn describe(change: &EvidenceChange) -> String {
    let outcome = |o: Outcome| match o {
        Outcome::Passed => "passed",
        Outcome::Failed => "failed",
    };
    match change {
        EvidenceChange::Added(e) => format!("+ {}  {}", e.id, outcome(e.outcome)),
        EvidenceChange::Updated { before, after } if before.outcome != after.outcome => format!(
            "~ {}  {} → {}",
            after.id,
            outcome(before.outcome),
            outcome(after.outcome)
        ),
        EvidenceChange::Updated { after, .. } if after.unchanged_tests => format!(
            "~ {}  {} with unchanged tests after the requirement changed; still Suspect until the tests change or `rqtk review {}`",
            after.id,
            outcome(after.outcome),
            after.requirement
        ),
        EvidenceChange::Updated { after, .. } => {
            format!("~ {}  {} (re-verified)", after.id, outcome(after.outcome))
        }
        EvidenceChange::Removed(e) => format!("- {}  (activity no longer exists)", e.id),
    }
}
