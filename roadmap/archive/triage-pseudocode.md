# `triage` — Architecture Pseudocode

Companion to `triage-git-review-tool.md`. Language-agnostic but Rust-flavored.
Not compilable — a skeleton with the hard parts annotated. Maps 1:1 to the
spec’s logical sequence: snapshot → present → collect verdicts → apply → exit.

-----

## 1. Data model

```
enum FileStatus { Modified, Untracked, Deleted }

enum Verdict { Pending, Staged, Skipped, Discarded }

// A contiguous block of change within a file. The unit of decision.
struct Hunk {
    old_start: int          // 1-based line number in HEAD/index version
    new_start: int          // 1-based line number in working-tree version
    rows: [DiffRow]         // pre-paired rows ready for side-by-side render
    verdict: Verdict
    raw_patch: string       // the unified-diff text for THIS hunk only,
                            // used when applying to the index (see §3)
}

// One visual row of the side-by-side view. Either side may be empty
// (pure addition => left empty; pure removal => right empty).
struct DiffRow {
    kind: enum { Context, Removed, Added, Modified }
    old_lineno: int?        // None when left side is blank
    new_lineno: int?        // None when right side is blank
    old_text:   string?
    new_text:   string?
    // Char spans that actually changed, for intra-line highlighting.
    // Empty for Context rows. Computed by `similar` (see §3).
    old_spans:  [Span]
    new_spans:  [Span]
}

struct FileEntry {
    path:   Path
    status: FileStatus
    hunks:  [Hunk]
}

struct App {
    files:        [FileEntry]
    cur_file:     int            // index into files
    cur_hunk:     int            // index into files[cur_file].hunks
    scroll:       int            // top visible ROW within the current file's
                                 // flattened row list (drives virtualization)
    undo_stack:   [UndoEntry]    // see §5
    mode:         enum { Review, Confirm(PendingAction), Help }
    syntax_cache: map<Path, HighlightState>   // syntect, lazy per file
}
```

Key point: a `Hunk` carries its own `raw_patch`. Applying or reverting a single
hunk means handing exactly that text to git — never reconstructing it later.

-----

## 2. Lifecycle / main

```
fn main():
    repo = git_open(cwd) or fail("not a git repo")

    files = snapshot(repo)                       // §3
    if files.is_empty():
        print("nothing to triage — working tree clean"); exit(0)

    terminal = enter_alt_screen_and_raw_mode()   // crossterm
    app = App::new(files)

    loop:
        render(terminal, app)                    // §4
        event = read_event()                     // blocking
        if event is Resize: continue             // re-render next loop
        if event is Key(k):
            outcome = dispatch(app, repo, k)     // §5
            if outcome == Quit: break

    leave_alt_screen_and_raw_mode()              // ALWAYS restore, even on panic
    print_summary(app)                           // "N staged · N skipped · N discarded"
    // exit to shell; user runs `git commit`
```

Wrap the loop body so that a panic still restores the terminal (a Rust
`scopeguard` / `Drop` guard around the raw-mode handle). A tool that leaves the
terminal in raw mode on crash is the fastest way to lose trust.

-----

## 3. Git layer

### Snapshot

```
fn snapshot(repo) -> [FileEntry]:
    entries = []
    for s in repo.status(include_untracked=true):
        // SCOPE: only unstaged work. Already-staged files are ignored
        // entirely (spec key decision).
        match s:
            WorkingTreeModified(path) ->
                entries.push(build_modified(repo, path))
            WorkingTreeDeleted(path) ->
                entries.push(build_deleted(repo, path))
            Untracked(path) ->
                entries.push(build_untracked(path))
            _ -> skip   // staged-only, ignored, conflicted-handle-separately
    return entries
```

### Building each file’s hunks

Three status cases, three sources of “old” and “new” content:

```
fn build_modified(repo, path) -> FileEntry:
    diff = repo.diff_index_to_workdir(path)      // libgit2
    hunks = parse_into_hunks(diff)               // each carries raw_patch
    for h in hunks: pair_rows(h)                 // intra-line, below
    return FileEntry{ path, Modified, hunks }

fn build_untracked(path) -> FileEntry:
    // No index/HEAD version. Treat the whole file as one big addition.
    lines = read_file(path)
    rows  = [ DiffRow{ Added, old=None, new=Some(line) } for line in lines ]
    // raw_patch is a synthetic "new file" patch so §-staging can use `add`.
    return FileEntry{ path, Untracked, hunks: [Hunk{ rows, ... }] }

fn build_deleted(repo, path) -> FileEntry:
    // Working tree has nothing; old content from index/HEAD.
    lines = repo.blob_at_index(path)
    rows  = [ DiffRow{ Removed, old=Some(line), new=None } for line in lines ]
    return FileEntry{ path, Deleted, hunks: [Hunk{ rows, ... }] }
```

### Pairing rows + intra-line highlight (the “looks polished” part)

```
fn pair_rows(hunk):
    // Within a hunk, libgit2 gives a flat sequence of -, +, context lines.
    // Walk it; when a run of Removed is immediately followed by a run of Added,
    // pair them so they sit on the same visual rows.
    removed_run, added_run = collect_adjacent_runs()

    if removed_run and added_run:
        // Best-match pairing, not naive 1:1 — handles "3 deleted, 2 added".
        // Below a similarity threshold, DON'T pair: emit separate
        // Removed rows then Added rows (avoids fake "modified" noise).
        pairs = similar.pair_lines(removed_run, added_run, threshold=0.5)
        for (old, new) in pairs:
            if old and new:
                (old_spans, new_spans) = similar.char_diff(old, new)
                emit DiffRow{ Modified, old, new, old_spans, new_spans }
            else if old:  emit DiffRow{ Removed, old, None }
            else:         emit DiffRow{ Added,  None, new }
    else:
        // pure additions / pure removals / context — passthrough
        emit rows as-is
```

### Applying a verdict to git

```
fn stage_hunk(repo, file, hunk):
    if file.status == Untracked:
        repo.index.add_path(file.path)           // whole new file
    else:
        // Build a one-hunk patch and apply ONLY to the index.
        patch = make_patch(file.path, [hunk.raw_patch])
        repo.apply(patch, location = Index)      // working tree untouched
    repo.index.write()

fn discard_hunk(repo, file, hunk):               // dd
    if file.status == Untracked:
        confirm_or_abort()
        delete_file(file.path)                   // gone forever — hence confirm
    else:
        confirm_or_abort()
        patch = make_patch(file.path, [hunk.raw_patch])
        repo.apply(patch.reversed(), location = WorkingTree)  // revert in place

fn discard_file(repo, file):                     // DD
    confirm_or_abort()
    if file.status == Untracked: delete_file(file.path)
    else: repo.checkout_head(file.path, force=true)   // == git restore
```

> **Highest-risk area (flagged in the spec).** `apply(... location=Index)` and
> `apply(reversed, WorkingTree)` across the Modified / Untracked / Deleted cases
> are where libgit2 semantics bite. Build and test these three cases against a
> scratch repo *before* building any UI.

-----

## 4. Rendering (virtualized side-by-side)

```
fn render(terminal, app):
    area = terminal.size()
    draw_header(area, app)        // "path   status   file i/N   hunk j/M"
    draw_body(area, app)          // the virtualized diff
    draw_footer(area, app)        // contextual hotkeys
    if app.mode == Help:    overlay_help()
    if app.mode == Confirm: overlay_confirm_modal()
```

### The virtualization — mandatory for the 10k+ line target

Never build styled output for the whole file. Only the visible window.

```
fn draw_body(area, app):
    file = app.files[app.cur_file]
    all_rows = file.flattened_rows()      // cheap: refs, not copies
    height   = area.body_height

    // clamp scroll so the window stays in range
    app.scroll = clamp(app.scroll, 0, max(0, len(all_rows) - height))

    visible = all_rows[app.scroll .. app.scroll + height]

    col_w = (area.width - gutters) / 2
    for row in visible:
        left  = render_side(row.old_text, row.old_lineno, row.old_spans, col_w)
        right = render_side(row.new_text, row.new_lineno, row.new_spans, col_w)
        // syntect highlight is applied per visible line only, then the
        // intra-line spans are layered on top (changed substrings brighter).
        // Highlight the hunk the cursor is on with a subtle bar in the gutter.
        draw_line(left, separator, right)
```

`render_side` does: dual line-number gutter (old left, new right) → soft-wrap
long lines with indented continuation → syntect base highlight → overlay
red/green line tint by `row.kind` → overlay intra-line span emphasis.

Only `height` lines are ever styled per frame, so a 10k-line diff costs the same
as a 50-line one.

-----

## 5. Event handling

```
fn dispatch(app, repo, key) -> Outcome:
    if app.mode == Confirm:  return handle_confirm(app, repo, key)
    if app.mode == Help:     { if key in [?, q, Esc]: app.mode = Review; return Continue }

    match key:
        // --- within-file navigation ---
        'j' | Down      -> app.scroll += 1
        'k' | Up        -> app.scroll -= 1
        Ctrl+'d'| Space -> app.scroll += body_height / 2
        Ctrl+'u'| 'b'   -> app.scroll -= body_height / 2
        'g' | Home      -> app.scroll = 0
        'G' | End       -> app.scroll = last_row
        'J'             -> goto_hunk(app, app.cur_hunk + 1)   // also scrolls to it
        'K'             -> goto_hunk(app, app.cur_hunk - 1)

        // --- between files ---
        'l' | Right     -> goto_file(app, app.cur_file + 1)
        'h' | Left      -> goto_file(app, app.cur_file - 1)

        // --- verdicts (hunk-level) ---
        'y' -> { stage_hunk(repo, cur_file, cur_hunk); record_undo(); advance_hunk() }
        'n' -> { cur_hunk.verdict = Skipped; record_undo(); advance_hunk() }
        'Y' -> { for h in remaining_hunks(cur_file): stage_hunk(...); advance_file() }
        'N' -> { for h in remaining_hunks(cur_file): h.verdict = Skipped; advance_file() }

        // --- destructive: route through Confirm mode ---
        'd' -> if pending_d: app.mode = Confirm(DiscardHunk); else: pending_d = true
        'D' -> if pending_D: app.mode = Confirm(DiscardFile); else: pending_D = true

        // --- undo / misc ---
        'u' -> undo_last(app, repo)
        'r' -> resnapshot(app, repo)          // re-read status; keep position if possible
        '?' -> app.mode = Help
        'q' -> return try_quit(app)

    return Continue
```

`advance_hunk()` moves to the next `Pending` hunk; if none remain in this file,
advances to the next file with pending hunks. When nothing is left, it doesn’t
auto-quit — it parks on the last file so the user chooses when to leave.

### Undo

```
struct UndoEntry { file_idx, hunk_idx, prev_verdict, git_effect }

fn record_undo(): undo_stack.push(snapshot of what just changed)

fn undo_last(app, repo):
    e = undo_stack.pop() or return
    // reverse the git effect: if we staged a hunk, unstage it; etc.
    reverse_git_effect(repo, e.git_effect)
    app.files[e.file_idx].hunks[e.hunk_idx].verdict = e.prev_verdict
    goto(e.file_idx, e.hunk_idx)
```

Open question from the spec: single-level vs full stack. Sketch above supports a
stack; ship single-level first if reversing git effects proves fiddly.

### Quit with undecided hunks

```
fn try_quit(app) -> Outcome:
    pending = count hunks where verdict == Pending
    if pending == 0: return Quit
    app.mode = Confirm(QuitWithPending(pending))   // "N hunks undecided. Quit? y/N"
    return Continue
```

### Confirm mode (single place for every destructive / risky action)

```
fn handle_confirm(app, repo, key):
    action = app.mode.action
    if key == 'y':
        match action:
            DiscardHunk        -> discard_hunk(repo, cur_file, cur_hunk); advance_hunk()
            DiscardFile        -> discard_file(repo, cur_file);           advance_file()
            QuitWithPending    -> return Quit
        app.mode = Review
    else:                       // any other key cancels
        app.mode = Review
        clear pending_d / pending_D
    return Continue
```

-----

## 6. Build order (so day one ends with a working tool)

1. Terminal shell + clean teardown guard. Draws a box, quits on `q`.
1. `snapshot()` → print file/hunk counts to stdout. Prove the git layer.
1. **`stage_hunk` / `discard_hunk` / `discard_file` against a scratch repo** —
   the risk area, done before UI exists.
1. Unified (not yet side-by-side) diff render + virtualized scroll.
1. Verdicts + advance + undo wired to the git layer.
1. Side-by-side pairing + dual gutters.
1. syntect highlight + intra-line spans (the polish).
1. Confirm modal, help overlay, header/footer, quit-with-pending, summary.
1. Palette tuning.

Steps 1–5 give a working, ugly tool. 6–9 make it the thing you actually want.
