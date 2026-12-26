//! Merge conflicts: finding them, showing each one as a hunk, and resolving
//! them in the working tree.
//!
//! A conflicted file is normally full of `<<<<<<<` … `>>>>>>>` *regions*. Each
//! becomes one hunk, with our side as the old text and their side as the new.
//! Resolving a region rewrites just that part of the file; once no markers are
//! left the file is staged, which is what tells git the conflict is over.
//!
//! A conflict can also have no regions: one side deleted the file, it is binary,
//! or someone already edited the markers away. Such a file is a single hunk,
//! recognisable by its empty `raw_patch`, that is resolved as a whole.
//!
//! Everything here works on bytes, so text in any encoding survives untouched.

use std::fs::{self, Permissions};
use std::ops::Range;
use std::path::Path;

use anyhow::{bail, ensure, Context, Result};
use git2::build::CheckoutBuilder;
use git2::{Index, IndexEntry, IndexTime, Oid, Patch, Repository};

use super::snapshot::parse_patch;
use crate::model::{DiffRow, FileEntry, FileStatus, Hunk, Verdict};

/// Unchanged lines shown on each side of a region, as in an ordinary diff.
const CONTEXT_LINES: usize = 3;

/// Index stages of a conflicted path: the common ancestor, ours, and theirs.
const ANCESTOR: i32 = 1;
const OURS: i32 = 2;
const THEIRS: i32 = 3;

const CHANGED_ON_DISK: &str = "the file changed on disk, press r to refresh";

/// How to settle a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Ours,
    Theirs,
    /// Our side followed by theirs.
    Both,
    /// The file exactly as it is in the working tree.
    Working,
}

/// What a resolution changed, kept so that it can be undone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Resolution {
    before: Option<(Vec<u8>, Permissions)>,
    after: Option<Vec<u8>>,
    /// Mode and blob of the ancestor, our, and their index entries.
    stages: [Option<(u32, Oid)>; 3],
}

/// The paths git holds as conflicted, in index order.
pub fn paths(index: &Index) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    for conflict in index.conflicts()? {
        let conflict = conflict?;
        // A conflict always has at least one side, all under the same path.
        let sides = [conflict.our, conflict.their, conflict.ancestor];
        for entry in sides.into_iter().flatten().take(1) {
            // Paths that are not UTF-8 are left out, as in the main snapshot.
            paths.extend(String::from_utf8(entry.path));
        }
    }
    Ok(paths)
}

/// Build the entry for one conflicted path.
pub fn build(repo: &Repository, index: &Index, path: &str) -> Result<FileEntry> {
    let content = read(repo, path)?.map(|(bytes, _)| bytes);
    let regions = parse(content.as_deref().unwrap_or_default());
    let hunks = match &content {
        Some(bytes) if !regions.is_empty() => region_hunks(bytes, &regions),
        _ => vec![whole_file_hunk(repo, index, path, content.as_deref())?],
    };
    Ok(FileEntry::new(path, FileStatus::Conflicted, hunks))
}

/// Settle hunk `hunk_idx` of `file`. On an error nothing has changed.
pub fn resolve(
    repo: &Repository,
    file: &FileEntry,
    hunk_idx: usize,
    choice: Choice,
) -> Result<Resolution> {
    let path = super::apply::path_str(&file.path)?;
    let mut index = repo.index()?;
    index.read(true)?;
    let stages = [ANCESTOR, OURS, THEIRS].map(|stage| side(&index, path, stage));
    ensure!(stages.iter().any(Option::is_some), CHANGED_ON_DISK);
    ensure!(
        stages.iter().flatten().all(|(mode, _)| is_regular(*mode)),
        "not a regular file on every side, resolve it with git"
    );

    let before = read(repo, path)?;
    let bytes = before.as_ref().map(|(bytes, _)| bytes.as_slice());
    let outcome = if file.hunks[hunk_idx].raw_patch.is_empty() {
        resolve_whole(repo, &mut index, path, bytes, &stages, choice)
    } else {
        resolve_region(repo, &mut index, file, hunk_idx, path, bytes, choice)
    };
    if let Err(error) = outcome {
        // The index may be locked by another git process, say. Put the file
        // back, so that what is on disk still matches what is on screen.
        write(repo, path, before.as_ref())?;
        return Err(error);
    }
    let after = read(repo, path)?.map(|(bytes, _)| bytes);
    Ok(Resolution {
        before,
        after,
        stages,
    })
}

/// Reverse a [`resolve`]: the file gets its markers back and the index its
/// conflict. Refuses if the file has been edited since, rather than lose that.
pub fn unresolve(repo: &Repository, file: &FileEntry, resolution: &Resolution) -> Result<()> {
    let path = super::apply::path_str(&file.path)?;
    let current = read(repo, path)?.map(|(bytes, _)| bytes);
    ensure!(
        current == resolution.after,
        "cannot undo: the file was edited since"
    );
    let mut index = repo.index()?;
    index.read(true)?;
    if index.get_path(Path::new(path), 0).is_some() {
        index.remove(Path::new(path), 0)?;
    }
    for (stage, side) in [ANCESTOR, OURS, THEIRS].iter().zip(resolution.stages) {
        if let Some((mode, id)) = side {
            index.add(&stage_entry(path, *stage, mode, id))?;
        }
    }
    index.write()?;
    write(repo, path, resolution.before.as_ref())
}

fn resolve_region(
    repo: &Repository,
    index: &mut Index,
    file: &FileEntry,
    hunk_idx: usize,
    path: &str,
    bytes: Option<&[u8]>,
    choice: Choice,
) -> Result<()> {
    let bytes = bytes.context(CHANGED_ON_DISK)?;
    // Regions resolved earlier are gone from the file; the rest keep their order.
    let position = file.hunks[..hunk_idx]
        .iter()
        .filter(|h| h.verdict != Verdict::Resolved)
        .count();
    let regions = parse(bytes);
    let region = regions
        .get(position)
        .filter(|r| r.text(bytes) == file.hunks[hunk_idx].raw_patch)
        .context(CHANGED_ON_DISK)?;
    ensure!(
        !region.ambiguous,
        "more than one ======= line, so the sides are unclear: edit the file, then press r"
    );

    let mut resolved = bytes[..region.all.start].to_vec();
    match choice {
        Choice::Ours => resolved.extend(&bytes[region.ours.clone()]),
        Choice::Theirs => resolved.extend(&bytes[region.theirs.clone()]),
        Choice::Both => {
            resolved.extend(&bytes[region.ours.clone()]);
            resolved.extend(&bytes[region.theirs.clone()]);
        }
        Choice::Working => bail!("choose a side: 1 ours, 2 theirs, 3 both"),
    }
    resolved.extend(&bytes[region.all.end..]);

    // Settling the last region is what stages the file, which stray markers rule
    // out. Say so, or the session would end with the conflict quietly in place.
    let settled = parse(&resolved).is_empty();
    ensure!(
        !settled || !has_markers(&resolved),
        "stray conflict markers would be left over: edit the file, then press r"
    );
    fs::write(super::apply::workdir(repo)?.join(path), &resolved)?;
    if settled {
        index.add_path(Path::new(path))?;
        index.write()?;
    }
    Ok(())
}

fn resolve_whole(
    repo: &Repository,
    index: &mut Index,
    path: &str,
    bytes: Option<&[u8]>,
    stages: &[Option<(u32, Oid)>; 3],
    choice: Choice,
) -> Result<()> {
    let keep = match choice {
        Choice::Both => bail!("this conflict covers the whole file: choose 1 ours or 2 theirs"),
        Choice::Working => {
            ensure!(
                !has_markers(bytes.unwrap_or_default()),
                "the file still has conflict markers: edit it, then press r"
            );
            bytes.is_some()
        }
        Choice::Ours | Choice::Theirs => {
            let ours = choice == Choice::Ours;
            let taken = stages[if ours { 1 } else { 2 }];
            if taken.is_some() {
                // A checkout, not a plain write of the blob, so that line-ending
                // conversion and the executable bit are applied as git would.
                let mut checkout = CheckoutBuilder::new();
                checkout
                    .path(path)
                    .disable_pathspec_match(true)
                    .force()
                    .update_index(false)
                    .use_ours(ours)
                    .use_theirs(!ours);
                repo.checkout_index(Some(index), Some(&mut checkout))?;
            } else {
                write(repo, path, None)?;
            }
            taken.is_some()
        }
    };
    if keep {
        index.add_path(Path::new(path))?;
    } else {
        index.remove_path(Path::new(path))?;
    }
    index.write()?;
    Ok(())
}

/// The file's content and permissions, or `None` when it is absent. A symlink
/// or directory in its place counts as absent content but cannot be resolved.
fn read(repo: &Repository, path: &str) -> Result<Option<(Vec<u8>, Permissions)>> {
    let path = super::apply::workdir(repo)?.join(path);
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Ok(Some((fs::read(&path)?, meta.permissions()))),
        _ => Ok(None),
    }
}

/// Write the file back as [`read`] found it, or delete it.
fn write(repo: &Repository, path: &str, content: Option<&(Vec<u8>, Permissions)>) -> Result<()> {
    let path = super::apply::workdir(repo)?.join(path);
    if let Some((bytes, permissions)) = content {
        // Deleting a directory's last file may have taken the directory too.
        fs::create_dir_all(path.parent().context("the file has no directory")?)?;
        fs::write(&path, bytes)?;
        fs::set_permissions(&path, permissions.clone())?;
    } else if path.is_file() {
        fs::remove_file(&path)?;
    }
    Ok(())
}

fn side(index: &Index, path: &str, stage: i32) -> Option<(u32, Oid)> {
    index
        .get_path(Path::new(path), stage)
        .map(|entry| (entry.mode, entry.id))
}

fn is_regular(mode: u32) -> bool {
    mode & 0o170000 == 0o100000
}

fn stage_entry(path: &str, stage: i32, mode: u32, id: Oid) -> IndexEntry {
    IndexEntry {
        ctime: IndexTime::new(0, 0),
        mtime: IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        // Bits 12 and 13 of the flags hold the stage.
        flags: (stage as u16) << 12,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

/// One `<<<<<<<` … `>>>>>>>` region, as byte ranges into the file.
#[derive(Default)]
struct Region {
    /// The whole region, marker lines included.
    all: Range<usize>,
    ours: Range<usize>,
    theirs: Range<usize>,
    /// Zero-based line of the opening marker.
    line: usize,
    our_name: String,
    their_name: String,
    /// The content itself has marker-like lines, so where one side ends and the
    /// other begins is anyone's guess.
    ambiguous: bool,
}

impl Region {
    fn text(&self, bytes: &[u8]) -> String {
        String::from_utf8_lossy(&bytes[self.all.clone()]).into_owned()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Outside,
    Ours,
    /// The common ancestor, which the `diff3` and `zdiff3` styles include.
    Base,
    Theirs,
}

/// Find every complete region. An unfinished one is ignored here and caught by
/// [`has_markers`] before anything is staged.
fn parse(bytes: &[u8]) -> Vec<Region> {
    let mut regions = Vec::new();
    let mut region = Region::default();
    let mut part = Part::Outside;
    let mut offset = 0;
    for (number, line) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        let start = offset;
        offset += line.len();
        if let Some(name) = marker(line, b'<') {
            region = Region {
                all: start..start,
                ours: offset..offset,
                line: number,
                our_name: name,
                ..Region::default()
            };
            part = Part::Ours;
        } else if part == Part::Outside {
            continue;
        } else if marker(line, b'|').is_some() {
            if part == Part::Ours {
                region.ours.end = start;
                part = Part::Base;
            } else {
                region.ambiguous = true;
            }
        } else if marker(line, b'=').is_some_and(|name| name.is_empty()) {
            if part == Part::Theirs {
                region.ambiguous = true;
            } else {
                if part == Part::Ours {
                    region.ours.end = start;
                }
                region.theirs = offset..offset;
                part = Part::Theirs;
            }
        } else if let Some(name) = marker(line, b'>') {
            if part == Part::Theirs {
                region.theirs.end = start;
                region.all.end = offset;
                region.their_name = name;
                regions.push(std::mem::take(&mut region));
            }
            part = Part::Outside;
        }
    }
    regions
}

/// The name after a conflict marker made of seven `symbol`s, or `None` if the
/// line is not one.
fn marker(line: &[u8], symbol: u8) -> Option<String> {
    let rest = line.trim_ascii_end().strip_prefix(&[symbol; 7])?;
    let is_marker = rest.is_empty() || rest[0] == b' ';
    is_marker.then(|| String::from_utf8_lossy(rest).trim().to_string())
}

/// Whether anything that looks like an opening or closing marker is left. Looser
/// than [`parse`]: markers may be longer than seven (`conflict-marker-size`).
fn has_markers(bytes: &[u8]) -> bool {
    bytes.split(|b| *b == b'\n').any(|line| {
        let line = line.trim_ascii_end();
        b"<>".iter().any(|symbol| {
            let length = line.iter().take_while(|b| *b == symbol).count();
            length >= 7 && line.get(length).is_none_or(|b| *b == b' ')
        })
    })
}

/// One hunk per region, each with a few lines of context around it.
fn region_hunks(bytes: &[u8], regions: &[Region]) -> Vec<Hunk> {
    let lines = text_lines(bytes);
    let mut hunks = Vec::new();
    let mut shown = 0;
    for (i, region) in regions.iter().enumerate() {
        let end = region.line + text_lines(&bytes[region.all.clone()]).len();
        let limit = regions.get(i + 1).map_or(lines.len(), |next| next.line);
        let first = region.line.saturating_sub(CONTEXT_LINES).max(shown);
        let last = (end + CONTEXT_LINES).min(limit);
        shown = last;

        let number = |line: usize| line as u32 + 1;
        let context = |range: Range<usize>| {
            range.map(|n| DiffRow::context(number(n), number(n), lines[n].clone()))
        };
        // The line of a byte offset inside the region.
        let line_at =
            |offset: usize| region.line + text_lines(&bytes[region.all.start..offset]).len();
        let ours = text_lines(&bytes[region.ours.clone()]).into_iter();
        let theirs = text_lines(&bytes[region.theirs.clone()]).into_iter();
        let (our_line, their_line) = (line_at(region.ours.start), line_at(region.theirs.start));

        let mut rows: Vec<DiffRow> = context(first..region.line).collect();
        // Head each side with its marker, so it is plain whose text is whose in
        // both the split and the inline view.
        rows.push(DiffRow::modified(
            number(region.line),
            // The `=======` line, so that the numbers below it follow on.
            number(their_line) - 1,
            format!("<<<<<<< 1 ours: {}", region.our_name),
            format!(">>>>>>> 2 theirs: {}", region.their_name),
            Vec::new(),
            Vec::new(),
        ));
        let sides = ours
            .enumerate()
            .map(|(n, text)| DiffRow::removed(number(our_line + n), text))
            .chain(
                theirs
                    .enumerate()
                    .map(|(n, text)| DiffRow::added(number(their_line + n), text)),
            )
            .collect();
        rows.extend(crate::diff::pair_rows(sides));
        rows.extend(context(end..last));
        hunks.push(Hunk::new(
            number(first),
            number(first),
            rows,
            region.text(bytes),
        ));
    }
    hunks
}

fn text_lines(bytes: &[u8]) -> Vec<String> {
    bytes
        .split_inclusive(|b| *b == b'\n')
        .map(|line| {
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            String::from_utf8_lossy(line).into_owned()
        })
        .collect()
}

/// The single hunk of a conflict without regions: a line saying what the choices
/// mean, then the change at stake.
fn whole_file_hunk(
    repo: &Repository,
    index: &Index,
    path: &str,
    content: Option<&[u8]>,
) -> Result<Hunk> {
    let [ancestor, ours, theirs] = [ANCESTOR, OURS, THEIRS].map(|s| side(index, path, s));
    let content = content.unwrap_or_default();
    let message = match (ours, theirs) {
        _ if has_markers(content) => {
            "[conflict markers that hawkshaw cannot read: edit the file, then press r]"
        }
        (Some(_), Some(_)) => {
            "[no conflict markers: y keeps the file as it is on disk, 1 takes ours, 2 takes theirs]"
        }
        (Some(_), None) => "[only our side has this file: 1 keeps it, 2 deletes it]",
        (None, Some(_)) => "[only their side has this file: 1 deletes it, 2 keeps it]",
        (None, None) => "[neither side has this file: y removes it from the index]",
    };
    // With both sides present, what matters is how the file on disk differs from
    // ours. With one, it is what that side changed, since that is what a
    // deletion would lose.
    let base = if ours.is_some() && theirs.is_some() {
        ours
    } else {
        ancestor
    };
    let base = match base.filter(|(mode, _)| is_regular(*mode)) {
        Some((_, id)) => repo.find_blob(id)?.content().to_vec(),
        None => Vec::new(),
    };
    let patch = Patch::from_buffers(&base, None, content, None, None)?;
    let mut changes = Vec::new();
    parse_patch(&patch, &mut changes)?;

    let mut label = DiffRow::context(0, 0, message);
    label.old_lineno = None;
    label.new_lineno = None;
    let mut rows = vec![label];
    let start = changes.first().map_or(1, |h| h.new_start);
    rows.extend(changes.into_iter().flat_map(|h| h.rows));
    Ok(Hunk::new(start, start, rows, ""))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides(text: &str) -> Vec<(&str, &str, bool)> {
        parse(text.as_bytes())
            .into_iter()
            .map(|r| (&text[r.ours], &text[r.theirs], r.ambiguous))
            .collect()
    }

    #[test]
    fn parses_plain_diff3_and_crlf_regions() {
        assert_eq!(
            sides("a\n<<<<<<< HEAD\nx\n=======\ny\n>>>>>>> b\nz\n"),
            [("x\n", "y\n", false)]
        );
        assert_eq!(
            sides("<<<<<<< HEAD\nx\n||||||| 1a2b\nold\n=======\ny\n>>>>>>> b\n"),
            [("x\n", "y\n", false)]
        );
        assert_eq!(
            sides("<<<<<<< HEAD\r\nx\r\n=======\r\n>>>>>>> b\r\n"),
            [("x\r\n", "", false)]
        );
    }

    #[test]
    fn incomplete_or_lookalike_markers_are_not_regions() {
        for text in [
            "",
            "=======\n>>>>>>> b\n",
            "<<<<<<< HEAD\nx\n>>>>>>> b\n",
            "<<<<<<< HEAD\nx\n=======\n",
            "<<<<<<<< eight\n=======\n>>>>>>>> eight\n",
            "<<<<<<<x\n=======\n>>>>>>>x\n",
        ] {
            assert!(sides(text).is_empty(), "{text}");
        }
        // A second opener starts over, rather than nesting.
        assert_eq!(
            sides("<<<<<<< a\nx\n<<<<<<< b\ny\n=======\nz\n>>>>>>> c\n"),
            [("y\n", "z\n", false)]
        );
    }

    #[test]
    fn marker_lines_in_the_content_make_a_region_ambiguous() {
        let heading = "<<<<<<< a\nTitle\n=======\n=======\ny\n>>>>>>> b\n";
        assert!(sides(heading)[0].2);
        let diff3 = "<<<<<<< a\nTitle\n=======\n||||||| o\n=======\ny\n>>>>>>> b\n";
        assert!(sides(diff3)[0].2);
    }

    #[test]
    fn leftover_markers_are_noticed_at_any_length() {
        assert!(has_markers(b"a\n<<<<<<< HEAD\n"));
        assert!(has_markers(b"a\n>>>>>>>>>>\r\n"));
        assert!(!has_markers(b"a <<<<<<< b\n<<<<<<<b\n=======\n>>>\n"));
    }

    #[test]
    fn neighbouring_regions_do_not_repeat_context() {
        let region = "<<<<<<< a\nx\n=======\ny\n>>>>>>> b\n";
        let text = format!("1\n2\n3\n4\n{region}5\n6\n{region}7\n");
        let hunks = region_hunks(text.as_bytes(), &parse(text.as_bytes()));
        let context: Vec<Vec<u32>> = hunks
            .iter()
            .map(|h| {
                h.rows
                    .iter()
                    .filter(|r| r.kind == crate::model::RowKind::Context)
                    .filter_map(|r| r.new_lineno)
                    .collect()
            })
            .collect();
        assert_eq!(context, [vec![2, 3, 4, 10, 11], vec![17]]);
        assert_eq!((hunks[0].new_start, hunks[1].new_start), (2, 12));
    }

    #[test]
    fn rows_carry_the_line_numbers_of_the_file() {
        let text = b"<<<<<<< a\nxx\n||||||| o\no\n=======\nxy\n>>>>>>> b\n";
        let hunks = region_hunks(text, &parse(text));
        let numbers: Vec<_> = hunks[0]
            .rows
            .iter()
            .map(|r| (r.old_lineno, r.new_lineno))
            .collect();
        assert_eq!(numbers, [(Some(1), Some(5)), (Some(2), Some(6))]);
    }
}
