//! The `rqtk` command line. Public only so the binary and the Python package can run it;
//! not part of the library API.

mod commands;
mod documents;
mod error;
mod output;

use error::CliError;

use clap::{Parser, Subcommand};
use commands::skills::AgentTarget;
use output::{Ctx, Exit, Format};
use rqtk_export::ExportFormat;
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

const AFTER_HELP: &str = "\
Exit codes:
  0  success, nothing to report
  1  findings: lint errors, failed or suspect verification, stale evidence
  2  usage error: bad arguments or unsupported option
  3  error: configuration, I/O or git failure";

#[derive(Debug, Parser)]
#[command(name = "rqtk", version, about = "Requirements Toolkit", after_help = AFTER_HELP)]
struct Cli {
    /// Repository root (the directory containing `.rqtk/`) [default: the nearest one at or
    /// above the working directory, within the git working tree].
    #[arg(long, global = true)]
    repo_root: Option<PathBuf>,
    /// Print one JSON document to stdout instead of text. Errors go to stderr as JSON.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Scaffold a new requirement set in the current repo.
    Init {
        #[arg(long)]
        requirements_dir: Option<String>,
        /// Overwrite an existing `.rqtk/config.toml`.
        #[arg(long)]
        force: bool,
        /// Also install the agent skills (see `rqtk skills install`).
        #[arg(long)]
        agents: bool,
        /// Also create an example stakeholder and need.
        #[arg(long)]
        example: bool,
        /// Also install the git pre-commit hook (see `rqtk install-hook`).
        #[arg(long)]
        hook: bool,
        /// Report the files that would be created without writing them.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a new requirement with the next free ID in its category.
    Add {
        /// Category key from `.rqtk/config.toml`, e.g. SYS.
        #[arg(long)]
        category: String,
        /// Requirement type from `types.allowed`.
        #[arg(long = "type")]
        req_type: String,
        #[arg(long)]
        title: String,
        /// A single normative sentence, e.g. "The system shall …".
        #[arg(long)]
        statement: String,
        #[arg(long)]
        rationale: Option<String>,
        /// Parent requirement ID (repeatable, or comma-separated).
        #[arg(long = "parent", value_delimiter = ',')]
        parents: Vec<String>,
        /// ID of a need this requirement satisfies (repeatable, or comma-separated).
        #[arg(long, value_delimiter = ',')]
        satisfies: Vec<String>,
        /// Priority from `priority.levels` [default: Medium, or the middle level].
        #[arg(long)]
        priority: Option<String>,
        /// Verification method from `verification.methods` [default: the first].
        #[arg(long)]
        method: Option<String>,
        /// Verification level from `verification.levels` [default: the first].
        #[arg(long)]
        level: Option<String>,
        /// Verification phase from `verification.phases` [default: the first].
        #[arg(long)]
        phase: Option<String>,
        /// Success criteria: what a passing verification shows.
        #[arg(long)]
        criteria: Option<String>,
        /// Add a verification activity with this name (repeatable). IDs are generated as
        /// VA-<CATEGORY>-<NUMBER>-<NN>.
        #[arg(long = "activity")]
        activities: Vec<String>,
        /// Print the file that would be created without writing it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add an interface requirement for each operation of an OpenAPI 3 or AsyncAPI 2 or 3
    /// document that no requirement of this tree names yet.
    ///
    /// Each requirement's `[interface]` table names the document with the operation as its
    /// element, so it changes when the operation or anything it references changes. Run it
    /// again after updating the document: it adds only new operations, and lists the
    /// requirements whose operation is gone.
    AddInterfaces {
        /// The document, relative to the tree root.
        spec: String,
        /// Category key from `.rqtk/config.toml` for the new requirements.
        #[arg(long)]
        category: String,
        /// Requirement type from `types.allowed`.
        #[arg(long = "type", default_value = "Interface")]
        req_type: String,
        /// Subject of each statement [default: "The <info.title> interface"].
        #[arg(long)]
        subject: Option<String>,
        /// Parent requirement ID (repeatable, or comma-separated).
        #[arg(long = "parent", value_delimiter = ',')]
        parents: Vec<String>,
        /// ID of a need the requirements satisfy (repeatable, or comma-separated).
        #[arg(long, value_delimiter = ',')]
        satisfies: Vec<String>,
        /// Report what would be created without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a verification activity to an existing requirement.
    AddActivity {
        /// Requirement ID.
        requirement: String,
        /// What the activity checks.
        #[arg(long)]
        name: String,
        /// Defaults to the next free VA-<CATEGORY>-<NUMBER>-<NN>.
        #[arg(long)]
        id: Option<String>,
        /// Print the activity that would be added without writing it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a new stakeholder definition.
    AddStakeholder {
        /// Defaults to the next free STK-NNN.
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        name: String,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        organization: Option<String>,
        /// Print the file that would be created without writing it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Add a new stakeholder need.
    AddNeed {
        /// Defaults to the next free NEED-NNNN.
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        title: String,
        #[arg(long)]
        statement: String,
        /// Stakeholder IDs associated with this need (comma-separated).
        #[arg(long, value_delimiter = ',')]
        stakeholders: Option<Vec<String>>,
        /// Why the stakeholders need it.
        #[arg(long)]
        rationale: Option<String>,
        /// Print the file that would be created without writing it.
        #[arg(long)]
        dry_run: bool,
    },
    /// Check every file against the schema, the config and the `verifies` links in source.
    Lint {
        /// Lint every member of the workspace (`.rqtk/workspace.toml`) and the workspace itself.
        #[arg(long)]
        workspace: bool,
    },
    /// Everything relevant to one requirement, need or stakeholder: links, tests, status,
    /// evidence and lint findings. Designed as the briefing for working on an item.
    Context { id: String },
    /// What changed since a git revision, and which requirements and activities it affects.
    Impact {
        /// Branch, tag, SHA, `HEAD~N` or baseline name to compare the working tree against.
        base: String,
    },
    /// Show the parent/child traceability chain of a requirement.
    Trace { id: String },
    /// Report need satisfaction and verification status (verified / suspect / failed / …).
    Coverage {
        /// Exit 1 unless every requirement is Verified and every need is satisfied.
        #[arg(long)]
        strict: bool,
        /// With --strict, also accept requirements in this state (repeatable), e.g. for
        /// requirements written ahead of their implementation.
        #[arg(long, value_enum, requires = "strict")]
        allow: Vec<commands::coverage::Allow>,
        /// Print only the one-line summary.
        #[arg(short, long)]
        short: bool,
        /// Report every member of the workspace (`.rqtk/workspace.toml`).
        #[arg(long)]
        workspace: bool,
    },
    /// Print the traceability graph of stakeholders, needs and requirements.
    Graph {
        #[arg(long, value_enum, default_value_t = commands::graph::GraphFormat::Dot)]
        format: commands::graph::GraphFormat,
    },
    /// Stamp all requirements and create a git tag baseline for HEAD, or list baselines.
    Baseline {
        /// The semver version to baseline, e.g. `1.2.0`.
        #[arg(required_unless_present = "list")]
        version: Option<String>,
        /// Report what would be stamped and tagged without changing anything.
        #[arg(long, conflicts_with = "list")]
        dry_run: bool,
        /// List the existing baselines instead, oldest first.
        #[arg(long)]
        list: bool,
    },
    /// Export stakeholders, needs and requirements to a file in the given format.
    Export {
        #[arg(long)]
        format: ExportFormat,
        /// Write to this file [default: requirements-export.<format> in the repository root].
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Show requirements that changed between two git revisions or baselines.
    Diff { from: String, to: String },
    /// List `verifies` links between source code and verification activities.
    Scan,
    /// Record test results as verification evidence in `.rqtk/evidence.toml`.
    ///
    /// Reads JUnit XML (cargo-nextest, pytest --junitxml, go-junit-report, jest-junit, …),
    /// matches test cases to `verifies` links and records each activity's outcome against the
    /// requirement's current content hash.
    Verify {
        /// JUnit XML result files.
        #[arg(long = "results", required = true, num_args = 1..)]
        results: Vec<PathBuf>,
        /// Do not write; exit 1 if the evidence file is out of date.
        #[arg(long, conflicts_with = "dry_run")]
        check: bool,
        /// Report what would be recorded without writing.
        #[arg(long)]
        dry_run: bool,
        /// Record the results in every member of the workspace (`.rqtk/workspace.toml`).
        #[arg(long)]
        workspace: bool,
    },
    /// Confirm a requirement still holds after something it depends on changed.
    ///
    /// Settles a Suspect requirement whose tests passed again unchanged after it was
    /// reworded, or whose ancestor or need changed. Recorded in `.rqtk/evidence.toml`.
    Review {
        /// Requirement ID.
        id: String,
        /// Why the requirement still holds, kept with the review.
        #[arg(long)]
        note: Option<String>,
        /// Report what would be recorded without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Search requirements, needs and stakeholders by substring.
    Search {
        /// Pattern to search for.
        pattern: String,
        /// Case-insensitive matching.
        #[arg(short = 'i', long)]
        ignore_case: bool,
        /// Restrict search to specific fields: id, title, statement, rationale, notes, keywords.
        #[arg(short = 'f', long, value_delimiter = ',')]
        field: Option<Vec<String>>,
    },
    /// Open a requirement file in $EDITOR.
    Open { id: String },
    /// Show the git commit history for a single requirement.
    Log { id: String },
    /// Install a git pre-commit hook that runs `rqtk rehash` and `rqtk lint`.
    InstallHook,
    /// Refresh stored content hashes that no longer match their requirement or need.
    ///
    /// Only files that carry a `content_hash` are touched; `--all` also stamps the rest.
    Rehash {
        /// Also write a hash into files that have none.
        #[arg(long)]
        all: bool,
        /// Report stale hashes without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Generate a Markdown requirements report.
    Report {
        /// Write to this file instead of stdout.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Print the JSON Schema of a file kind, or list the kinds.
    Schema {
        /// config, requirement, need, stakeholder, evidence or workspace.
        kind: Option<String>,
    },
    /// Explain a lint rule and how to fix it, or list all rules.
    Explain { code: Option<String> },
    /// Agent skills for working with rqtk in coding agents (Claude Code, Codex, …).
    #[command(subcommand)]
    Skills(SkillsCommand),
    /// Several requirement trees in one repository, listed in `.rqtk/workspace.toml`.
    ///
    /// `lint`, `coverage` and `verify` take `--workspace` to run on every member.
    #[command(subcommand)]
    Workspace(WorkspaceCommand),
    /// Consume interface requirements published by other repositories.
    ///
    /// A provider marks requirements as interfaces with an `[interface]` table. A consumer
    /// declares the provider under an alias, syncs it into `.rqtk/vendor/<alias>/` (pinned in
    /// `.rqtk/interfaces.lock`), and traces to it with `consumes = ["<alias>:<ID>"]`.
    #[command(subcommand)]
    Interfaces(InterfacesCommand),
}

#[derive(Debug, Subcommand)]
enum InterfacesCommand {
    /// Declare a provider under an alias in `.rqtk/config.toml`: a repository by URL and
    /// ref, or another requirement tree of this repository by `--path`.
    Add {
        /// Local name for the provider, used in `consumes = ["<alias>:<ID>"]`.
        alias: String,
        /// Git URL of the provider: `https://…`, `ssh://…` or `user@host:path`.
        #[arg(required_unless_present = "path")]
        url: Option<String>,
        /// Tag, commit SHA or branch to pin. Prefer a tag or SHA: a branch moves.
        #[arg(long = "ref", required_unless_present = "path")]
        reference: Option<String>,
        /// Another requirement tree of this repository: the directory holding its `.rqtk/`,
        /// relative to this tree. Read in place; nothing is synced or vendored.
        #[arg(long, conflicts_with_all = ["url", "reference", "allow_file_url"])]
        path: Option<String>,
        /// Accept a `file://` URL or a local path.
        #[arg(long)]
        allow_file_url: bool,
        /// Report what would be written without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Fetch declared providers and vendor their interface requirements.
    ///
    /// Writes `.rqtk/vendor/<alias>/` and `.rqtk/interfaces.lock`, all or nothing. Review the
    /// diff before committing: the content comes from the provider.
    Sync {
        /// Sync only this alias.
        alias: Option<String>,
        /// Accept `file://` URLs and local paths.
        #[arg(long)]
        allow_file_url: bool,
    },
    /// Remove a provider: its config entry, lockfile entry and vendored snapshot.
    Remove { alias: String },
    /// List declared providers with the commit they are pinned to.
    List,
}

#[derive(Debug, Subcommand)]
enum WorkspaceCommand {
    /// List the members with their project names and ID prefixes.
    List,
    /// Write `.rqtk/workspace.toml` at the top of the git working tree, listing every tree.
    Init {
        /// Print the file without writing it.
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SkillsCommand {
    /// List the bundled skills and who can invoke them.
    List,
    /// Write the skills into the repo and point AGENTS.md / CLAUDE.md at them.
    ///
    /// By default the skills go into `.agents/skills` (read by Codex, Cursor, GitHub Copilot,
    /// Gemini CLI, OpenCode, Amp and most other agents), and `.claude/skills` links to them
    /// for Claude Code. Skills you have edited are kept unless --force is given. The rqtk
    /// block goes into AGENTS.md and/or CLAUDE.md where they exist; no file is created
    /// unless named with --instructions.
    Install {
        /// Agents to install for.
        #[arg(
            long = "for",
            value_enum,
            value_delimiter = ',',
            default_values_t = [AgentTarget::Universal, AgentTarget::Claude]
        )]
        targets: Vec<AgentTarget>,
        /// Install a single copy into this directory instead (overrides --for).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Copy the skills into .claude/skills instead of linking to .agents/skills.
        #[arg(long)]
        copy: bool,
        /// Instructions file (AGENTS.md or CLAUDE.md) to add the rqtk block to; created if
        /// missing. Repeat for several.
        #[arg(long)]
        instructions: Vec<PathBuf>,
        /// Replace skills that were edited locally.
        #[arg(long)]
        force: bool,
        /// Report what would be written without writing.
        #[arg(long)]
        dry_run: bool,
    },
}

/// Run the command line with the process's arguments.
pub fn main() -> ExitCode {
    ExitCode::from(run_with_args(std::env::args_os()))
}

/// Run the command line with `args` (the first is the program name) and return the exit
/// code. Never exits the process, so it can run inside another program, such as the Python
/// package's `rqtk` command.
pub fn run_with_args<I, T>(args: I) -> u8
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(err) => {
            // --help and --version land here too, with exit code 0; usage errors exit 2.
            let _ = err.print();
            return err.exit_code() as u8;
        }
    };
    let ctx = Ctx {
        root: root_for(&cli),
        format: if cli.json { Format::Json } else { Format::Text },
    };
    quiet_broken_pipes();
    if needs_tree(&cli.command)
        && rqtk_core::workspace::is_workspace(&ctx.root)
        && !rqtk_core::workspace::is_tree(&ctx.root)
    {
        let err = commands::workspace::not_a_tree(&ctx.root);
        output::error(&ctx, &err);
        return err.exit_code();
    }
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&ctx, cli.command)));
    match outcome {
        Ok(Ok(exit)) => exit.code(),
        Ok(Err(err)) => {
            output::error(&ctx, &err);
            err.exit_code()
        }
        // The reader went away (`rqtk … | head`). Files are written before output is
        // printed, so the command has done its work; there is nobody left to tell.
        Err(payload) if is_broken_pipe(payload.as_ref()) => 0,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

/// The directory the command works in: `--repo-root`, else for commands that create a tree
/// or work outside one the working directory, else the nearest tree at or above it (or the
/// workspace top that stopped the search).
fn root_for(cli: &Cli) -> PathBuf {
    if let Some(root) = &cli.repo_root {
        return root.clone();
    }
    let here = PathBuf::from(".");
    if matches!(
        cli.command,
        Command::Init { .. }
            | Command::Skills(_)
            | Command::Schema { .. }
            | Command::Explain { .. }
    ) {
        return here;
    }
    match rqtk_core::workspace::find_tree(&here) {
        Some(rqtk_core::workspace::Found::Tree(dir))
        | Some(rqtk_core::workspace::Found::WorkspaceTop(dir)) => dir,
        None => here,
    }
}

/// Whether the command works on one tree, so it cannot run in a workspace's top directory
/// that holds none.
fn needs_tree(command: &Command) -> bool {
    !matches!(
        command,
        Command::Init { .. }
            | Command::Skills(_)
            | Command::Schema { .. }
            | Command::Explain { .. }
            | Command::Workspace(_)
            | Command::Lint { workspace: true }
            | Command::Coverage {
                workspace: true,
                ..
            }
            | Command::Verify {
                workspace: true,
                ..
            }
    )
}

/// Whether a panic came from printing to a closed pipe.
fn is_broken_pipe(payload: &(dyn std::any::Any + Send)) -> bool {
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or_default();
    message.starts_with("failed printing to std")
        && (message.contains("(os error 32)") || message.contains("(os error 232)"))
}

/// Silence the panic message for broken pipes; every other panic is reported as before.
fn quiet_broken_pipes() {
    static INSTALL: std::sync::Once = std::sync::Once::new();
    INSTALL.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if !is_broken_pipe(info.payload()) {
                previous(info);
            }
        }));
    });
}

fn run(ctx: &Ctx, command: Command) -> Result<Exit, CliError> {
    match command {
        Command::Init {
            requirements_dir,
            force,
            agents,
            example,
            hook,
            dry_run,
        } if agents => {
            let init = commands::init::execute(
                ctx,
                &commands::init::InitArgs {
                    requirements_dir: requirements_dir.as_deref(),
                    force,
                    example,
                    hook,
                    dry_run,
                },
            )?;
            let args = commands::skills::InstallArgs {
                dry_run,
                ..Default::default()
            };
            let skills = commands::skills::execute(ctx, &args)?;
            if ctx.json() {
                output::document(
                    "init-agents",
                    &commands::init::WithSkills {
                        init: &init,
                        skills: &skills,
                    },
                )?;
            } else {
                commands::init::print(&init);
                println!();
                commands::skills::print(&skills);
            }
            Ok(Exit::Ok)
        }
        Command::Init {
            requirements_dir,
            force,
            example,
            hook,
            dry_run,
            ..
        } => commands::init::run(
            ctx,
            &commands::init::InitArgs {
                requirements_dir: requirements_dir.as_deref(),
                force,
                example,
                hook,
                dry_run,
            },
        ),
        Command::Add {
            category,
            req_type,
            title,
            statement,
            rationale,
            parents,
            satisfies,
            priority,
            method,
            level,
            phase,
            criteria,
            activities,
            dry_run,
        } => commands::add::run(
            ctx,
            commands::add::AddArgs {
                category,
                req_type,
                title,
                statement,
                rationale,
                parents,
                satisfies,
                priority,
                method,
                level,
                phase,
                criteria,
                activities,
                dry_run,
            },
        ),
        Command::AddInterfaces {
            spec,
            category,
            req_type,
            subject,
            parents,
            satisfies,
            dry_run,
        } => commands::add_interfaces::run(
            ctx,
            commands::add_interfaces::AddInterfacesArgs {
                spec,
                category,
                req_type,
                subject,
                parents,
                satisfies,
                dry_run,
            },
        ),
        Command::AddActivity {
            requirement,
            name,
            id,
            dry_run,
        } => commands::add_activity::run(
            ctx,
            commands::add_activity::AddActivityArgs {
                requirement,
                name,
                id,
                dry_run,
            },
        ),
        Command::AddStakeholder {
            id,
            name,
            role,
            organization,
            dry_run,
        } => commands::add_stakeholder::run(
            ctx,
            commands::add_stakeholder::AddStakeholderArgs {
                id,
                name,
                role,
                organization,
                dry_run,
            },
        ),
        Command::AddNeed {
            id,
            title,
            statement,
            stakeholders,
            rationale,
            dry_run,
        } => commands::add_need::run(
            ctx,
            commands::add_need::AddNeedArgs {
                id,
                title,
                statement,
                stakeholders,
                rationale,
                dry_run,
            },
        ),
        Command::Lint { workspace: true } => {
            commands::workspace::run(ctx, &commands::workspace::Command::Lint)
        }
        Command::Lint { workspace: false } => commands::lint::run(ctx),
        Command::Context { id } => commands::context::run(ctx, &id),
        Command::Impact { base } => commands::impact::run(ctx, &base),
        Command::Trace { id } => commands::trace::run(ctx, id),
        Command::Coverage {
            strict,
            allow,
            short,
            workspace: true,
        } => commands::workspace::run(
            ctx,
            &commands::workspace::Command::Coverage {
                strict,
                allow,
                short,
            },
        ),
        Command::Coverage {
            strict,
            allow,
            short,
            workspace: false,
        } => commands::coverage::run(ctx, strict, &allow, short),
        Command::Graph { format } => commands::graph::run(ctx, format),
        Command::Baseline {
            version,
            dry_run,
            list,
        } => match version {
            Some(version) if !list => commands::baseline::run(ctx, version, dry_run),
            _ => commands::baseline::list(ctx),
        },
        Command::Export { format, output } => commands::export::run(ctx, format, output),
        Command::Diff { from, to } => commands::diff::run(ctx, from, to),
        Command::Scan => commands::scan::run(ctx),
        Command::Verify {
            results,
            check,
            dry_run,
            workspace: true,
        } => commands::workspace::run(
            ctx,
            &commands::workspace::Command::Verify(commands::verify::VerifyArgs {
                results,
                check,
                dry_run,
            }),
        ),
        Command::Verify {
            results,
            check,
            dry_run,
            workspace: false,
        } => commands::verify::run(
            ctx,
            commands::verify::VerifyArgs {
                results,
                check,
                dry_run,
            },
        ),
        Command::Review { id, note, dry_run } => {
            commands::review::run(ctx, commands::review::ReviewArgs { id, note, dry_run })
        }
        Command::Search {
            pattern,
            ignore_case,
            field,
        } => commands::search::run(
            ctx,
            commands::search::SearchArgs {
                pattern,
                ignore_case,
                field,
            },
        ),
        Command::Open { id } => commands::open::run(ctx, id),
        Command::Log { id } => commands::log::run(ctx, id),
        Command::InstallHook => commands::install_hook::run(ctx),
        Command::Rehash { all, dry_run } => commands::rehash::run(ctx, all, dry_run),
        Command::Report { output } => commands::report::run(ctx, output),
        Command::Schema { kind } => commands::schema::run(ctx, kind.as_deref()),
        Command::Explain { code } => commands::explain::run(ctx, code.as_deref()),
        Command::Interfaces(InterfacesCommand::Add {
            alias,
            url,
            reference,
            path,
            allow_file_url,
            dry_run,
        }) => commands::interfaces::add(
            ctx,
            commands::interfaces::AddArgs {
                alias,
                source: match path {
                    Some(path) => rqtk_core::InterfaceSource::path(path),
                    None => rqtk_core::InterfaceSource::git(
                        url.expect("clap requires a URL without --path"),
                        reference.expect("clap requires --ref without --path"),
                    ),
                },
                allow_file_url,
                dry_run,
            },
        ),
        Command::Interfaces(InterfacesCommand::Sync {
            alias,
            allow_file_url,
        }) => commands::interfaces::sync(
            ctx,
            commands::interfaces::SyncArgs {
                alias,
                allow_file_url,
            },
        ),
        Command::Interfaces(InterfacesCommand::Remove { alias }) => {
            commands::interfaces::remove(ctx, &alias)
        }
        Command::Interfaces(InterfacesCommand::List) => commands::interfaces::list(ctx),
        Command::Skills(SkillsCommand::List) => commands::skills::list(ctx),
        Command::Workspace(WorkspaceCommand::List) => commands::workspace::list(ctx),
        Command::Workspace(WorkspaceCommand::Init { dry_run }) => {
            commands::workspace::init(ctx, dry_run)
        }
        Command::Skills(SkillsCommand::Install {
            targets,
            dir,
            copy,
            instructions,
            force,
            dry_run,
        }) => commands::skills::install(
            ctx,
            &commands::skills::InstallArgs {
                targets,
                dir,
                copy,
                instructions,
                force,
                dry_run,
            },
        ),
    }
}
