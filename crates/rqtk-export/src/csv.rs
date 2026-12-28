use crate::{ExportError, Exporter};
use rqtk_core::{RequirementSet, Validated};
use std::path::Path;

/// One table of stakeholders, needs and requirements, top-down. The first seven columns are the
/// requirement columns of earlier versions, in the same order; `kind` tells the rows apart.
/// A stakeholder's name is its `title`. Lists are joined with `, `.
const HEADER: &str =
    "id,title,category,type,state,priority,verification_method,kind,satisfies,stakeholders\n";

pub struct CsvExporter;

impl Exporter for CsvExporter {
    fn export(&self, set: &RequirementSet<Validated>, out: &Path) -> Result<(), ExportError> {
        let mut csv = String::from(HEADER);
        for (id, s) in set.stakeholders() {
            push_row(
                &mut csv,
                [&id.0, &s.name, "", "", "", "", "", "stakeholder", "", ""],
            );
        }
        for (id, n) in set.needs() {
            let stakeholders = join(n.stakeholders.iter().map(|s| s.0.as_str()));
            let priority = n.priority.as_deref().unwrap_or("");
            push_row(
                &mut csv,
                [
                    &id.0,
                    &n.title,
                    "",
                    "",
                    &n.state,
                    priority,
                    "",
                    "need",
                    "",
                    &stakeholders,
                ],
            );
        }
        for (id, r) in set.requirements() {
            let satisfies = join(r.trace.satisfies.iter().map(|n| n.0.as_str()));
            push_row(
                &mut csv,
                [
                    &id.0,
                    &r.title,
                    &r.category,
                    &r.req_type,
                    &r.state,
                    &r.priority,
                    &r.verification.method,
                    "requirement",
                    &satisfies,
                    "",
                ],
            );
        }
        std::fs::write(out, csv)?;
        Ok(())
    }

    fn file_extension(&self) -> &str {
        "csv"
    }
}

fn push_row(csv: &mut String, fields: [&str; 10]) {
    csv.push_str(&fields.map(escape_csv).join(","));
    csv.push('\n');
}

fn join<'a>(items: impl Iterator<Item = &'a str>) -> String {
    items.collect::<Vec<_>>().join(", ")
}

fn escape_csv(text: &str) -> String {
    let escaped = text.replace('"', "\"\"");
    format!("\"{escaped}\"")
}
