# Feature Prep: `triage` — focused CLI git review tool

**Date**: 2026-06-07

## Purpose

AI-assisted coding produces a high volume of diffs that must be reviewed by a
human before committing. The terminal tools available for this sit at two
unhelpful extremes:

- **Too complex** — full git TUIs (gitui, lazygit) are general-purpose clients.
  They cover branches, logs, rebases, remotes, and stashes, and their busy,
  multi-panel interfaces pull attention away from the one task that matters
  here: reading the change and deciding on it.
- **Too primitive** — `git diff` and `git add -p` dump hunks inline with no real
  scrolling, no fullscreen reading mode, and clumsy navigation. They become
  painful exactly when the diff is large, which is the common case with
  machine-generated changes.

In both cases the reviewer’s focus is split between operating the tool and
understanding the code. Reviewing large AI diffs is a novel workflow and
deserves a purpose-built tool: trivial to operate for people already fluent in
**tmux / vim / bat**, with UX engineered so that essentially all of the
reviewer’s attention lands on the code changes themselves.

## Objective

A single-purpose command-line tool (`triage`) that walks the user through the
unstaged and untracked changes in a git working tree, **one file at a time,
fullscreen**, and lets them render a verdict on each **hunk** before committing.

The desired end state of a session: the user sits down with a large
AI-generated diff, flies through it hunk by hunk using vim/bat muscle memory,
and finishes with a clean, intentional staging state and full confidence in
exactly what is about to be committed — without ever feeling like they are
fighting the tool or losing focus on the code. When triage exits, the user is
back at the shell with the index staged as they decided, ready to run
`git commit` themselves.

The experience is defined by:

- **Inline, single-file focus.** One file fills the screen at a time. There is
  deliberately no file-browser panel or sidebar — `git status` already serves
  that role, and a sidebar invites browsing and distraction.
- **Side-by-side diff.** Old (−) on the left, new (+) on the right, with changed
  lines aligned so the eye reads the change horizontally rather than mentally
  pairing − / + lines in a unified view.
- **Hunk-level verdicts.** Decisions are made per hunk, not per file, because AI
  diffs routinely mix wanted and unwanted changes within a single file.
  Whole-file shortcuts exist so that clean files are cheap to clear.
- **Sequential triage flow.** Open → read → verdict → next, like processing an
  inbox. Discipline by design.
- **Polished, readable presentation.** Syntax highlighting (bat-grade),
  intra-line word-level highlighting of what actually changed, dual old/new line
  numbers, a restrained color palette, and an always-visible, contextual hotkey
  bar with a `?` overlay for the full keymap.

## Sequence

The runtime flow of a single session (logical phases, not build steps):

1. **Snapshot** the working tree on launch — collect unstaged modifications,
   untracked files, and deletions. Already-staged files are out of scope and not
   shown.
1. **Present** the first file fullscreen as a side-by-side diff, positioned at
   its first hunk.
1. **Collect verdicts** as the user navigates: each hunk is staged, skipped, or
   discarded; the user can move between hunks within a file and between files,
   and can undo the last verdict.
1. **Apply** staging verdicts to the git index as they are made (staging a hunk
   builds a patch and applies it to the index; discarding reverts it in the
   working tree).
1. **Exit** when the user quits — warning if hunks remain undecided — leaving the
   index staged as decided and returning the user to the shell to commit.

## Rationale

- **Inline over split-screen.** Split-screen layouts (the genre norm) invite
  browsing and divide attention; an inline, one-file-at-a-time layout enforces
  focus and matches the natural “decide and move on” rhythm of review. It is
  also the primary differentiator — there is no good *inline-focused* git review
  tool today, whereas split-screen TUIs are plentiful.
- **Side-by-side over unified.** Horizontal comparison is read in a single
  glance; unified diffs force the reader to mentally associate − lines with
  their corresponding + lines. Side-by-side is also simply more polished, and
  presentation quality is an explicit goal.
- **Hunk-level over whole-file verdicts.** Machine-generated diffs frequently
  bundle a desired change and an undesired one in the same file. Whole-file
  verdicts would force all-or-nothing decisions and push the user back to
  `git add -p` for the messy files — defeating the purpose. Hunk granularity
  keeps the entire review inside one tool.
- **New tool over patching gitui/lazygit.** Those are “do everything” git
  clients; the goal here is a deliberately narrow, opinionated triage flow with
  excellent defaults, not another general client. The constraint of *narrowness*
  is the product.

## Key Decisions

These were settled during intent-gathering and are firm for v1:

- **Discard semantics.** `dd` discards the **current hunk** (revert that hunk in
  the working tree); `DD` discards the **whole file** by reverting it to HEAD
  (equivalent to `git restore`). Both are destructive and both require
  confirmation. For untracked files, discard deletes the file — and because that
  removes data that exists nowhere else, it must confirm explicitly.
- **Staging granularity.** Hunk-level, built into v1. `y` / `n` act on the
  current hunk. Whole-file shortcuts (`Y` / `N`) stage/skip every remaining hunk
  in the current file so clean files cost one keystroke.
- **Scope of files shown.** Only unstaged modifications, untracked files, and
  deletions. Files that are already staged are ignored entirely — triage does
  not show them and does not offer unstaging.
- **End of session.** No in-app commit. When everything is triaged (or the user
  quits), triage exits to the shell with the index staged as decided; the user
  runs `git commit` themselves.
- **Quitting with undecided hunks.** Pressing `q` while hunks remain undecided
  shows a warning/confirmation rather than quitting silently or blocking.
- **Performance target.** Must stay snappy on diffs of **10k+ lines**. This makes
  viewport virtualization (rendering only the visible window of lines, never the
  whole diff into a widget) a hard requirement of v1, not a later optimization.
- **Polish in v1.** Intra-line word-level change highlighting and dual old/new
  line-number gutters are core v1 features — the “looks and reads beautifully”
  quality is the point of the tool, not a follow-up.
- **Modifier convention.** Terminal `Ctrl`, not macOS `Cmd` (Cmd never reaches a
  program running inside the terminal). Avoid shifted-arrow keys, which tmux
  intercepts.

### Keymap (settled)

```
Navigation within a file:
  j / ↓             line down
  k / ↑             line up
  Ctrl-d / Space    half page down
  Ctrl-u / b        half page up
  g  / Home         top of diff
  G  / End          bottom of diff
  J                 next hunk
  K                 previous hunk

Navigation between files:
  → / l             next file
  ← / h             previous file

Verdicts (hunk-level unless noted):
  y                 stage current hunk
  n                 skip current hunk
  Y                 stage all remaining hunks in this file
  N                 skip all remaining hunks in this file
  dd                discard current hunk      (confirm)
  DD                discard whole file → HEAD (confirm)
  u                 undo last verdict

Misc:
  ?                 help overlay
  r                 refresh (re-read git status)
  q                 quit (warn if hunks undecided)
```

## Antigoals

What `triage` is explicitly **not**:

- Not a general-purpose git client. No branch management, log/history browsing,
  rebase or merge UI, remote operations, or stash management.
- No file-browser or sidebar panel — that role belongs to `git status`.
- No operating on already-staged files (no unstaging flow).
- No in-app commit-message authoring in v1.
- No configuration file in v1 — opinionated defaults, one well-chosen color
  scheme shipped.
- No mouse support; no function-key bindings.
- Not a replacement for surgical line-by-line editing of a hunk (`git add -p`’s
  manual `e` edit mode); hunk granularity is as fine as v1 goes.

## Constraints

**Technology**

- Language: Rust.
- TUI: `ratatui` + `crossterm` (alternate screen, raw mode, key/resize events).
- Git access: `git2` (libgit2) for reading status/diffs and for applying
  verdicts to the index and working tree — no shelling out to the `git` binary.
- Syntax highlighting: `syntect` (the same grammar/theme engine bat uses),
  applied per column.
- Diff pairing: `similar` for line pairing within hunks and for intra-line
  (word/character) change detection.
- Synchronous design — no async runtime (no tokio); CLI + terminal only.

**Environment**

- Must run cleanly inside **tmux inside Ghostty on macOS** — verify alternate
  screen, raw mode, `Ctrl-` combinations, and terminal resize behave correctly
  in that exact stack early.
- Side-by-side layout realistically wants **≥ 120 columns**; v1 may assume a wide
  terminal and document the recommendation rather than implementing an adaptive
  unified fallback.

**Behavior**

- **Viewport virtualization is mandatory** given the 10k+ line target: only the
  visible window of lines is converted to styled output each frame.
- Working-tree state is **snapshotted at launch**; `r` re-reads it on demand.
  (Live re-reading on every navigation is out of scope for v1.)
- Untracked files have no committed/index version: render their content as
  all-additions on the right column. Deleted files render as all-removals on the
  left column. Both must be handled by the diff renderer and the verdict logic.
- All destructive actions (`dd`, `DD`, discarding an untracked file) confirm
  before acting.

**Distribution**

- Personal tool for v1, intended to be published later (crates.io / Homebrew).
  Implication: keep v1 opinionated and config-free, but keep internals clean and
  layout-agnostic (no hardcoded personal paths, a rendering layer separable from
  the data model) so that going public is a polish pass rather than a rewrite.

## Open Questions for Planning

- **Hunk patch application mechanics.** Staging a single hunk to the index and
  reverting a single hunk in the working tree are the most error-prone parts of
  the build (libgit2 diff/apply semantics, especially across modified vs
  untracked vs deleted files). Planning should validate the approach against
  each file-status case early.
- **Intra-line highlighting fidelity.** Word- vs character-level granularity, and
  how aggressively to highlight when a “modified” line is really a
  delete-then-add of unrelated content (naive 1:1 pairing vs `similar`-driven
  best-match pairing). Decide the threshold where pairing is abandoned in favor
  of showing separate − / + blocks.
- **Long-line handling in narrow columns.** Soft-wrap with indented continuation
  vs truncate-with-indicator. (Soft-wrap is the leaning default.)
- **Undo depth.** Single-level undo of the last verdict vs a full undo stack.
- **Naming confirmation.** Working name is `triage`.
