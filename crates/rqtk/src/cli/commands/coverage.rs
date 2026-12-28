use std::collections::BTreeMap;

use console::style;
use rqtk_client::views::{CoverageDoc, NeedStatus};
use rqtk_core::{ActivityState, ClosureStatus, RequirementVerification, SuspectReason};

use crate::cli::error::CliError;
use crate::cli::output::{self, Ctx, Exit};

/// Requirement states `coverage --strict --allow` accepts besides Verified.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Allow {
    /// Activities defined, nothing run yet.
    Planned,
    /// Some activities done, not all.
    InProgress,
}

pub fn run(ctx: &Ctx, strict: bool, allow: &[Allow], short: bool) -> Result<Exit, CliError> {
    let repo = super::open(ctx)?;
    let doc = repo.coverage();
    let exit = exit_for(&doc, strict, allow);
    if ctx.json() {
        output::json(&doc)?;
    } else {
        print(&repo, &doc, short);
    }
    Ok(exit)
}

/// Exit 1 with `strict` unless every requirement is Verified (or in a state `allow`
/// accepts) and every need is satisfied.
pub(crate) fn exit_for(doc: &CoverageDoc, strict: bool, allow: &[Allow]) -> Exit {
    let accepted = |status: &ClosureStatus| match status {
        ClosureStatus::Verified => true,
        ClosureStatus::Planned => allow.contains(&Allow::Planned),
        ClosureStatus::InProgress => allow.contains(&Allow::InProgress),
        ClosureStatus::Suspect | ClosureStatus::Failed | ClosureStatus::Gap => false,
    };
    let failing = doc.summary.keys().any(|s| !accepted(s)) || doc.unsatisfied_needs > 0;
    Exit::findings_if(strict && failing)
}

/// Print `doc`, the coverage of `repo`, as text.
pub(crate) fn print(repo: &rqtk_client::Repository, doc: &CoverageDoc, short: bool) {
    let summary: &BTreeMap<ClosureStatus, usize> = &doc.summary;
    let needs = &doc.needs;
    let unsatisfied = doc.unsatisfied_needs;
    let consumed = &doc.consumed;

    // ── needs satisfaction ────────────────────────────────────────────────────
    let has_needs = !needs.is_empty();
    if has_needs {
        println!(
            "\n  Needs  Satisfied {}  ·  Unsatisfied {}  ({} total)",
            fmt_count(needs.len() - unsatisfied),
            fmt_count(unsatisfied),
            fmt_count(needs.len()),
        );
        if !short && unsatisfied > 0 {
            print_unsatisfied(repo.requirement_set(), needs);
        }
    }
    // ── verification closure ──────────────────────────────────────────────────
    let count = |s: ClosureStatus| fmt_count(summary.get(&s).copied().unwrap_or(0));
    let prefix = if has_needs { "  Reqs   " } else { "\n  " };
    println!(
        "{}Verified {}  ·  Suspect {}  ·  Failed {}  ·  In Progress {}  ·  Planned {}  ·  Gap {}  ({} total)",
        prefix,
        count(ClosureStatus::Verified),
        count(ClosureStatus::Suspect),
        count(ClosureStatus::Failed),
        count(ClosureStatus::InProgress),
        count(ClosureStatus::Planned),
        count(ClosureStatus::Gap),
        fmt_count(doc.requirements.len()),
    );

    if !short {
        for (status, title, detail) in [
            (
                ClosureStatus::Failed,
                "Failed",
                "(a verification activity failed)",
            ),
            (
                ClosureStatus::Suspect,
                "Suspect",
                "(evidence no longer settles it; each line says why)",
            ),
            (
                ClosureStatus::Gap,
                "Gap",
                "(no activities or success criteria defined)",
            ),
            (
                ClosureStatus::Planned,
                "Planned",
                "(activities defined, none executed)",
            ),
            (
                ClosureStatus::InProgress,
                "In Progress",
                "(partially executed, not all terminal)",
            ),
        ] {
            let entries: Vec<String> = doc
                .requirements
                .iter()
                .filter(|r| r.verification.status == status)
                .map(|r| describe(&r.id, &r.verification))
                .collect();
            if !entries.is_empty() {
                output::section(title, detail);
                for entry in &entries {
                    output::item(entry);
                }
            }
        }
        if !consumed.is_empty() {
            output::section(
                "Consumed interfaces",
                "(provider status at the pinned commit; not counted here)",
            );
            for c in consumed {
                let consumers: Vec<&str> = c.consumers.iter().map(String::as_str).collect();
                output::item(&format!(
                    "{}  ← {}",
                    output::consumed_line(&c.interface),
                    consumers.join(", ")
                ));
            }
        }
    }
    println!();
}

fn print_unsatisfied(set: &rqtk_core::RequirementSet<rqtk_core::Validated>, needs: &[NeedStatus]) {
    // Group unsatisfied needs by stakeholder; ungrouped under "(none)".
    let mut by_stakeholder: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for status in needs.iter().filter(|n| n.satisfied_by.is_empty()) {
        let Some(need) = set.needs().get(&rqtk_core::NeedId(status.id.clone())) else {
            continue;
        };
        let entry = format!("{}  {}", status.id, need.title);
        if need.stakeholders.is_empty() {
            by_stakeholder
                .entry("(none)".to_owned())
                .or_default()
                .push(entry.clone());
        }
        for stk in &need.stakeholders {
            by_stakeholder
                .entry(stk.0.clone())
                .or_default()
                .push(entry.clone());
        }
    }
    for (stk, entries) in &by_stakeholder {
        output::section(
            &format!("Unsatisfied needs — {stk}"),
            "(no requirement satisfies this need)",
        );
        for e in entries {
            output::item(e);
        }
    }
}

/// The requirement ID, naming the activities behind a Failed status and the reasons behind
/// a Suspect one.
fn describe(id: &str, v: &RequirementVerification) -> String {
    let mut flagged: Vec<String> = v
        .activities
        .iter()
        .filter_map(|a| match &a.state {
            ActivityState::Failed => Some(format!("{} failed", a.id)),
            ActivityState::Manual(Some(s)) if s == "Failed" => Some(format!("{} failed", a.id)),
            _ => None,
        })
        .collect();
    for reason in &v.suspect_reasons {
        flagged.push(match reason {
            SuspectReason::RequirementChanged { activities } => activities
                .iter()
                .map(|a| format!("{a} suspect"))
                .collect::<Vec<_>>()
                .join(", "),
            SuspectReason::TestsUnchanged { activities } => format!(
                "{} passed again with unchanged tests; update them, or `rqtk review {id}`",
                activities.join(", ")
            ),
            SuspectReason::UpstreamChanged { items } => format!(
                "{} changed; check it still fits, then `rqtk review {id}`",
                items.join(", ")
            ),
        });
    }
    if flagged.is_empty() {
        id.to_owned()
    } else {
        format!("{id}  ({})", flagged.join(", "))
    }
}

fn fmt_count(n: usize) -> String {
    if n == 0 {
        format!("{}", style(n).dim())
    } else {
        format!("{}", style(n).bold())
    }
}
