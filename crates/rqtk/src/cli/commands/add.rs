use std::path::PathBuf;

use rqtk_core::io::create_toml_file;
use rqtk_core::{NeedId, RequirementId, RequirementSet, ScaffoldInput, VerificationActivity};
use serde::Serialize;

use crate::cli::error::CliError;
use crate::cli::output::{self, Ctx, Exit, Usage};

pub struct AddArgs {
    pub category: String,
    pub req_type: String,
    pub title: String,
    pub statement: String,
    pub rationale: Option<String>,
    pub parents: Vec<String>,
    pub satisfies: Vec<String>,
    pub priority: Option<String>,
    pub method: Option<String>,
    pub level: Option<String>,
    pub phase: Option<String>,
    pub criteria: Option<String>,
    pub activities: Vec<String>,
    pub dry_run: bool,
}

/// JSON shape shared by the `add*` commands.
#[derive(Serialize, schemars::JsonSchema)]
pub struct Created<'a, T: Serialize> {
    pub id: &'a str,
    pub path: PathBuf,
    pub dry_run: bool,
    pub item: &'a T,
}

/// Write `item` to `path` (unless dry-running) and report it. JSON output shows `view`,
/// which may add computed fields (such as the content hash) that the file leaves out.
pub fn finish<T: Serialize>(
    ctx: &Ctx,
    kind: &str,
    id: &str,
    path: PathBuf,
    item: &T,
    view: &T,
    dry_run: bool,
) -> Result<Exit, CliError> {
    if !dry_run {
        create_toml_file(&path, item)?;
    }
    let path = output::relative(&path, &ctx.root);
    if ctx.json() {
        output::document(
            &format!("add-{}", kind.to_lowercase()),
            &Created {
                id,
                path,
                dry_run,
                item: view,
            },
        )?;
    } else if dry_run {
        println!(
            "# would create {}\n{}",
            path.display(),
            toml::to_string_pretty(item)?
        );
    } else {
        output::success(
            &format!("{kind} created"),
            &[("id", id), ("file", &path.display().to_string())],
        );
    }
    Ok(Exit::Ok)
}

/// Report an item added to an existing file (which the caller has already written).
pub fn finish_edit<T: Serialize>(
    ctx: &Ctx,
    kind: &str,
    id: &str,
    path: &std::path::Path,
    item: &T,
    dry_run: bool,
) -> Result<Exit, CliError> {
    let path = output::relative(path, &ctx.root);
    if ctx.json() {
        output::document(
            &format!("add-{}", kind.to_lowercase()),
            &Created {
                id,
                path,
                dry_run,
                item,
            },
        )?;
    } else if dry_run {
        println!(
            "# would add to {}\n{}",
            path.display(),
            toml::to_string_pretty(item)?
        );
    } else {
        output::success(
            &format!("{kind} added"),
            &[("id", id), ("file", &path.display().to_string())],
        );
    }
    Ok(Exit::Ok)
}

pub fn run(ctx: &Ctx, args: AddArgs) -> Result<Exit, CliError> {
    let set = RequirementSet::load_from_repo_root(&ctx.root)?;
    let cfg = set.config();
    check_new_requirement(
        &set,
        &args.category,
        &args.req_type,
        &args.parents,
        &args.satisfies,
    )?;
    let one_of = |what: &str, value: &Option<String>, allowed: &[String]| match value {
        Some(v) if !allowed.contains(v) => Err(Usage(format!(
            "unknown {what} `{v}`; expected one of: {}",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    };
    one_of("priority", &args.priority, &cfg.priority.levels)?;
    one_of(
        "verification method",
        &args.method,
        &cfg.verification.methods,
    )?;
    one_of("verification level", &args.level, &cfg.verification.levels)?;
    one_of("verification phase", &args.phase, &cfg.verification.phases)?;

    let mut req = set.scaffold_requirement(ScaffoldInput {
        category: &args.category,
        req_type: &args.req_type,
        title: &args.title,
        statement: &args.statement,
        rationale: args.rationale.as_deref(),
    });
    req.trace.parents = args.parents.into_iter().map(RequirementId).collect();
    req.trace.satisfies = args.satisfies.into_iter().map(NeedId).collect();
    if let Some(priority) = args.priority {
        req.priority = priority;
    }
    let v = &mut req.verification;
    v.method = args.method.unwrap_or_else(|| v.method.clone());
    v.level = args.level.unwrap_or_else(|| v.level.clone());
    v.phase = args.phase.unwrap_or_else(|| v.phase.clone());
    v.success_criteria = args.criteria;
    for name in args.activities {
        let id = set.next_activity_id(&req);
        req.verification
            .activities
            .push(VerificationActivity::new(id, name));
    }

    let path = set
        .category_dir(&args.category)
        .join(format!("{}.toml", req.id));
    let mut view = req.clone();
    // `rqtk add` writes no `[interface]` table, so there are no spec files to hash.
    view.content_hash = Some(req.compute_content_hash(None));
    finish(
        ctx,
        "Requirement",
        &req.id.0,
        path,
        &req,
        &view,
        args.dry_run,
    )
}

/// Check that a requirement of `category` and `req_type`, with these parents and needs, may
/// be created in `set`: the category and type are configured, a category that needs a parent
/// gets one, and every parent and need exists.
pub fn check_new_requirement<S>(
    set: &RequirementSet<S>,
    category: &str,
    req_type: &str,
    parents: &[String],
    satisfies: &[String],
) -> Result<(), CliError> {
    let cfg = set.config();
    if !cfg.categories.contains_key(category) {
        let known: Vec<&str> = cfg.categories.keys().map(String::as_str).collect();
        return Err(CliError::Usage(Usage(format!(
            "unknown category `{category}`; expected one of: {}",
            known.join(", ")
        ))));
    }
    if !cfg.req_types.allowed.iter().any(|t| t == req_type) {
        return Err(CliError::Usage(Usage(format!(
            "unknown type `{req_type}`; expected one of: {}",
            cfg.req_types.allowed.join(", ")
        ))));
    }
    if parents.is_empty()
        && cfg
            .validation
            .require_parent_for_categories
            .iter()
            .any(|c| c == category)
    {
        return Err(CliError::Usage(Usage(format!(
            "category `{category}` requires a parent; pass --parent <ID>"
        ))));
    }
    for parent in parents {
        if !set
            .requirements()
            .contains_key(&RequirementId(parent.clone()))
        {
            return Err(CliError::Usage(Usage(format!(
                "no requirement with ID `{parent}`"
            ))));
        }
    }
    for need in satisfies {
        if !set.needs().contains_key(&NeedId(need.clone())) {
            return Err(CliError::Usage(Usage(format!("no need with ID `{need}`"))));
        }
    }
    Ok(())
}
