# Changelog

All notable changes to hawkshaw are recorded here.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-12-29

### Added

- Merge conflicts can be resolved in hawkshaw. Conflicted files, which used to be
  left out, now come first with one hunk per conflict: `1` keeps ours, `2` keeps
  theirs, `3` keeps both, and `u` brings the markers back. A file is staged once
  its last conflict is settled. Files without markers (edited by hand, binary, or
  deleted on one side) are resolved as a whole.
- Decisions behind the change can be read during the review. When
  `.hawkshaw/decisions-log.json` exists, lines with a decision are bookmarked with its
  Decision4 class, with a bar along the rest when a decision covers several. A
  strip names the decision on the current hunk, and `w` opens them all, ordered
  answer, migrate, repair, undo.
- `hawkshaw decision-file lint` checks the decision log and exits with 2 when it is
  not valid, ready for a Claude Code or Codex hook. The `decisions` setting says
  where the log is.
- With `clear_reviewed = true`, decisions are marked as reviewed in the log when
  their code is dealt with, and the next review clears them out. `hawkshaw
  decision-file clean` does so right away, for a `post-commit` hook.

### Fixed

- Multi-line `/* … */` comments, JSDoc included, are now coloured as comments on
  every line in JavaScript, TypeScript, and other languages with that syntax,
  instead of the inner lines being highlighted as code.
- Comments on the green and red diff backgrounds are now readable: they take a
  lighter grey on the line band, and a lighter one still on the changed words.
- `r`, `i`, and `I` no longer reset the configured theme and view to the defaults.

## [0.1.1] - 2026-12-16

### Fixed

- Running from a sub-directory of a repository now works, as with `git`,
  instead of failing with "could not find repository at '.'".
- A repository containing a git submodule no longer fails with "Is a directory
  (os error 21)". Submodules, including a cloned one that is not yet
  committed, are left out of the review: their changes belong to their own
  repository.

## [0.1.0] - 2026-07-30

First public release.

### Added

- Fullscreen hunk-by-hunk review of unstaged working tree changes, applying
  verdicts to the git index as you make them.
- Two layouts: a side-by-side split (old left, new right, changed lines
  aligned) and a unified inline view. Chosen from terminal width by default,
  switching at 120 columns, and cycled at runtime with `t`.
- Syntax highlighting via `syntect`, with `two-face` covering the extra
  languages syntect ships without, notably TypeScript and TSX.
- Intra-line word-level highlighting of what actually changed.
- Verdict keys: `y`/`n` per hunk, `Y`/`N` for the rest of the file, `dd` and
  `DD` to discard a hunk or a whole file after confirmation, `u` to undo.
- Whole-file verdicts for binary files, which cannot be split into hunks.
- `c` copies the current file path and hunk as a unified diff to the system
  clipboard over OSC 52, which works across SSH.
- `i` and `I` append an untracked file or its directory to the root
  `.gitignore` and refresh.
- Ignore handling that matches `git status`, honouring in-repo `.gitignore`,
  `.git/info/exclude`, `core.excludesfile` (including `~`-relative paths),
  `~/.config/git/ignore`, `~/.gitignore_global`, and `~/.gitignore`.
- Three themes: `default`, `minimal`, and `noir`, with `high-contrast` accepted
  as an alias of `default`.
- Optional TOML config at `~/.hawkshaw/config.toml`, relocatable with
  `--config`, setting `theme` and `view`. Invalid config fails at startup with
  an explicit error.
- Viewport virtualization, so only the visible window renders and 10k+ line
  diffs stay responsive.
- Automatic exit with a summary once every hunk has a verdict.
- A styled `--help` screen: a block-glyph wordmark on terminals wide enough to
  hold it, keys grouped by how you work (read, decide, act), and colour that
  steps aside for pipes, `NO_COLOR`, and dumb terminals.

[Unreleased]: https://github.com/stojanovic/hawkshaw/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/stojanovic/hawkshaw/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/stojanovic/hawkshaw/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/stojanovic/hawkshaw/releases/tag/v0.1.0
