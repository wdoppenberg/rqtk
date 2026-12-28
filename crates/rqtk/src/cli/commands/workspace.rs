//! `--workspace` on lint, coverage and verify, and `rqtk workspace list|init`.

use std::path::{Path, PathBuf};

use console::style;
use rqtk_client::views::{CoverageDoc, LintDoc};
use rqtk_core::Diagnostic;
use rqtk_core::workspace::{self, WORKSPACE_PATH, WORKSPACE_SCHEMA_VERSION, Workspace};
use schemars::JsonSchema;
use serde::Serialize;

use super::coverage::Allow;
use super::verify::{Report as VerifyReport, VerifyArgs};
use crate::cli::error::{CliError, IoContext};
use crate::cli::output::{self, Ctx, Exit, Usage};

/// `rqtk <command> --workspace --json`: each member's usual document, then the workspace's
/// own findings.
#[derive(Serialize, JsonSchema)]
pub(crate) struct Report<T> {
    /// The workspace's top directory.
    root: PathBuf,
    /// The command's exit code: the highest of the members' and, for lint, 1 when the
    /// workspace has errors of its own.
    exit_code: u8,
    members: Vec<MemberResult<T>>,
    workspace: Findings,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct MemberResult<T> {
    /// The member's directory, relative to the workspace's top directory.
    path: String,
    exit_code: u8,
    /// The document the command prints for this member on its own; absent when it failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<T>,
    /// Why the command failed for this member.
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<MemberError>,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct MemberError {
    /// `usage` (exit code 2) or `error` (exit code 3).
    kind: String,
    message: String,
}

/// Findings about the workspace itself (RQ049, RQ050, RQ051), against its file.
#[derive(Serialize, JsonSchema)]
pub(crate) struct Findings {
    errors: usize,
    warnings: usize,
    diagnostics: Vec<Diagnostic>,
}

impl Findings {
    fn new(diagnostics: Vec<Diagnostic>) -> Self {
        let errors = diagnostics.iter().filter(|d| d.is_error()).count();
        Self {
            errors,
            warnings: diagnostics.len() - errors,
            diagnostics,
        }
    }
}

/// The workspace at or above the directory a command runs in.
pub(crate) fn find(ctx: &Ctx) -> Result<Workspace, CliError> {
    let Some(top) = workspace::find_workspace(&ctx.root) else {
        return Err(Usage(format!(
            "no {WORKSPACE_PATH} found at or above `{}`; create one with `rqtk workspace init`",
            ctx.root.display()
        ))
        .into());
    };
    Ok(Workspace::load(&top)?)
}

/// The command `--workspace` runs on every member.
pub(crate) enum Command {
    Lint,
    Coverage {
        strict: bool,
        allow: Vec<Allow>,
        short: bool,
    },
    Verify(VerifyArgs),
}

pub(crate) fn run(ctx: &Ctx, command: &Command) -> Result<Exit, CliError> {
    let ws = find(ctx)?;
    let findings = Findings::new(match command {
        Command::Lint => ws.check(),
        _ => ws.diagnostics.clone(),
    });
    let own = Exit::findings_if(matches!(command, Command::Lint) && findings.errors > 0).code();
    match command {
        Command::Lint => each(ctx, &ws, findings, own, "workspace-lint", |member| {
            let repo = super::open(member)?;
            let doc: LintDoc = repo.lint();
            let exit = Exit::findings_if(doc.errors > 0);
            if !member.json() {
                super::lint::print(&repo, &doc);
            }
            Ok((doc, exit))
        }),
        Command::Coverage {
            strict,
            allow,
            short,
        } => each(ctx, &ws, findings, own, "workspace-coverage", |member| {
            let repo = super::open(member)?;
            let doc: CoverageDoc = repo.coverage();
            let exit = super::coverage::exit_for(&doc, *strict, allow);
            if !member.json() {
                super::coverage::print(&repo, &doc, *short);
            }
            Ok((doc, exit))
        }),
        Command::Verify(args) => each(ctx, &ws, findings, own, "workspace-verify", |member| {
            let verified = super::verify::evaluate(&member.root, args)?;
            if !member.json() {
                super::verify::print(&verified, args);
            }
            let exit = verified.exit;
            Ok((Owned(verified), exit))
        }),
    }
}

/// A verify result held by a member entry; serialised as the `verify` document.
pub(crate) struct Owned(super::verify::Verified);

impl Serialize for Owned {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.report().serialize(s)
    }
}

impl JsonSchema for Owned {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        VerifyReport::<'static>::schema_name()
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        VerifyReport::<'static>::json_schema(generator)
    }
}

/// Run `one` on every member, print each result (text) or the workspace document (JSON),
/// and exit with the highest code.
fn each<T: Serialize>(
    ctx: &Ctx,
    ws: &Workspace,
    findings: Findings,
    own: u8,
    document: &str,
    one: impl Fn(&Ctx) -> Result<(T, Exit), CliError>,
) -> Result<Exit, CliError> {
    let mut members = Vec::new();
    let mut highest = own;
    for member in &ws.members {
        let member_ctx = Ctx {
            root: member.dir.clone(),
            format: ctx.format,
        };
        if !ctx.json() {
            println!(
                "\n{} {}",
                style("──").dim(),
                style(&member.path).bold().cyan()
            );
        }
        let entry = match one(&member_ctx) {
            Ok((result, exit)) => MemberResult {
                path: member.path.clone(),
                exit_code: exit.code(),
                result: Some(result),
                error: None,
            },
            Err(err) => {
                if !ctx.json() {
                    output::error(&member_ctx, &err);
                }
                MemberResult {
                    path: member.path.clone(),
                    exit_code: err.exit_code(),
                    result: None,
                    error: Some(MemberError {
                        kind: err.kind().to_owned(),
                        message: err.to_string(),
                    }),
                }
            }
        };
        highest = highest.max(entry.exit_code);
        members.push(entry);
    }
    if ctx.json() {
        output::document(
            document,
            &Report {
                root: ws.root.clone(),
                exit_code: highest,
                members,
                workspace: findings,
            },
        )?;
    } else {
        print_findings(ws, &findings);
        let failing = members.iter().filter(|m| m.exit_code != 0).count();
        let summary = format!(
            "{} member{} · {} with findings or errors · workspace: {} error{}, {} warning{}",
            members.len(),
            if members.len() == 1 { "" } else { "s" },
            failing,
            findings.errors,
            if findings.errors == 1 { "" } else { "s" },
            findings.warnings,
            if findings.warnings == 1 { "" } else { "s" },
        );
        if highest == 0 {
            output::success(&summary, &[]);
        } else {
            output::failure(&summary);
        }
    }
    Ok(Exit::Code(highest))
}

fn print_findings(ws: &Workspace, findings: &Findings) {
    println!(
        "\n{} {} {}",
        style("──").dim(),
        style("workspace").bold().cyan(),
        style(format!("({})", ws.file().display())).dim()
    );
    if findings.diagnostics.is_empty() {
        output::success("No workspace findings", &[]);
    } else {
        output::lint_table(&findings.diagnostics, Path::new(""));
    }
}

/// `rqtk workspace list --json`.
#[derive(Serialize, JsonSchema)]
pub(crate) struct ListReport {
    /// The workspace's top directory.
    root: PathBuf,
    members: Vec<MemberInfo>,
    /// Problems resolving the members (RQ051).
    diagnostics: Vec<Diagnostic>,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct MemberInfo {
    /// Relative to the workspace's top directory; `.` for the top itself.
    path: String,
    /// `project.name` from the member's config; absent if it does not load.
    project: Option<String>,
    /// `identification.prefix` from the member's config; absent if it does not load.
    prefix: Option<String>,
}

pub(crate) fn list(ctx: &Ctx) -> Result<Exit, CliError> {
    let ws = find(ctx)?;
    let members: Vec<MemberInfo> = ws
        .members
        .iter()
        .map(|m| {
            let config =
                rqtk_core::repository::load_config(&m.dir.join(rqtk_core::repository::CONFIG_PATH))
                    .ok();
            MemberInfo {
                path: m.path.clone(),
                project: config.as_ref().map(|c| c.project.name.clone()),
                prefix: config.map(|c| c.identification.prefix),
            }
        })
        .collect();
    let exit = Exit::findings_if(ws.diagnostics.iter().any(Diagnostic::is_error));
    if ctx.json() {
        output::document(
            "workspace-list",
            &ListReport {
                root: ws.root.clone(),
                members,
                diagnostics: ws.diagnostics.clone(),
            },
        )?;
        return Ok(exit);
    }
    let width = members.iter().map(|m| m.path.len()).max().unwrap_or(0);
    println!();
    for m in &members {
        println!(
            "  {:width$}  {:8}  {}",
            m.path,
            m.prefix.as_deref().unwrap_or("?"),
            m.project.as_deref().unwrap_or("(config does not load)"),
        );
    }
    println!();
    if !ws.diagnostics.is_empty() {
        output::lint_table(&ws.diagnostics, Path::new(""));
    }
    output::success(
        &format!(
            "{} member{}",
            members.len(),
            if members.len() == 1 { "" } else { "s" }
        ),
        &[("workspace", &ws.file().display().to_string())],
    );
    Ok(exit)
}

/// `rqtk workspace init --json`.
#[derive(Serialize, JsonSchema)]
pub(crate) struct InitReport {
    /// The workspace file written (or that would be, with `--dry-run`).
    path: PathBuf,
    /// The trees found, as written to `members`.
    members: Vec<String>,
    written: bool,
}

pub(crate) fn init(ctx: &Ctx, dry_run: bool) -> Result<Exit, CliError> {
    // The top of the git working tree, or the directory itself outside git.
    let top = rqtk_core::git::GitContext::open(&ctx.root)?.workdir;
    let path = top.join(WORKSPACE_PATH);
    if path.exists() {
        return Err(Usage(format!(
            "{} already exists; edit it instead",
            path.display()
        ))
        .into());
    }
    let members = workspace::find_trees(&top);
    let mut text = format!(
        "schema_version = {WORKSPACE_SCHEMA_VERSION}\n\n\
         # Member trees, relative to this directory: paths, or globs such as \"services/*\".\n\
         # Every tree found was listed; remove test fixtures, or list them in `exclude`.\n\
         members = [\n"
    );
    for member in &members {
        text.push_str(&format!("    {},\n", toml_string(member)));
    }
    text.push_str("]\n");
    if !dry_run {
        let dir = top.join(".rqtk");
        std::fs::create_dir_all(&dir).at(&dir)?;
        std::fs::write(&path, &text).at(&path)?;
    }
    if ctx.json() {
        output::document(
            "workspace-init",
            &InitReport {
                path,
                members,
                written: !dry_run,
            },
        )?;
        return Ok(Exit::Ok);
    }
    if dry_run {
        print!("{text}");
        output::success("Dry run: workspace file not written", &[]);
    } else {
        output::success(
            "Workspace created",
            &[
                ("file", &path.display().to_string()),
                ("members", &members.len().to_string()),
            ],
        );
    }
    Ok(Exit::Ok)
}

fn toml_string(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

/// Refuse a command that needs a tree in a workspace's top directory that holds none.
pub(crate) fn not_a_tree(top: &Path) -> CliError {
    let members = Workspace::load(top)
        .map(|ws| {
            ws.members
                .iter()
                .map(|m| m.path.clone())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default();
    Usage(format!(
        "`{}` is the top of a workspace, not a requirement tree: run the command with --workspace for every member, or in one of them ({})",
        top.display(),
        if members.is_empty() {
            "none listed".to_owned()
        } else {
            members
        }
    ))
    .into()
}

/// Whether a workspace's members include the tree being created in `root`, for `rqtk init`.
#[derive(Serialize, JsonSchema)]
pub struct Membership {
    /// The workspace file.
    pub file: PathBuf,
    /// Whether `members` includes the new tree.
    pub member: bool,
    /// The new tree's path relative to the workspace: the `members` entry to add.
    pub entry: String,
}

pub(crate) fn membership(root: &Path) -> Option<Membership> {
    let top = workspace::find_workspace(root)?;
    let ws = Workspace::load(&top).ok()?;
    let entry = ws.relative(root)?;
    Some(Membership {
        file: ws.file(),
        member: ws.covers(&entry),
        entry,
    })
}
