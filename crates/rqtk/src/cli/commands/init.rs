use std::path::PathBuf;

use serde::Serialize;

use crate::cli::error::{CliError, IoContext};
use crate::cli::output::{self, Ctx, Exit, Usage};

/// `rqtk init --agents --json`: what init and the skill install did.
#[derive(Serialize, schemars::JsonSchema)]
pub struct WithSkills<'a> {
    pub init: &'a Report,
    pub skills: &'a super::skills::Report,
}

#[derive(Serialize, schemars::JsonSchema)]
pub struct Report {
    created: Vec<PathBuf>,
    dry_run: bool,
    /// The project name written to the config, taken from the project manifest or the
    /// directory name.
    project: String,
    /// The requirement ID prefix written to the config, derived from the project name.
    prefix: String,
    warnings: Vec<String>,
    /// The pre-commit hook, when `--hook` installed it.
    #[serde(skip_serializing_if = "Option::is_none")]
    hook: Option<PathBuf>,
    /// The workspace the new tree is inside, and whether its members include the tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<super::workspace::Membership>,
}

#[derive(Default)]
pub struct InitArgs<'a> {
    pub requirements_dir: Option<&'a str>,
    pub force: bool,
    /// Also create an example stakeholder and need.
    pub example: bool,
    /// Also install the git pre-commit hook.
    pub hook: bool,
    pub dry_run: bool,
}

pub fn run(ctx: &Ctx, args: &InitArgs<'_>) -> Result<Exit, CliError> {
    let report = execute(ctx, args)?;
    if ctx.json() {
        output::document("init", &report)?;
    } else {
        print(&report);
    }
    Ok(Exit::Ok)
}

pub fn execute(ctx: &Ctx, args: &InitArgs<'_>) -> Result<Report, CliError> {
    let root = &ctx.root;
    let dry_run = args.dry_run;
    let req_dir = args.requirements_dir.unwrap_or(".rqtk/requirements");
    let config_path = root.join(".rqtk/config.toml");
    if config_path.exists() && !args.force {
        return Err(CliError::Usage(Usage(format!(
            "refusing to overwrite {}; pass --force to replace it",
            config_path.display()
        ))));
    }

    let project = project_name(root);
    let prefix = default_prefix(&project);
    let mut files: Vec<(PathBuf, String)> =
        vec![(config_path, default_config_toml(req_dir, &project, &prefix))];
    if args.example {
        files.push((
            root.join(".rqtk/stakeholders/STK-0001.toml"),
            EXAMPLE_STAKEHOLDER_TOML.to_owned(),
        ));
        files.push((
            root.join(".rqtk/needs/NEED-0001.toml"),
            EXAMPLE_NEED_TOML.to_owned(),
        ));
    }
    let mut warnings = Vec::new();
    let in_git = std::path::absolute(root)
        .unwrap_or_else(|_| root.clone())
        .ancestors()
        .any(|dir| dir.join(".git").exists());
    if !in_git {
        warnings.push(
            "not inside a git repository: `impact`, `diff`, `log` and `baseline` need git history, and `verify` can't record a commit"
                .to_owned(),
        );
    }
    let dirs = [
        root.join(req_dir).join("USR"),
        root.join(req_dir).join("SYS"),
    ];

    if !dry_run {
        for dir in &dirs {
            std::fs::create_dir_all(dir).at(dir)?;
        }
        for (path, content) in &files {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).at(parent)?;
            }
            std::fs::write(path, content).at(path)?;
        }
    }

    let created = files
        .iter()
        .map(|(p, _)| p)
        .chain(&dirs)
        .map(|p| output::relative(p, root))
        .collect();
    let hook = match (args.hook, in_git) {
        (true, true) => Some(output::relative(
            &super::install_hook::install(root, dry_run)?.0,
            root,
        )),
        (true, false) => {
            warnings.push("--hook: no git repository to install the pre-commit hook in".to_owned());
            None
        }
        (false, _) => None,
    };
    let workspace = super::workspace::membership(root);
    Ok(Report {
        created,
        dry_run,
        project,
        prefix,
        warnings,
        hook,
        workspace,
    })
}

/// The default ID prefix for a project: an abbreviation of its name, after any npm scope.
/// One word is kept whole (`shop` gives `SHOP`). Of several words, those of up to three
/// characters are kept whole, as they are usually acronyms already, and longer ones give
/// their first letter: `firesat-obc` gives `FOBC`, `payment-service` gives `PS`. `REQ` when
/// the result doesn't start with a letter. It is only a default; projects pick their own.
fn default_prefix(project: &str) -> String {
    let name = project.rsplit('/').next().unwrap_or(project);
    let words: Vec<&str> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let prefix: String = match words.as_slice() {
        [word] => word.to_string(),
        words => words
            .iter()
            .map(|w| if w.len() <= 3 { w } else { &w[..1] })
            .collect(),
    }
    .to_ascii_uppercase();
    if prefix.starts_with(|c: char| c.is_ascii_alphabetic()) {
        prefix
    } else {
        "REQ".to_owned()
    }
}

/// The project's name from its manifest (Cargo.toml, pyproject.toml, package.json, go.mod),
/// or else the directory name.
fn project_name(root: &std::path::Path) -> String {
    let read = |file: &str| std::fs::read_to_string(root.join(file)).ok();
    let from_toml = |file: &str, keys: &[&str]| -> Option<String> {
        let value: toml::Value = toml::from_str(&read(file)?).ok()?;
        let mut v = &value;
        for key in keys {
            v = v.get(key)?;
        }
        v.as_str().map(str::to_owned)
    };
    from_toml("Cargo.toml", &["package", "name"])
        .or_else(|| from_toml("pyproject.toml", &["project", "name"]))
        .or_else(|| from_toml("pyproject.toml", &["tool", "poetry", "name"]))
        .or_else(|| {
            let json: serde_json::Value = serde_json::from_str(&read("package.json")?).ok()?;
            json.get("name")?.as_str().map(str::to_owned)
        })
        .or_else(|| {
            let module = read("go.mod")?
                .lines()
                .find_map(|l| l.strip_prefix("module "))?
                .trim()
                .to_owned();
            Some(module.rsplit('/').next().unwrap_or(&module).to_owned())
        })
        .or_else(|| {
            root.canonicalize()
                .ok()?
                .file_name()?
                .to_str()
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Project".to_owned())
}

pub fn print(report: &Report) {
    let label = if report.dry_run {
        "Would initialize repository"
    } else {
        "Repository initialized"
    };
    let shown: Vec<String> = report
        .created
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    let mut pairs: Vec<(&str, &str)> = vec![
        ("project", report.project.as_str()),
        ("prefix", report.prefix.as_str()),
    ];
    pairs.extend(shown.iter().map(|p| ("create", p.as_str())));
    let hook = report.hook.as_ref().map(|h| h.display().to_string());
    if let Some(hook) = &hook {
        pairs.push(("hook", hook.as_str()));
    }
    output::success(label, &pairs);
    for warning in &report.warnings {
        output::warning(warning);
    }
    match &report.workspace {
        Some(ws) if ws.member => output::success(
            "Member of the workspace",
            &[("workspace", &ws.file.display().to_string())],
        ),
        Some(ws) => output::warning(&format!(
            "not a member of the workspace in {}: add \"{}\" to `members` so `--workspace` checks it",
            ws.file.display(),
            ws.entry
        )),
        None => {}
    }
}

const EXAMPLE_STAKEHOLDER_TOML: &str = r#"id = "STK-0001"
name = "Example Stakeholder"
role = "System Engineer"
organization = "Example Org"

[concerns]
primary = ["Functionality", "Reliability"]
secondary = []

[authority]
sign_off_required = false
"#;

const EXAMPLE_NEED_TOML: &str = r#"id = "NEED-0001"
title = "Example Stakeholder Need"
state = "Draft"
stakeholders = ["STK-0001"]
statement = "The system shall fulfil this example stakeholder need."
rationale = "Example rationale."
"#;

fn default_config_toml(requirements_dir: &str, project: &str, prefix: &str) -> String {
    let project = project.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        r#"schema_version = 1

[repository]
requirements_dir = "{requirements_dir}"
stakeholders_dir = ".rqtk/stakeholders"
needs_dir = ".rqtk/needs"
required_files = []
required_dirs = []

[project]
name = "{project}"
version = "0.1.0"

[identification]
id_separator = "-"
prefix = "{prefix}"
zero_padding = 4

[categories.USR]
name = "User"
level = 1
is_root = true
layer = "user"

[categories.SYS]
name = "System"
level = 2
layer = "system"

[types]
allowed = ["Functional", "Performance", "Interface", "Constraint", "Design"]

[verification]
methods = ["Test", "Analysis", "Inspection", "Demonstration"]
levels = ["Unit", "Integration", "System", "Acceptance"]
phases = ["Development", "Pre-release", "Release"]

[lifecycle]
states = ["Draft", "Review", "Approved", "Implemented", "Verified", "Deprecated"]
default_state = "Draft"

[priority]
levels = ["Critical", "High", "Medium", "Low"]

[criticality]
levels = ["Safety-Critical", "Mission-Critical", "Non-Critical"]

[validation]
require_rationale = true
require_verification_method = true
require_parent_for_categories = []
forbid_orphans = false
forbid_circular_traces = true
allow_tbd = false
allow_tbr = false
shall_keywords = ["shall"]
forbidden_keywords = []
"#
    )
}
