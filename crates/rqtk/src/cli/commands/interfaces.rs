//! `rqtk interfaces add | sync | remove | list`: consume interface requirements published
//! by other repositories.

use rqtk_core::sync::{SyncOptions, SyncedSource};
use rqtk_core::vendor::{self, LOCK_PATH, Lockfile, VENDOR_DIR};
use rqtk_core::{InterfaceSource, SourceKind, load_config};
use serde::Serialize;

use crate::cli::error::CliError;
use crate::cli::output::{self, Ctx, Exit, Usage};

/// Printed by every `add` and `sync`: what is vendored comes from someone else.
pub const UNTRUSTED_WARNING: &str = "Vendored interface content comes from the provider's repository. \
Review the changes to .rqtk/vendor/ and .rqtk/interfaces.lock before committing them: \
an untrusted provider controls the requirements and spec files you pull in.";

fn warn(ctx: &Ctx) {
    if ctx.json() {
        eprintln!("warning: {UNTRUSTED_WARNING}");
    } else {
        output::warning(UNTRUSTED_WARNING);
    }
}

fn config_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.root.join(rqtk_core::repository::CONFIG_PATH)
}

pub struct AddArgs {
    pub alias: String,
    pub source: InterfaceSource,
    pub allow_file_url: bool,
    pub dry_run: bool,
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct AddReport<'a> {
    alias: &'a str,
    /// The provider's git URL; `null` for a path source.
    git: Option<&'a str>,
    #[serde(rename = "ref")]
    reference: Option<&'a str>,
    /// Another tree of this repository, relative to this one; `null` for a git source.
    path: Option<&'a str>,
    written: bool,
    /// Set for a git source, whose content comes from someone else.
    warning: Option<&'static str>,
}

pub fn add(ctx: &Ctx, args: AddArgs) -> Result<Exit, CliError> {
    if !vendor::valid_alias(&args.alias) {
        return Err(Usage(format!(
            "invalid alias `{}`: use letters, digits, `-` and `_`",
            args.alias
        ))
        .into());
    }
    let kind = args.source.kind().map_err(Usage)?;
    match kind {
        SourceKind::Git { url, .. } => {
            warn(ctx);
            vendor::check_url(url, args.allow_file_url).map_err(Usage)?;
        }
        SourceKind::Path(path) => {
            if std::path::Path::new(path).has_root() {
                return Err(Usage(format!(
                    "--path `{path}` is absolute; give the other tree's directory relative to this one"
                ))
                .into());
            }
        }
    }
    let config = load_config(&config_path(ctx))?;
    if config.interfaces.contains_key(&args.alias) {
        return Err(Usage(format!(
            "interface source `{}` is already declared; remove it first or edit .rqtk/config.toml",
            args.alias
        ))
        .into());
    }
    if !args.dry_run {
        vendor::declare_source(&ctx.root, &args.alias, &args.source)?;
    }
    let (git, reference, path) = match kind {
        SourceKind::Git { url, reference } => (Some(url), Some(reference), None),
        SourceKind::Path(path) => (None, None, Some(path)),
    };
    if ctx.json() {
        output::document(
            "interfaces-add",
            &AddReport {
                alias: &args.alias,
                git,
                reference,
                path,
                written: !args.dry_run,
                warning: git.map(|_| UNTRUSTED_WARNING),
            },
        )?;
    } else {
        let label = if args.dry_run {
            "Dry run: interface source not written"
        } else {
            "Interface source added"
        };
        let next = match kind {
            SourceKind::Git { .. } if args.allow_file_url => {
                format!("rqtk interfaces sync {} --allow-file-url", args.alias)
            }
            SourceKind::Git { .. } => format!("rqtk interfaces sync {}", args.alias),
            SourceKind::Path(_) => "rqtk lint  (path sources are read in place)".to_owned(),
        };
        let mut fields: Vec<(&str, &str)> = vec![("alias", &args.alias)];
        fields.extend(git.map(|g| ("git", g)));
        fields.extend(reference.map(|r| ("ref", r)));
        fields.extend(path.map(|p| ("path", p)));
        fields.push(("next", &next));
        output::success(label, &fields);
    }
    Ok(Exit::Ok)
}

pub struct SyncArgs {
    pub alias: Option<String>,
    pub allow_file_url: bool,
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct SyncReport<'a> {
    sources: &'a [SyncedSource],
    warning: &'static str,
}

pub fn sync(ctx: &Ctx, args: SyncArgs) -> Result<Exit, CliError> {
    warn(ctx);
    let config = load_config(&config_path(ctx))?;
    let options = SyncOptions {
        alias: args.alias.clone(),
        allow_file_url: args.allow_file_url,
    };
    // Bad input is a usage error, reported before anything is fetched.
    rqtk_core::sync::targets(&config, &options).map_err(Usage)?;
    let sources = rqtk_core::sync::sync(&ctx.root, &options)?;
    for warning in sources.iter().flat_map(|s| &s.warnings) {
        if ctx.json() {
            eprintln!("warning: {}", output::safe(warning));
        } else {
            output::warning(warning);
        }
    }
    if ctx.json() {
        output::document(
            "interfaces-sync",
            &SyncReport {
                sources: &sources,
                warning: UNTRUSTED_WARNING,
            },
        )?;
        return Ok(Exit::Ok);
    }
    if sources.is_empty() {
        output::success("No interface sources declared", &[]);
        return Ok(Exit::Ok);
    }
    for s in &sources {
        let label = if s.changed {
            format!("Synced {}", s.alias)
        } else {
            format!("{} is up to date", s.alias)
        };
        let commit = vendor::short_commit(&s.commit);
        let requirements = s.requirements.to_string();
        output::success(
            &label,
            &[
                (
                    "ref",
                    &format!("{} ({:?})", s.reference, s.ref_kind).to_lowercase(),
                ),
                ("commit", commit),
                ("requirements", &requirements),
            ],
        );
    }
    if sources.iter().any(|s| s.changed) {
        println!(
            "\n  Review with `git diff -- {VENDOR_DIR} {LOCK_PATH}`; `rqtk coverage` shows the requirements this puts under review."
        );
    }
    Ok(Exit::Ok)
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct RemoveReport<'a> {
    alias: &'a str,
    removed: bool,
}

pub fn remove(ctx: &Ctx, alias: &str) -> Result<Exit, CliError> {
    // Read the lockfile before touching anything, so a corrupt one stops the removal
    // before the config is edited.
    Lockfile::read(&ctx.root)?;
    let declared = vendor::undeclare_source(&ctx.root, alias)?;
    let vendored = rqtk_core::sync::remove(&ctx.root, alias)?;
    if !declared && !vendored {
        return Err(Usage(format!(
            "no interface source `{alias}` is declared or vendored"
        ))
        .into());
    }
    if ctx.json() {
        output::document(
            "interfaces-remove",
            &RemoveReport {
                alias,
                removed: true,
            },
        )?;
    } else {
        output::success(
            "Interface source removed",
            &[
                ("alias", alias),
                (
                    "next",
                    "rqtk lint  (lists consumes links that still name it)",
                ),
            ],
        );
    }
    Ok(Exit::Ok)
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct ListReport<'a> {
    sources: &'a [Listed],
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct Listed {
    alias: String,
    /// The provider's git URL; `null` for a path source.
    git: Option<String>,
    #[serde(rename = "ref")]
    reference: Option<String>,
    /// Another tree of this repository, relative to this one; `null` for a git source.
    path: Option<String>,
    /// The commit a git source is synced to; `null` for a path source or one not synced.
    commit: Option<String>,
    /// Interface requirements vendored, or read from a path source's tree.
    requirements: usize,
}

pub fn list(ctx: &Ctx) -> Result<Exit, CliError> {
    let config = load_config(&config_path(ctx))?;
    let lock = Lockfile::read(&ctx.root)?.unwrap_or_default();
    let git = rqtk_core::git::GitContext::open(&ctx.root)?;
    let listed: Vec<Listed> = config
        .interfaces
        .iter()
        .map(|(alias, source)| {
            let locked = lock.sources.get(alias);
            let requirements = match source.kind() {
                Ok(SourceKind::Path(path)) => {
                    vendor::load_path_source(&ctx.root, alias, path, &git).map_or(0, |r| r.len())
                }
                _ => locked.map_or(0, |l| l.requirements.len()),
            };
            Listed {
                alias: alias.clone(),
                git: source.git.clone(),
                reference: source.reference.clone(),
                path: source.path.clone(),
                commit: locked
                    .filter(|_| !source.is_path())
                    .map(|l| l.commit.clone()),
                requirements,
            }
        })
        .collect();
    if ctx.json() {
        output::document("interfaces-list", &ListReport { sources: &listed })?;
        return Ok(Exit::Ok);
    }
    if listed.is_empty() {
        println!(
            "  No interface sources. Add one with `rqtk interfaces add <alias> <url> --ref <ref>`."
        );
        return Ok(Exit::Ok);
    }
    for l in &listed {
        let count = l.requirements.to_string();
        output::section(&l.alias, "");
        let mut rows: Vec<(&str, &str)> = Vec::new();
        if let Some(path) = &l.path {
            rows.push(("path", path));
        } else {
            let commit = l
                .commit
                .as_deref()
                .map_or("not synced", vendor::short_commit);
            rows.push(("git", l.git.as_deref().unwrap_or("")));
            rows.push(("ref", l.reference.as_deref().unwrap_or("")));
            rows.push(("commit", commit));
        }
        rows.push(("requirements", &count));
        for (k, v) in rows {
            println!("     {k:<14}{}", output::safe(v));
        }
    }
    Ok(Exit::Ok)
}
