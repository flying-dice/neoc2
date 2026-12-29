//! What has been tried on each system, as a table in Markdown.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::{Deserialize, Serialize};

/// Of one step on one system. The worse one is the greater one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Outcome {
    #[default]
    #[serde(rename = "not run")]
    NotRun,
    #[serde(rename = "passed")]
    Passed,
    #[serde(rename = "failed")]
    Failed,
}

impl Outcome {
    fn name(self) -> &'static str {
        match self {
            Self::NotRun => "not run",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

/// A file of results, in JSON. The build and the installation can each have one for a system.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Results {
    pub system: String,
    /// As the records of the release have it.
    pub source: String,
    pub compile: Outcome,
    pub link: Outcome,
    pub install: Outcome,
    pub check: Outcome,
    pub run: Outcome,
}

impl Results {
    fn steps(&self) -> [Outcome; 5] {
        [self.compile, self.link, self.install, self.check, self.run]
    }
}

/// A table for these systems from the files `*.json` in `folder`, which must all be of `source`, and whether it is good:
/// nothing failed, and with `require_all` everything passed. A system without a file is unverified. Of two results for a
/// step, the worse one counts.
pub fn report(
    systems: &BTreeSet<String>,
    source: &str,
    folder: &Path,
    require_all: bool,
) -> Result<(String, bool), String> {
    let mut found: BTreeMap<String, [Outcome; 5]> = BTreeMap::new();
    let failed = |error| crate::in_file(folder, &error);
    for entry in fs::read_dir(folder).map_err(failed)? {
        let path = entry.map_err(failed)?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let results: Results = serde_json::from_slice(&crate::read(&path)?)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        if !systems.contains(&results.system) {
            return Err(format!(
                "{}: the package does not name the system `{}`",
                path.display(),
                results.system
            ));
        }
        if results.source != source {
            return Err(format!(
                "{}: it is of source `{}`, not `{source}`",
                path.display(),
                results.source
            ));
        }
        let steps = results.steps();
        let all = found.entry(results.system).or_default();
        for (all, step) in all.iter_mut().zip(steps) {
            *all = (*all).max(step);
        }
    }
    let mut table =
        "| System | Source compilation | Native linking | Installation | Checker | Execution |\n\
         |---|---|---|---|---|---|\n"
            .to_owned();
    let mut is_good = true;
    for system in systems {
        let steps = found.get(system);
        is_good &= steps.map_or(!require_all, |steps| {
            steps
                .iter()
                .all(|&step| step == Outcome::Passed || (step == Outcome::NotRun && !require_all))
        });
        let cells = steps.map_or(["unverified"; 5], |steps| steps.map(Outcome::name));
        table += &format!("| {system} | {} |\n", cells.join(" | "));
    }
    Ok((table, is_good))
}
