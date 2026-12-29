//! The decision log: what an agent decided while writing the change, and why.
//!
//! Another tool writes `.hawkshaw/decisions-log.json` in the repository root.
//! hawkshaw reads it and, only if asked to, clears out what has been reviewed. Each decision has a [Decision4] class, which says
//! what it would take to put right, and names the places in the code it is
//! about. The file is optional, and nothing wrong with it ever stops a review.
//!
//! [Decision4]: https://github.com/Habitat-Thinking/decision4

use std::ops::RangeInclusive;
use std::path::{Component, Path};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

/// Where the log lives unless configured, relative to the repository root.
pub const DEFAULT_PATH: &str = ".hawkshaw/decisions-log.json";

/// The only format version understood here.
pub const VERSION: u64 = 1;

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

    /// The letter on the bookmark beside a line.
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
    /// Set by hawkshaw once the code it is about is dealt with. The next review
    /// clears it out.
    #[serde(default)]
    pub reviewed: bool,
}

impl Decision {
    /// Whether `entry` of the log is this decision, word for word. One that was
    /// rewritten during the review is not what the reviewer saw.
    fn is(&self, entry: &Value) -> bool {
        let mut written = self.clone();
        for place in &mut written.places {
            place.found = None;
            place.hunks.clear();
        }
        Decision::deserialize(entry).is_ok_and(|entry| entry == written)
    }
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
    /// How many lines the place covers, from that line down.
    #[serde(default = "one")]
    pub lines: u32,
    /// Where the line is now, or `None` when it is gone (the place is stale).
    #[serde(skip)]
    pub found: Option<u32>,
    /// The hunks under review that show any of its lines, as file and hunk.
    #[serde(skip)]
    pub hunks: Vec<(usize, usize)>,
}

fn one() -> u32 {
    1
}

impl Place {
    /// The lines it covers now, unless it is stale.
    pub fn range(&self) -> Option<RangeInclusive<u32>> {
        let last = |first: u32| first.saturating_add(self.lines.max(1) - 1);
        self.found.map(|first| first..=last(first))
    }

    pub fn covers(&self, line: u32) -> bool {
        self.range().is_some_and(|range| range.contains(&line))
    }
}

/// The decisions in review order, and a notice when the file was unusable.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Log {
    pub decisions: Vec<Decision>,
    pub notice: Option<String>,
}

/// Read the log at `path`, relative to the repository rooted at `root`, and find
/// every place in the working tree as it is now.
pub fn load(root: &Path, path: &Path) -> Log {
    let unusable = |reason: &str| Log {
        decisions: Vec::new(),
        notice: Some(format!("decisions not shown: {}: {reason}", path.display())),
    };
    let bytes = match std::fs::read(root.join(path)) {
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

fn parse(bytes: &[u8]) -> Result<Vec<Decision>, String> {
    #[derive(Deserialize)]
    struct File {
        decisions: Vec<Decision>,
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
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

/// Mark `decisions` as reviewed in the log at `path`.
pub fn mark_reviewed(root: &Path, path: &Path, decisions: &[Decision]) -> Result<()> {
    rewrite(root, path, decisions, |entries, is_one| {
        for entry in entries.iter_mut().filter(|entry| is_one(entry)) {
            entry["reviewed"] = true.into();
        }
    })
}

/// Take `decisions` out of the log at `path`.
pub fn remove(root: &Path, path: &Path, decisions: &[Decision]) -> Result<()> {
    rewrite(root, path, decisions, |entries, is_one| {
        entries.retain(|entry| !is_one(entry));
    })
}

/// Change the entries of `decisions` in the log. It is read again first, so what
/// was added since stays, and so does every field hawkshaw does not know.
fn rewrite(
    root: &Path,
    path: &Path,
    decisions: &[Decision],
    change: impl Fn(&mut Vec<Value>, &dyn Fn(&Value) -> bool),
) -> Result<()> {
    if decisions.is_empty() {
        return Ok(());
    }
    let path = root.join(path);
    let mut log: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    let entries = log["decisions"].as_array_mut().context("no decisions")?;
    change(entries, &|entry| decisions.iter().any(|d| d.is(entry)));
    std::fs::write(&path, format!("{log:#}\n"))?;
    Ok(())
}

/// Where `place` is now, if its line is still there.
fn find(root: &Path, place: &Place) -> Option<u32> {
    let path = Path::new(&place.file);
    if !in_repository(path) {
        return None;
    }
    let bytes = std::fs::read(root.join(path)).ok()?;
    nearest_line(&String::from_utf8_lossy(&bytes), &place.text, place.line)
}

/// Whether `path`, taken from the repository root, cannot lead out of it.
pub fn in_repository(path: &Path) -> bool {
    path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// The line of `content` that reads `text`, the nearest to `line` if several do.
pub fn nearest_line(content: &str, text: &str, line: u32) -> Option<u32> {
    content
        .lines()
        .zip(1u32..)
        .filter(|(candidate, _)| candidate.trim() == text.trim())
        .map(|(_, number)| number)
        .min_by_key(|number| number.abs_diff(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_from(root: &Path) -> Log {
        load(root, Path::new(DEFAULT_PATH))
    }

    fn root_with(log: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".hawkshaw")).unwrap();
        std::fs::write(dir.path().join(DEFAULT_PATH), log).unwrap();
        dir
    }

    fn decision(id: &str, class: &str) -> String {
        format!(r#"{{"id":{id},"title":"t","class":"{class}"}}"#)
    }

    #[test]
    fn no_file_means_no_decisions_and_no_notice() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_from(dir.path()), Log::default());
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
        let log = load_from(root_with(&log).path());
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
                {"file":"a","line":1,"text":"x","column":4},
                {"file":"a","line":1,"text":"x","lines":3}]}]}"#;
        let log = load_from(root_with(log).path());
        let lines: Vec<u32> = log.decisions[0].places.iter().map(|p| p.lines).collect();
        assert_eq!(lines, [1, 3]);
    }

    #[test]
    fn an_unusable_file_gives_a_notice() {
        for (content, reason) in [
            ("{", "EOF"),
            ("[]", "unknown version null"),
            (r#"{"version":2}"#, "unknown version 2"),
            (r#"{"version":1}"#, "missing field"),
        ] {
            let log = load_from(root_with(content).path());
            assert!(log.decisions.is_empty());
            assert!(log.notice.unwrap().contains(reason), "{content}");
        }
        // Something that is there but cannot be read as a file.
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(DEFAULT_PATH)).unwrap();
        assert!(load_from(dir.path()).notice.is_some());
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
                lines: 1,
                hunks: Vec::new(),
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

    #[test]
    fn a_place_covers_its_lines_once_found() {
        let mut place = Place {
            file: "a".to_string(),
            line: 1,
            text: "x".to_string(),
            lines: 3,
            found: Some(5),
            hunks: Vec::new(),
        };
        assert_eq!(place.range(), Some(5..=7));
        assert!(place.covers(7) && !place.covers(8));
        // Nonsense from the log is harmless.
        place.lines = 0;
        assert_eq!(place.range(), Some(5..=5));
        place.lines = u32::MAX;
        assert_eq!(place.range(), Some(5..=u32::MAX));
        place.found = None;
        assert!(!place.covers(5));
    }

    #[test]
    fn reviewed_decisions_are_marked_and_removed_in_place() {
        let entries = [decision("1", "undo"), decision("2", "answer")].join(",");
        let log = format!(r#"{{"version":1,"plan":"x","decisions":[{entries}]}}"#);
        let dir = root_with(&log);
        let (root, path) = (dir.path(), Path::new(DEFAULT_PATH));
        let written = || std::fs::read_to_string(root.join(path)).unwrap();
        let mut answer = load_from(root).decisions.remove(0);

        // Nothing to change leaves the file alone.
        mark_reviewed(root, path, &[]).unwrap();
        assert_eq!(written(), log);

        mark_reviewed(root, path, std::slice::from_ref(&answer)).unwrap();
        let reviewed = |log: Log| log.decisions.iter().map(|d| d.reviewed).collect::<Vec<_>>();
        assert_eq!(reviewed(load_from(root)), [true, false]);
        // What hawkshaw does not know is kept, and so is the order.
        assert!(written().starts_with("{\n  \"version\": 1,\n  \"plan\": \"x\","));

        // A decision that reads differently now is not the one to remove.
        remove(root, path, std::slice::from_ref(&answer)).unwrap();
        assert_eq!(load_from(root).decisions.len(), 2);
        answer.reviewed = true;
        remove(root, path, &[answer.clone()]).unwrap();
        assert_eq!(reviewed(load_from(root)), [false]);

        std::fs::write(root.join(path), "{}").unwrap();
        assert!(remove(root, path, &[answer]).is_err());
    }
}
