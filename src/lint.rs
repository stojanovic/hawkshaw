//! `hawkshaw decision-file lint`: checks a decision log for whoever writes it.
//!
//! The review itself is lenient, since a flawed log is no reason to stop it. The
//! linter is strict, and reports everything at once, in words an agent can act on.
//! A log without problems always loads.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::decisions::{in_repository, nearest_line, VERSION};

/// What a lint found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// There is no log, which is fine: it is optional.
    Missing,
    Clean {
        decisions: usize,
        places: usize,
    },
    Problems(Vec<String>),
}

impl Outcome {
    /// The report on the log at `path`, for a person or an agent.
    pub fn report(&self, path: &Path) -> String {
        let path = path.display();
        match self {
            Outcome::Missing => format!("{path}: no such file, nothing to check"),
            Outcome::Clean { decisions, places } => {
                format!("{path}: ok (decisions: {decisions}, places: {places})")
            }
            Outcome::Problems(problems) => {
                format!("{path}: not valid\n  - {}", problems.join("\n  - "))
            }
        }
    }
}

/// Check the log at `path`, relative to the repository rooted at `root`.
pub fn lint(root: &Path, path: &Path) -> Outcome {
    let bytes = match std::fs::read(root.join(path)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Outcome::Missing,
        Err(error) => return Outcome::Problems(vec![error.to_string()]),
    };
    let log: Value = match serde_json::from_slice(&bytes) {
        Ok(log) => log,
        Err(error) => return Outcome::Problems(vec![format!("invalid JSON: {error}")]),
    };
    let mut linter = Linter {
        root,
        ids: HashSet::new(),
        places: 0,
        problems: Vec::new(),
    };
    let decisions = linter.log(&log);
    if linter.problems.is_empty() {
        Outcome::Clean {
            decisions,
            places: linter.places,
        }
    } else {
        Outcome::Problems(linter.problems)
    }
}

struct Linter<'a> {
    root: &'a Path,
    ids: HashSet<String>,
    places: usize,
    problems: Vec<String>,
}

impl Linter<'_> {
    fn problem(&mut self, at: &str, what: impl std::fmt::Display) {
        self.problems.push(format!("{at}: {what}"));
    }

    /// Check the whole log, and count its decisions.
    fn log(&mut self, log: &Value) -> usize {
        // Another version has other rules, so there is nothing more to say.
        if log["version"].as_u64() != Some(VERSION) {
            self.problem("version", format!("must be {VERSION}"));
            return 0;
        }
        let Some(decisions) = log["decisions"].as_array() else {
            self.problem("decisions", "must be a list");
            return 0;
        };
        for (i, decision) in decisions.iter().enumerate() {
            self.decision(&format!("decisions[{i}]"), decision);
        }
        decisions.len()
    }

    fn decision(&mut self, at: &str, decision: &Value) {
        let Some(decision) = decision.as_object() else {
            return self.problem(at, "must be an object");
        };
        // Name it by its id as well, which is easier to find than a position.
        let id = match decision.get("id") {
            Some(Value::String(id)) if !id.trim().is_empty() => Some(id.clone()),
            Some(Value::Number(id)) if id.is_u64() => Some(id.to_string()),
            _ => None,
        };
        let at = match &id {
            Some(id) => format!("{at} ({id})"),
            None => at.to_string(),
        };
        match id {
            None => self.problem(&at, "id must be a text or a whole number"),
            Some(id) if self.ids.contains(&id) => self.problem(&at, "id is already used above"),
            Some(id) => {
                self.ids.insert(id);
            }
        }
        for field in ["title", "problem", "reasoning"] {
            self.text(&at, decision, field);
        }
        let class = decision.get("class").and_then(Value::as_str);
        if !matches!(class, Some("answer" | "migrate" | "repair" | "undo")) {
            self.problem(&at, "class must be answer, migrate, repair or undo");
        }
        let reviewed = match decision.get("reviewed") {
            None => false,
            Some(Value::Bool(reviewed)) => *reviewed,
            Some(_) => {
                self.problem(&at, "reviewed must be true or false");
                false
            }
        };
        match decision.get("places").and_then(Value::as_array) {
            Some(places) if !places.is_empty() => {
                self.places += places.len();
                for (i, place) in places.iter().enumerate() {
                    self.place(&format!("{at}.places[{i}]"), place, reviewed);
                }
            }
            _ => self.problem(&at, "places must list at least one place"),
        }
    }

    /// The code of a `reviewed` decision may well have moved on, so it is not
    /// looked up.
    fn place(&mut self, at: &str, place: &Value, reviewed: bool) {
        let Some(place) = place.as_object() else {
            return self.problem(at, "must be an object");
        };
        let file = self.text(at, place, "file");
        let text = self.text(at, place, "text");
        let line = self.count(at, place.get("line"), "line");
        let lines = match place.get("lines") {
            None => Some(1),
            lines => self.count(at, lines, "lines"),
        };
        let Some(file) = file else { return };
        let path = Path::new(file);
        if !in_repository(path) {
            return self.problem(at, "file must be a path from the repository root");
        }
        if reviewed {
            return;
        }
        let Ok(content) = std::fs::read(self.root.join(path)) else {
            return self.problem(at, format!("cannot read {file}"));
        };
        let content = String::from_utf8_lossy(&content);
        // Whichever of these is missing has been reported.
        if let Some(((text, line), lines)) = text.zip(line).zip(lines) {
            self.lookup(at, file, &content, text, line, lines);
        }
    }

    fn lookup(&mut self, at: &str, file: &str, content: &str, text: &str, line: u32, lines: u32) {
        if text.trim() != text {
            return self.problem(at, "text must not start or end with spaces");
        }
        let Some(found) = nearest_line(content, text, line) else {
            return self.problem(at, format!("no line of {file} reads {text:?}"));
        };
        let left = content.lines().count() - found as usize + 1;
        if lines as usize > left {
            let what = format!("lines is {lines}, but {file} ends {left} lines from there");
            self.problem(at, what);
        }
    }

    /// A field that must hold some text.
    fn text<'v>(&mut self, at: &str, of: &'v Map<String, Value>, field: &str) -> Option<&'v str> {
        let text = of.get(field).and_then(Value::as_str);
        let text = text.filter(|text| !text.trim().is_empty());
        if text.is_none() {
            self.problem(at, format!("{field} must be a text that is not empty"));
        }
        text
    }

    /// A field that must hold a whole number from 1.
    fn count(&mut self, at: &str, value: Option<&Value>, field: &str) -> Option<u32> {
        let number = value.and_then(Value::as_u64);
        let number = number.and_then(|n| u32::try_from(n).ok());
        let number = number.filter(|n| *n > 0);
        if number.is_none() {
            self.problem(at, format!("{field} must be a whole number from 1"));
        }
        number
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions;
    use serde_json::json;

    const LOG: &str = "log.json";

    fn lint_text(log: &str) -> (Outcome, decisions::Log) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.ts"), "one\n  two\nthree\n").unwrap();
        std::fs::write(dir.path().join(LOG), log).unwrap();
        let path = Path::new(LOG);
        (lint(dir.path(), path), decisions::load(dir.path(), path))
    }

    /// The problems with a log of these decisions.
    fn problems(decisions: Value) -> Vec<String> {
        let log = json!({"version": 1, "decisions": decisions});
        match lint_text(&log.to_string()).0 {
            Outcome::Problems(problems) => problems,
            _ => Vec::new(),
        }
    }

    fn good() -> Value {
        json!({"id": "D-1", "title": "t", "class": "answer", "problem": "p", "reasoning": "r",
            "places": [{"file": "a.ts", "line": 1, "text": "two", "lines": 2}]})
    }

    /// `good()` with one field of the decision, or of its place, replaced.
    fn with(pointer: &str, value: Value) -> Value {
        let mut decision = good();
        *decision.pointer_mut(pointer).unwrap() = value;
        json!([decision])
    }

    #[test]
    fn a_clean_log_is_counted_and_loads() {
        let mut second = good();
        second["id"] = json!(2);
        second["extra"] = json!("ignored");
        second["places"][0].as_object_mut().unwrap().remove("lines");
        let log = json!({"version": 1, "decisions": [good(), second]});
        let (outcome, loaded) = lint_text(&log.to_string());
        let clean = Outcome::Clean {
            decisions: 2,
            places: 2,
        };
        assert_eq!(outcome, clean);
        assert_eq!(loaded.notice, None);
        assert_eq!(loaded.decisions.len(), 2);
        assert_eq!(
            outcome.report(Path::new(LOG)),
            "log.json: ok (decisions: 2, places: 2)"
        );
    }

    #[test]
    fn a_log_that_cannot_be_read_as_one_is_a_single_problem() {
        for (log, problem) in [
            ("{", "invalid JSON"),
            ("[]", "version: must be 1"),
            (r#"{"version":2}"#, "version: must be 1"),
            (r#"{"version":1}"#, "decisions: must be a list"),
        ] {
            let report = lint_text(log).0.report(Path::new(LOG));
            assert!(report.contains(problem), "{report}");
            assert_eq!(report.lines().count(), 2, "{report}");
        }
        let dir = tempfile::tempdir().unwrap();
        let missing = lint(dir.path(), Path::new(LOG));
        assert_eq!(missing, Outcome::Missing);
        assert!(missing.report(Path::new(LOG)).contains("no such file"));
        // A directory is there, but it is no log.
        let directory = lint(dir.path(), Path::new("."));
        assert!(matches!(directory, Outcome::Problems(_)));
    }

    #[test]
    fn each_mistake_is_named_with_its_place() {
        for (pointer, value, problem) in [
            ("/id", json!(" "), "decisions[0]: id must be"),
            ("/id", json!(1.5), "decisions[0]: id must be"),
            ("/title", json!(""), "decisions[0] (D-1): title must be"),
            ("/problem", json!(3), "(D-1): problem must be"),
            ("/reasoning", json!(null), "(D-1): reasoning must be"),
            ("/class", json!("Answer"), "(D-1): class must be"),
            ("/places", json!([]), "(D-1): places must list"),
            ("/places/0", json!(1), "(D-1).places[0]: must be an object"),
            ("/places/0/file", json!(null), "places[0]: file must be"),
            (
                "/places/0/file",
                json!("../a.ts"),
                "from the repository root",
            ),
            ("/places/0/file", json!("b.ts"), "cannot read b.ts"),
            ("/places/0/line", json!(0), "line must be a whole number"),
            ("/places/0/line", json!(1u64 << 32), "line must be a whole"),
            ("/places/0/text", json!(" two"), "text must not start"),
            (
                "/places/0/text",
                json!("tow"),
                r#"no line of a.ts reads "tow""#,
            ),
            (
                "/places/0/lines",
                json!("2"),
                "lines must be a whole number",
            ),
            ("/places/0/lines", json!(3), "ends 2 lines from there"),
        ] {
            let found = problems(with(pointer, value));
            assert_eq!(found.len(), 1, "{pointer}: {found:?}");
            assert!(found[0].contains(problem), "{pointer}: {found:?}");
        }
        assert_eq!(problems(json!([1])), ["decisions[0]: must be an object"]);
        assert_eq!(
            problems(json!([good(), good()])),
            ["decisions[1] (D-1): id is already used above"]
        );
        // The code of a reviewed decision may be gone, but its fields still count.
        let mut done = with("/places/0/text", json!("gone"));
        done[0]["reviewed"] = json!(true);
        assert!(problems(done.clone()).is_empty());
        done[0]["reviewed"] = json!("yes");
        let found = problems(done);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("reviewed must be true or false"));
        // All of them at once.
        assert_eq!(problems(json!([{}])).len(), 6);
    }
}
