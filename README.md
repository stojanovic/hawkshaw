# hawkshaw

A focused, fullscreen, **side-by-side** git review tool. `hawkshaw` walks you
through the *unstaged* changes in a working tree — one file at a time — and lets
you render a verdict on each **hunk** before committing. When it exits, the
index is staged exactly as you decided and you run `git commit` yourself.

It is deliberately narrow: no branch management, no log browsing, no sidebar.
Just reading the change and deciding on it, with vim/`bat` muscle memory.

## Why

AI-assisted coding produces large diffs that a human must review. The usual
terminal tools sit at two unhelpful extremes — full git TUIs (lazygit, gitui)
are busy general-purpose clients, while `git diff` / `git add -p` have no real
scrolling or fullscreen reading mode. `hawkshaw` is built for exactly one job:
reviewing a big diff, hunk by hunk, fast.

## Install

```sh
cargo install --path .
```

## Usage

Run inside a git repository:

```sh
hawkshaw
```

It snapshots the working tree at launch (modified, untracked, and deleted
files; already-staged files are out of scope), presents the first file
fullscreen, and applies your verdicts to the index as you make them. By default
the layout adapts to the terminal width — side-by-side at **≥ 120 columns**, a
unified inline view below that (configurable; see [Configuration](#configuration)).

Ignored files are skipped exactly as `git status` would skip them — honoring
not just in-repo `.gitignore` and `.git/info/exclude` but your **global**
ignore configuration too (`core.excludesfile`, including a `~`-relative path,
and the conventional `~/.config/git/ignore`, `~/.gitignore_global`, and
`~/.gitignore`).

Once you've rendered a verdict on every hunk, hawkshaw prints a short success
summary and exits — no need to press `q`.

```sh
hawkshaw --help      # keymap and options
hawkshaw --version
```

## Keys

| Keys | Action |
|------|--------|
| `j` / `k`, `↓` / `↑` | scroll a line |
| `F` / `B` | full page down / up |
| `Ctrl-d` / `Ctrl-u`, `Space` / `b` | half page down / up |
| `g` / `G`, `Home` / `End` | top / bottom |
| `J` / `K` | next / previous hunk |
| `h` / `l`, `←` / `→` | previous / next file |
| `t` | cycle view: auto → split → inline |
| `y` / `n` | stage / skip the current hunk |
| `Y` / `N` | stage / skip every remaining hunk in the file |
| `dd` | discard the current hunk (confirm) |
| `DD` | discard the whole file → HEAD (confirm) |
| `u` | undo the last verdict |
| `c` | copy the file path + current hunk (as a diff) to the clipboard |
| `r` | refresh (re-read git status) |
| `i` / `I` | add an untracked file / its containing directory to the root `.gitignore`, then refresh |
| `?` | help overlay |
| `q` | quit (warns if hunks are undecided) |

Discards are destructive and always confirm first; for an untracked file,
discard deletes the file.

Binary files (such as images) cannot be reviewed hunk by hunk. They are shown
with a whole-file placeholder and accept the same verdict keys: `y`/`Y` stages
the complete file, `n`/`N` skips it, and `dd`/`DD` discards it after confirmation.

`c` copies the current file path followed by its hunk as a unified diff —
handy for pasting into an AI assistant to ask about the change. It uses the
OSC 52 terminal escape, so it sets the system clipboard even over SSH, on
terminals that support it (iTerm2, kitty, WezTerm, Alacritty, foot, and tmux
with `set-clipboard on`).

## Presentation

- **Two layouts, one keystroke**: a **side-by-side** split (old − left, new +
  right, changed lines aligned) and a **unified inline** view (`-`/`+` stacked,
  one full-width column for narrower terminals) that shows each changed block
  **part by part** — every removed line, then every added line, the way `git
  diff` reads — so a reformatted block stays legible. Chosen automatically from
  the width by default; cycle with `t`.
- **Dark focused diff bands**: the focused hunk keeps syntax highlighting over
  dark green/red backgrounds; non-focused hunks recede to syntax-coloured text
  with only their gutters tinted. (The `minimal` theme drops the band and relies
  on the left border alone — see [Configuration](#configuration).)
- **Intra-line** word-level highlighting of what actually changed, using a
  slightly lighter green/red patch that still lets syntax colours read clearly.
- **Syntax highlighting** (`syntect`) and dual old/new line-number gutters.
- **Viewport virtualization** — only the visible window is ever rendered, so it
  stays snappy on 10k+ line diffs.

## Configuration

hawkshaw reads an optional TOML config file, by default from
`~/.hawkshaw/config.toml`. Point it elsewhere with `--config`:

```sh
hawkshaw --config ./review.toml
hawkshaw --config=./review.toml
```

The file has two optional keys:

| Key | Values | Default | Meaning |
|-----|--------|---------|---------|
| `theme` | `default`, `minimal`, `noir` | `default` | colour scheme |
| `view` | `auto`, `split`, `inline` | `auto` | diff layout |

- **`theme`** — `default` is a dark, syntax-friendly palette with green/red
  backgrounds on the focused changed lines; `minimal` is high-contrast *text*
  with no background fills (the focused hunk is marked by the cursor bar, and
  intra-line changes are underlined and bold); `noir` is a black-and-white, film-noir greyscale look
  (monochrome, including
  syntax — the added/removed sides read apart by brightness rather than colour).
  (`high-contrast` is accepted as an alias of `default`.)
- **`view`** — `auto` (the default) picks the layout from the terminal/pane
  width: side-by-side **split** at ≥ 120 columns, unified **inline** below that,
  and it re-adapts live as you resize (e.g. a tmux split). `split` and `inline`
  pin a layout. The `t` key cycles the preference at runtime (`auto` → `split` →
  `inline`).

Both keys are optional; an omitted key falls back to its default, and a missing
config file is fine — defaults apply throughout. An invalid config (an unknown
value or malformed TOML) makes hawkshaw exit with a clear error message before
starting, rather than silently ignoring it.

```toml
# ~/.hawkshaw/config.toml
theme = "noir"
view  = "inline"
```

## How it's built

Rust, synchronous (no async). `ratatui` + `crossterm` for the TUI, `git2`
(libgit2) for reading status/diffs and applying verdicts, `syntect` for
highlighting, and `similar` for line pairing and intra-line change detection.

The crate is split into a thin binary and a fully testable library; CI enforces
**100% line and function coverage**.
