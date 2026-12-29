//! The decision log: what an agent decided while writing the change, and why.
//!
//! Another tool writes `.hawkshaw/decisions-log.json` in the repository root;
//! hawkshaw only reads it. Each decision has a [Decision4] class, which says
//! what it would take to put right, and names the places in the code it is
//! about. The file is optional, and nothing wrong with it ever stops a review.
//!
//! [Decision4]: https://github.com/Habitat-Thinking/decision4

use std::path::{Component, Path};

use serde::Deserialize;

/// Where the log lives, relative to the repository root.
pub const PATH: &str = ".hawkshaw/decisions-log.json";

/// The only format version understood here.
const VERSION: u64 = 1;

/// What it takes to put a wrong decision right, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(from = "String")]
pub enum Class {
    /// A revert.
    Undo,
    /// Real work, within the team.
    Repair,
    /// A class this version does not know. Decision4 treats anything
    /// unclassified as at least a repair, and never as an undo.
    Unknown,
    /// A coordinated change that involves other people.
    Migrate,
    /// Nothing unmakes it; it can only be answered for.
    Answer,
}

impl From<String> for Class {
    fn from(name: String) -> Class {
        match name.trim().to_ascii_lowercase().as_str() {
            "undo" => Class::Undo,
            "repair" => Class::Repair,
            "migrate" => Class::Migrate,
            "answer" => Class::Answer,
            _ => Class::Unknown,
        }
    }
}

impl Class {
    /// Every class, in the order they are reviewed.
    pub const REVIEW_ORDER: [Class; 5] = [
        Class::Answer,
        Class::Migrate,
        Class::Unknown,
        Class::Repair,
        Class::Undo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Class::Undo => "undo",
            Class::Repair => "repair",
            Class::Unknown => "unknown",
            Class::Migrate => "migrate",
            Class::Answer => "answer",
        }
    }

    /// The one-character mark shown beside a line.
    pub fn mark(self) -> char {
        match self {
            Class::Undo => 'U',
            Class::Repair => 'R',
            Class::Unknown => '?',
            Class::Migrate => 'M',
            Class::Answer => 'A',
        }
    }
}

/// One decision. Fields this version does not know are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Decision {
    pub id: Id,
    pub title: String,
    pub class: Class,
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub reasoning: String,
    /// The code it is about, most important first.
    #[serde(default)]
    pub places: Vec<Place>,
}

/// A decision's identifier, written as either a string or a number.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Id {
    Text(String),
    Number(u64),
}

impl std::fmt::Display for Id {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Id::Text(text) => f.write_str(text),
            Id::Number(number) => write!(f, "{number}"),
        }
    }
}

/// A line of code a decision is about.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Place {
    pub file: String,
    /// The line when the log was written. Later edits may have moved it.
    pub line: u32,
    /// That line without the spaces around it, which is what finds it again.
    pub text: String,
    /// Where the line is now, or `None` when it is gone (the place is stale).
    #[serde(skip)]
    pub found: Option<u32>,
    /// The file and hunk under review that show the line, if any.
    #[serde(skip)]
    pub hunk: Option<(usize, usize)>,
}

/// The decisions in review order, and a notice when the file was unusable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Log {
    pub decisions: Vec<Decision>,
    pub notice: Option<String>,
}

/// Read the log of the repository rooted at `root`, and find every place in the
/// working tree as it is now.
pub fn load(root: &Path) -> Log {
    let bytes = match std::fs::read(root.join(PATH)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Log::default(),
        Err(error) => return unusable(&error.to_string()),
    };
    match parse(&bytes) {
        Ok(mut decisions) => {
            for place in decisions.iter_mut().flat_map(|d| &mut d.places) {
                place.found = find(root, place);
            }
            Log {
                decisions,
                notice: None,
            }
        }
        Err(reason) => unusable(&reason),
    }
}

fn unusable(reason: &str) -> Log {
    Log {
        decisions: Vec::new(),
        notice: Some(format!("decisions not shown: {PATH}: {reason}")),
    }
}

fn parse(bytes: &[u8]) -> Result<Vec<Decision>, String> {
    #[derive(Deserialize)]
    struct File {
        decisions: Vec<Decision>,
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    // The version comes first: another one may well not parse as this one.
    let version = &value["version"];
    if version.as_u64() != Some(VERSION) {
        return Err(format!("unknown version {version}"));
    }
    let mut file: File = serde_json::from_value(value).map_err(|e| e.to_string())?;
    // A stable sort, so that each class keeps the order of the log.
    file.decisions.sort_by_key(|d| std::cmp::Reverse(d.class));
    Ok(file.decisions)
}

/// The line that reads `place.text`, the nearest to `place.line` if several do.
fn find(root: &Path, place: &Place) -> Option<u32> {
    let path = Path::new(&place.file);
    // Only files of this repository.
    if !path.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let bytes = std::fs::read(root.join(path)).ok()?;
    let text = place.text.trim();
    String::from_utf8_lossy(&bytes)
        .lines()
        .zip(1u32..)
        .filter(|(line, _)| line.trim() == text)
        .map(|(_, number)| number)
        .min_by_key(|number| number.abs_diff(place.line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root_with(log: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".hawkshaw")).unwrap();
        std::fs::write(dir.path().join(PATH), log).unwrap();
        dir
    }

    fn decision(id: &str, class: &str) -> String {
        format!(r#"{{"id":{id},"title":"t","class":"{class}"}}"#)
    }

    #[test]
    fn no_file_means_no_decisions_and_no_notice() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), Log::default());
    }

    #[test]
    fn decisions_are_put_in_review_order() {
        let entries = [
            decision("1", "undo"),
            decision("\"D-2\"", "repair"),
            decision("3", "answer"),
            decision("4", "Migrate"),
            decision("5", "repair"),
            decision("6", "novel"),
        ];
        let log = format!(r#"{{"version":1,"decisions":[{}]}}"#, entries.join(","));
        let log = load(root_with(&log).path());
        assert_eq!(log.notice, None);
        let order: Vec<_> = log
            .decisions
            .iter()
            .map(|d| (d.id.to_string(), d.class.label(), d.class.mark()))
            .collect();
        let expected = [
            ("3", "answer", 'A'),
            ("4", "migrate", 'M'),
            ("6", "unknown", '?'),
            ("D-2", "repair", 'R'),
            ("5", "repair", 'R'),
            ("1", "undo", 'U'),
        ];
        assert_eq!(order, expected.map(|(id, l, m)| (id.to_string(), l, m)));
        assert!(Class::REVIEW_ORDER.is_sorted_by(|a, b| a > b));
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let log = r#"{"version":1,"plan":"x","decisions":[
            {"id":1,"title":"t","class":"repair","owner":"me","places":[
                {"file":"a","line":1,"text":"x","column":4}]}]}"#;
        let log = load(root_with(log).path());
        assert_eq!(log.decisions[0].places.len(), 1);
    }

    #[test]
    fn an_unusable_file_gives_a_notice() {
        for (content, reason) in [
            ("{", "EOF"),
            ("[]", "unknown version null"),
            (r#"{"version":2}"#, "unknown version 2"),
            (r#"{"version":1}"#, "missing field"),
        ] {
            let log = load(root_with(content).path());
            assert!(log.decisions.is_empty());
            assert!(log.notice.unwrap().contains(reason), "{content}");
        }
        // Something that is there but cannot be read as a file.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(PATH)).unwrap();
        assert!(load(dir.path()).notice.is_some());
    }

    #[test]
    fn places_are_found_by_their_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.ts"), "x\n  same();\ny\nz\n\tsame();\r\n").unwrap();
        let at = |file: &str, line, text: &str| {
            let place = Place {
                file: file.to_string(),
                line,
                text: text.to_string(),
                found: None,
                hunk: None,
            };
            find(dir.path(), &place)
        };
        // Moved since, and of several the nearest.
        assert_eq!(at("a.ts", 90, "x"), Some(1));
        assert_eq!(at("a.ts", 1, "same();"), Some(2));
        assert_eq!(at("a.ts", 4, " same(); "), Some(5));
        // Stale: the line, or the whole file, is gone.
        assert_eq!(at("a.ts", 1, "gone();"), None);
        assert_eq!(at("b.ts", 1, "x"), None);
        // Never outside the repository.
        assert_eq!(at("../a.ts", 1, "x"), None);
        assert_eq!(at(dir.path().join("a.ts").to_str().unwrap(), 1, "x"), None);
    }
}
