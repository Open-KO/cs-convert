//! CONV-058: the report tab. What each source's scan found, the last build's `report.json` (errors, warnings and
//! missing references), and the index's unknown and damaged entries.

use cs_tool_shell::{Rect, Ui};

use super::{BuildResult, grid::LineList};
use crate::studio::{Index, StatusKind, Studio, preview::read_report};

pub(crate) struct ReportTab {
    pub(crate) list: LineList,
}

impl ReportTab {
    pub(crate) fn new() -> Self {
        Self {
            list: LineList::new(
                "report",
                "Report",
                640.0,
                vec!["Scan a source or build to see a report.".into()],
            ),
        }
    }

    pub(crate) fn refresh(&mut self, studio: &Studio, index: &Index, build: Option<&BuildResult>) {
        self.list.items = lines(studio, index, build);
        self.list.grid.selected = None;
    }

    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, rect: Rect) {
        self.list.show(ui, rect);
    }
}

/// The report as lines, in sections.
pub(crate) fn lines(studio: &Studio, index: &Index, build: Option<&BuildResult>) -> Vec<String> {
    let mut lines = Vec::new();
    for source in studio.sources() {
        lines.push(format!(
            "Source {} ({}): {}",
            source.id,
            source.kind,
            source.path.display()
        ));
        let Some(scan) = studio.scan_of(&source.id) else {
            lines.push("  not scanned".into());
            continue;
        };
        lines.push(format!(
            "  version {}: {}",
            scan.version_line(),
            scan.version_detail
        ));
        let count = |kind: StatusKind| {
            scan.files
                .iter()
                .filter(|file| file.status.kind() == kind)
                .count()
        };
        lines.push(format!(
            "  {}: {} understood, {} unused, {} unknown, {} damaged",
            crate::studio::counted(scan.files.len(), "file", "files"),
            count(StatusKind::Understood),
            count(StatusKind::Unused),
            count(StatusKind::Unknown),
            count(StatusKind::Damaged),
        ));
        if !scan.reference_walk.is_empty() {
            lines.push(format!("  reference walk: {}", scan.reference_walk));
        }
    }

    if let Some(build) = build {
        lines.push(format!("Last build: {}", build.output.display()));
        match &build.result {
            Ok(code) => lines.push(format!("  finished with exit code {code}")),
            Err(error) => lines.push(format!("  failed: {error}")),
        }
        match read_report(&build.output.join("report.json")) {
            None => lines.push("  no report.json".into()),
            Some(report) => {
                if report.stopped_early {
                    lines.push("  the conversion stopped early; no package was written".into());
                }
                lines.push(format!(
                    "  {}, {}, {}",
                    crate::studio::counted(report.errors.len(), "error", "errors"),
                    crate::studio::counted(report.warnings.len(), "warning", "warnings"),
                    crate::studio::counted(
                        report.missing_references.len(),
                        "missing reference",
                        "missing references"
                    )
                ));
                for (title, section) in [
                    ("error", &report.errors),
                    ("warning", &report.warnings),
                    ("missing", &report.missing_references),
                ] {
                    lines.extend(section.iter().map(|line| format!("  {title}: {line}")));
                }
            }
        }
    }

    let flagged: Vec<String> = index
        .entries()
        .iter()
        .filter(|entry| matches!(entry.status.kind(), StatusKind::Unknown | StatusKind::Damaged))
        .map(|entry| {
            let sources: Vec<&str> = entry
                .locations
                .iter()
                .map(|location| location.source.as_str())
                .collect();
            format!("  {}: {} (in {})", entry.name, entry.status, sources.join(", "))
        })
        .collect();
    if !index.entries().is_empty() {
        lines.push(format!("Unknown and damaged index entries: {}", flagged.len()));
        lines.extend(flagged);
    }
    if lines.is_empty() {
        lines.push("Scan a source or build to see a report.".into());
    }
    lines
}
