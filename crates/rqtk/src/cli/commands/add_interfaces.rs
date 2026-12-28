//! `rqtk add-interfaces <spec>`: one interface requirement per operation of an OpenAPI or
//! AsyncAPI document, for the operations no requirement of the tree names yet.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use rqtk_core::io::create_toml_file;
use rqtk_core::model::{Interface, SpecEntry};
use rqtk_core::spec::{self, DirFiles, codes, element_pointer};
use rqtk_core::{NeedId, RequirementId, RequirementSet, ScaffoldInput, VerificationActivity};
use serde::Serialize;

use crate::cli::error::CliError;
use crate::cli::output::{self, Ctx, Exit, Usage};

pub struct AddInterfacesArgs {
    pub spec: String,
    pub category: String,
    pub req_type: String,
    pub subject: Option<String>,
    pub parents: Vec<String>,
    pub satisfies: Vec<String>,
    pub dry_run: bool,
}

#[derive(Serialize, schemars::JsonSchema)]
pub(crate) struct Report {
    /// The document, relative to the tree root.
    spec: String,
    /// `openapi` or `asyncapi`.
    format: &'static str,
    /// The document's `info.title`.
    title: Option<String>,
    /// One requirement per operation that no spec entry of the tree named yet.
    created: Vec<Created>,
    /// Operations a spec entry of the tree already names: left alone.
    existing: usize,
    /// Requirements whose element on this document no longer resolves: the document has
    /// dropped or renamed what they name.
    stale: Vec<Stale>,
    dry_run: bool,
}

#[derive(Serialize, schemars::JsonSchema)]
struct Created {
    id: String,
    path: PathBuf,
    element: String,
    /// The operation, such as `GET /users/{id}` or `send userSignedUp`.
    operation: String,
}

#[derive(Serialize, schemars::JsonSchema)]
struct Stale {
    id: String,
    element: String,
}

pub fn run(ctx: &Ctx, args: AddInterfacesArgs) -> Result<Exit, CliError> {
    let set = RequirementSet::load_from_repo_root(&ctx.root)?;
    super::add::check_new_requirement(
        &set,
        &args.category,
        &args.req_type,
        &args.parents,
        &args.satisfies,
    )?;
    let spec_path = tree_relative(&args.spec)?;
    let doc = spec::operations(&DirFiles::working_tree(&ctx.root), &spec_path)
        .map_err(|e| Usage(format!("{}: {e}", args.spec)))?;

    // What the tree's spec entries on this document already name, and which of them no
    // longer resolve.
    let mut named = BTreeSet::new();
    let mut stale = Vec::new();
    for (id, req) in set.requirements() {
        let Some(interface) = &req.interface else {
            continue;
        };
        let problems = set
            .spec_resolution(id)
            .map(|r| r.problems.as_slice())
            .unwrap_or_default();
        for (i, entry) in interface.specs.iter().enumerate() {
            let Some(element) = &entry.element else {
                continue;
            };
            if tree_relative(&entry.path).ok().as_deref() != Some(spec_path.as_str()) {
                continue;
            }
            named.extend(element_pointer(element));
            if problems
                .iter()
                .any(|p| p.entry == Some(i) && p.code == codes::UNRESOLVED)
            {
                stale.push(Stale {
                    id: id.0.clone(),
                    element: element.clone(),
                });
            }
        }
    }

    let cfg = set.config();
    let shall = cfg
        .validation
        .shall_keywords
        .first()
        .map_or("shall", String::as_str);
    let subject = args.subject.clone().unwrap_or_else(|| match &doc.title {
        Some(title) => format!("The {title} interface"),
        None => "The interface".to_owned(),
    });
    let mut next = NextId::new(&set, &args.category);
    let mut existing = 0;
    let mut created = Vec::new();
    for op in &doc.operations {
        if element_pointer(&op.element).is_some_and(|p| named.contains(&p)) {
            existing += 1;
            continue;
        }
        let title = op.summary.clone().unwrap_or_else(|| op.label.clone());
        let statement = format!(
            "{subject} {shall} provide the `{}` operation as `{spec_path}` specifies it.",
            op.label
        );
        let rationale = format!(
            "Requirements that rely on `{}` trace to it through this requirement, which changes when the operation or anything it references changes in `{spec_path}`.",
            op.label
        );
        let mut req = set.scaffold_requirement(ScaffoldInput {
            category: &args.category,
            req_type: &args.req_type,
            title: &title,
            statement: &statement,
            rationale: Some(&rationale),
        });
        req.id = next.take();
        req.trace.parents = args.parents.iter().cloned().map(RequirementId).collect();
        req.trace.satisfies = args.satisfies.iter().cloned().map(NeedId).collect();
        req.verification.success_criteria = Some(format!(
            "`{}` behaves as `{spec_path}` specifies.",
            op.label
        ));
        let activity = set.next_activity_id(&req);
        req.verification.activities.push(VerificationActivity::new(
            activity,
            format!("`{}` conforms to the document", op.label),
        ));
        req.interface = Some(Interface {
            specs: vec![SpecEntry {
                format: doc.format.to_owned(),
                path: spec_path.clone(),
                element: Some(op.element.clone()),
            }],
        });
        let path = set
            .category_dir(&args.category)
            .join(format!("{}.toml", req.id));
        if !args.dry_run {
            create_toml_file(&path, &req)?;
        }
        created.push(Created {
            id: req.id.0.clone(),
            path: output::relative(&path, &ctx.root),
            element: op.element.clone(),
            operation: op.label.clone(),
        });
    }

    let report = Report {
        spec: spec_path,
        format: doc.format,
        title: doc.title,
        created,
        existing,
        stale,
        dry_run: args.dry_run,
    };
    if ctx.json() {
        output::document("add-interfaces", &report)?;
    } else {
        print(&report);
    }
    Ok(Exit::Ok)
}

fn print(report: &Report) {
    let verb = if report.dry_run {
        "would create"
    } else {
        "created"
    };
    let created = report.created.len().to_string();
    let existing = report.existing.to_string();
    output::success(
        &format!("Interface requirements for {}", report.spec),
        &[(verb, &created), ("already named", &existing)],
    );
    for c in &report.created {
        println!("  {}  {}", c.id, output::printable(&c.operation));
    }
    if !report.stale.is_empty() {
        output::warning(&format!(
            "{} requirement(s) name an element the document no longer has:",
            report.stale.len()
        ));
        for s in &report.stale {
            eprintln!("  {}  {}", s.id, output::printable(&s.element));
        }
    }
}

/// `path` as a `/`-separated path relative to the tree root, refusing absolute paths and
/// paths that leave the tree.
fn tree_relative(path: &str) -> Result<String, Usage> {
    let mut parts = Vec::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            _ => {
                return Err(Usage(format!(
                    "`{path}` must be a path inside the tree, relative to its root"
                )));
            }
        }
    }
    if parts.is_empty() {
        return Err(Usage(format!("`{path}` names no file")));
    }
    Ok(parts.join("/"))
}

/// Consecutive requirement IDs in one category, from the first free one.
struct NextId {
    prefix: String,
    number: usize,
    width: usize,
}

impl NextId {
    fn new<S>(set: &RequirementSet<S>, category: &str) -> Self {
        let first = set.next_requirement_id(category);
        let ident = &set.config().identification;
        let prefix = format!(
            "{}{sep}{category}{sep}",
            ident.prefix,
            sep = ident.id_separator
        );
        let number = first
            .0
            .strip_prefix(&prefix)
            .and_then(|n| n.parse().ok())
            .unwrap_or(1);
        Self {
            prefix,
            number,
            width: ident.zero_padding,
        }
    }

    fn take(&mut self) -> RequirementId {
        let id = RequirementId(format!(
            "{}{:0width$}",
            self.prefix,
            self.number,
            width = self.width
        ));
        self.number += 1;
        id
    }
}
