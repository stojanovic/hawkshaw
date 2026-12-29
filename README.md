# hawkshaw

A focused, fullscreen, **side-by-side** git review tool for your terminal.
`hawkshaw` walks you through the *unstaged* changes in a working tree, one file
at a time, and lets you render a verdict on every **hunk** before you commit.
When it exits, the index is staged exactly as you decided. You run
`git commit` yourself.

The scope stays narrow on purpose. There is no branch management, no log
browsing, no sidebar. You read the change, you decide, you move on, with
vim and `bat` muscle memory.

<p align="center">
  <img src="assets/hawkshaw-hero-color.png" alt="hawkshaw: a focused, fullscreen, side-by-side git review tool"     width="100%">
</p>

## Why

I review a lot of AI-generated code. You do the same. The terminal tools that already exist pull in two
directions. Full git clients like lazygit and gitui do everything, so they put
a busy general-purpose interface between you and the code. `git diff` and
`git add -p` do too little: no real scrolling, no fullscreen reading mode. And their keyboard navigation is not great.

hawkshaw takes one job. It puts a large diff in front of you, hunk by hunk, and
keeps the interface out of the way while you work through it.

## Install

### Prebuilt binary

```sh
curl -fsSL https://raw.githubusercontent.com/stojanovic/hawkshaw/main/install.sh | sh
```

The script detects your OS and architecture (Linux and macOS, x86_64 and
arm64), downloads the matching binary from the latest GitHub release, verifies
its SHA-256 against the release checksums before installing anything, and puts
`hawkshaw` in `~/.local/bin` (or `/usr/local/bin` when run as root).

### Docker (recommended)

Running hawkshaw in Docker is the recommended setup. Pin both the script and
the binary to the same tag, so nothing moves underneath you:

```dockerfile
RUN curl -fsSL https://github.com/stojanovic/hawkshaw/releases/download/v0.2.0/install.sh \
  | VERSION=0.2.0 PREFIX=/usr/local sh
```

### From source

You need a Rust toolchain. There is no system `libgit2` to install first, since
`git2` builds a bundled copy.

```sh
git clone https://github.com/stojanovic/hawkshaw.git
cd hawkshaw
cargo install --path .
```

That puts the `hawkshaw` binary in `~/.cargo/bin`.

## Usage

Run it inside a git repository:

```sh
hawkshaw
```

It snapshots the working tree at launch, taking modified, untracked, deleted,
and [conflicted](#merge-conflicts) files. Anything already staged is out of scope. The first file opens
fullscreen, and your verdicts hit the index as you make them.

The layout follows the terminal width by default: side-by-side at **120
columns** or wider, unified inline below that. Pin it if you would rather
decide yourself. See [Configuration](#configuration).

Ignored files disappear the same way `git status` makes them disappear. That
covers the in-repo `.gitignore` and `.git/info/exclude`, and your **global**
ignore configuration too: `core.excludesfile`, including a `~`-relative path,
plus the conventional `~/.config/git/ignore`, `~/.gitignore_global`, and
`~/.gitignore`.

Once every hunk has a verdict, hawkshaw prints a short summary and closes the
case. No need to press `q`.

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
| `t` | cycle view: auto, split, inline |
| `y` / `n` | stage / skip the current hunk |
| `Y` / `N` | stage / skip every remaining hunk in the file |
| `dd` | discard the current hunk (confirm) |
| `DD` | discard the whole file back to HEAD (confirm) |
| `1` / `2` / `3` | in a conflict: keep ours / theirs / both |
| `u` | undo the last verdict |
| `w` | why: the [decisions](#decisions) behind the change |
| `c` | copy the file path and current hunk (as a diff) to the clipboard |
| `r` | refresh (re-read git status) |
| `i` / `I` | add an untracked file, or its directory, to the root `.gitignore`, then refresh |
| `?` | help overlay |
| `q` | quit (warns if hunks are undecided) |

Discards destroy work and always ask first. For an untracked file, a discard
deletes the file.

Binary files, images among them, do not split into hunks. hawkshaw shows a
whole-file placeholder that takes the same verdict keys: `y`/`Y` stages the
complete file, `n`/`N` skips it, `dd`/`DD` discards it after confirmation.

`c` copies the current file path followed by its hunk as a unified diff, ready
to paste into an AI assistant when you want a second opinion on the change. It
writes through the OSC 52 terminal escape, so the system clipboard picks it up
even over SSH, on terminals that support it: iTerm2, kitty, WezTerm, Alacritty,
foot, and tmux with `set-clipboard on`.

## Merge conflicts

When a merge, rebase, cherry-pick, or stash pop stops on conflicts, run
`hawkshaw` in the middle of it. Conflicted files come first, one hunk per
conflict, with **our** side on the left (or as `-` lines) and **their** side on
the right (or as `+` lines), each headed by the name git gave it.

| Keys | Action |
|------|--------|
| `1` | keep our side |
| `2` | keep their side |
| `3` | keep both, ours first |
| `n` / `N` | leave this conflict / the rest of the file for later |
| `u` | undo: the conflict markers come back |

Each choice rewrites that conflict in the file at once. When the last one in a
file is settled, hawkshaw stages the file, as `git add` would. It never commits:
finish with `git commit`, `git rebase --continue`, or whatever git asks for.

For a mix of the two sides, edit the file in your editor and press `r`. A
conflicted file without markers takes `y` to accept it as it is on disk. The same
whole-file view covers binary files, and files that one side deleted, where `1`
and `2` keep or delete the file.

During a rebase git swaps the names: "ours" is the branch you are rebasing onto,
"theirs" is your own commit. The name beside each side tells you which is which.

## Decisions

An agent that writes your code also makes decisions you did not ask about. If it
logs them, hawkshaw shows them while you review, ranked by what it would take to
put each one right. The classes come from
[Decision4](https://github.com/Habitat-Thinking/decision4), and the ones that
matter most come first: **answer**, **migrate**, **repair**, **undo**.

- A line with a decision has a bookmark at the far left, an arrow with the letter
  of its class (`A`, `M`, `R`, `U`). The brighter it is, the more it matters:
  shades of magenta, and grey for undo. The `noir` theme uses greys throughout.
- When a decision covers several lines, a bar runs from its bookmark down along the
  rest. Where decisions overlap, each line shows the most serious one.
- The strip above the footer names the most serious decision on the current hunk.
- `w` opens the panel: every decision, with its problem, reasoning, and places.
  Move with `j`/`k`, pick a place with `h`/`l`, press `Enter` to go to it, and
  `w` or `Esc` to close.

hawkshaw reads the log from `.hawkshaw/decisions-log.json` in the repository
root, or from wherever [`decisions`](#configuration) says, at launch and again on
`r`. Add `.hawkshaw/` to your `.gitignore`.

```json
{
  "version": 1,
  "decisions": [
    {
      "id": "D-12",
      "title": "Erase people before their keys",
      "class": "answer",
      "problem": "One paragraph of plain text.",
      "reasoning": "One paragraph of plain text.",
      "places": [
        { "file": "src/erase.ts", "line": 24, "text": "await eraseIdentity(person);", "lines": 3 }
      ]
    }
  ]
}
```

A place is found by its `text`, the line without the spaces around it; `line`
only settles which one is meant when several match. `lines` is optional: how many
lines the place covers from there down, 1 by default. A place whose text is gone is
listed as stale, and one that no hunk shows is listed as outside the diff.
Unknown fields are ignored. A class hawkshaw does not know is ranked between
migrate and repair, since Decision4 never treats an unclassified change as an
undo. A missing file changes nothing, and a broken one or an unknown `version`
only gives a notice.

### Clearing reviewed decisions

hawkshaw leaves the log alone unless you set `clear_reviewed = true` in the
[configuration](#configuration). Then it clears the log in two steps:

1. When a review ends, each decision whose code you staged, resolved or discarded
   gets `"reviewed": true` in the log. One with skipped or pending code does not.
   Once nothing is left to review, all decisions are marked, those outside the diff
   included.
2. The next time hawkshaw starts, it removes the marked decisions, except one whose
   code is among the changes again, such as after you unstaged it.

To clear them as soon as you commit instead of at the next start, run
`hawkshaw decision-file clean` in a `post-commit` hook. It does step 2 on its own,
and says nothing when there is nothing to clear. With plain git, put this in
`.git/hooks/post-commit` and make it executable with `chmod +x`:

```sh
#!/bin/sh
hawkshaw decision-file clean
```

With [Husky](https://typicode.github.io/husky/), put the last line in
`.husky/post-commit`. The hook only removes what a review has marked, so it needs
`clear_reviewed = true` as well, and a commit you did not review leaves the log as
it is.

### Checking the log

```sh
hawkshaw decision-file lint
```

The review forgives a flawed log; the linter does not. It checks every field, that
ids are unique, and that each place can still be found, and it lists all problems
at once:

```
.hawkshaw/decisions-log.json: not valid
  - decisions[0] (D-12): class must be answer, migrate, repair or undo
  - decisions[0] (D-12).places[0]: no line of src/erase.ts reads "await erase();"
```

It exits with 0 when the log is valid or not there, and with 2 when it is not
valid. Exit code 2 is how a hook hands its message to the agent, in Claude Code and
in Codex, so the agent that writes the log can fix it right away.

**Claude Code.** Add this to `.claude/settings.json`:

```json
{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Edit|Write|Bash",
        "hooks": [
          {
            "type": "command",
            "if": "Edit(**/.hawkshaw/decisions-log.json)",
            "command": "hawkshaw decision-file lint"
          },
          {
            "type": "command",
            "if": "Write(**/.hawkshaw/decisions-log.json)",
            "command": "hawkshaw decision-file lint"
          },
          {
            "type": "command",
            "if": "Bash(pnpm decision *)",
            "command": "hawkshaw decision-file lint"
          }
        ]
      }
    ]
  }
}
```

The last entry is for a command of your own that writes the log, here
`pnpm decision add`. Change it to yours, or leave it out: `Edit` and `Write` do not
see what a shell command writes.

**Codex.** Add this to `.codex/hooks.json`, then run `/hooks` in Codex to review and
trust it, since Codex skips a hook until you do:

```json
{
  "hooks": {
    "PostToolUse": [
      {
        "matcher": "Edit|Write|Bash",
        "hooks": [
          {
            "type": "command",
            "command": "if grep -E 'decisions-log|pnpm decision' >/dev/null; then hawkshaw decision-file lint; fi",
            "statusMessage": "Checking the decision log"
          }
        ]
      }
    ]
  }
}
```

Codex picks hooks by tool only, so `grep` looks for the log, or your command, in the
description of the tool call that the hook gets on its standard input.

If you moved the log with `decisions`, change the file name in the hooks as well.
`hawkshaw` must be on the `PATH` of the agent. See the hook documentation of
[Claude Code](https://code.claude.com/docs/en/hooks) and
[Codex](https://developers.openai.com/codex/hooks).

## Presentation

<p align="center">
  <a href="https://github.com/stojanovic/hawkshaw/raw/main/assets/hawkshaw-demo.mp4"><em>▶ Click to watch the demo</em></a>
</p>

- **Two layouts, one keystroke.** The **side-by-side** split puts the old side
  on the left, the new side on the right, and aligns changed lines across the
  gap. The **unified inline** view stacks `-` over `+` in one full-width column
  for narrower terminals, showing each changed block part by part: every
  removed line, then every added line, the way `git diff` reads. A reformatted
  block stays legible either way. Width picks the layout by default, and `t`
  cycles it.
- **Dark focused diff bands.** The focused hunk keeps its syntax highlighting
  over dark green and red backgrounds. Everything else recedes to plain
  syntax-coloured text with only the gutters tinted, so your eye lands where
  the decision is. The `minimal` theme drops the band and leans on the left
  border alone.
- **Intra-line highlighting** marks the words that actually changed, in a
  lighter green or red patch that still lets the syntax colours read through.
- **Syntax highlighting** through `syntect`, with dual old and new line-number
  gutters.
- **Viewport virtualization.** Only the visible window ever renders, so a
  10,000-line diff scrolls as fast as a ten-line one.

## Configuration

hawkshaw reads an optional TOML config file, by default from
`~/.hawkshaw/config.toml`. Point it somewhere else with `--config`:

```sh
hawkshaw --config ./review.toml
hawkshaw --config=./review.toml
```

The file takes five optional keys:

| Key | Values | Default | Meaning |
|-----|--------|---------|---------|
| `theme` | `default`, `minimal`, `noir` | `default` | colour scheme |
| `view` | `auto`, `split`, `inline` | `auto` | diff layout |
| `powerline` | `true`, `false` | `false` | draw [decision](#decisions) bookmarks as solid arrows |
| `decisions` | a path | `.hawkshaw/decisions-log.json` | where the [decision log](#decisions) is |
| `clear_reviewed` | `true`, `false` | `false` | clear [reviewed decisions](#clearing-reviewed-decisions) out of the log |

**`theme`** picks the palette. `default` is a dark, syntax-friendly scheme with
green and red backgrounds on the focused changed lines. `minimal` is
high-contrast *text* with no background fills, marking the focused hunk with
the cursor bar and underlining intra-line changes in bold. `noir` goes
black-and-white, film-noir greyscale, monochrome down to the syntax, where the
added and removed sides read apart by brightness instead of colour.
`high-contrast` still works as an alias of `default`.

**`view`** sets the layout. `auto`, the default, reads the terminal or pane
width and takes the side-by-side **split** at 120 columns or wider, unified
**inline** below that. It re-adapts live as you resize, a tmux split included.
`split` and `inline` pin one layout. The `t` key cycles the preference at
runtime, from `auto` to `split` to `inline`.

**`powerline`** fills in the point of a bookmark, so that it is one solid arrow.
It needs a terminal or font with the Powerline symbols; without them the point
shows as an empty box.

**`decisions`** is taken from the root of the repository under review, unless it is
an absolute path. **`clear_reviewed`** lets hawkshaw write to that file.

Every key is optional. An omitted key falls back to its default, and a missing
config file is fine, since the defaults apply throughout. An invalid config, an
unknown value or malformed TOML, makes hawkshaw exit with a clear error before
it starts rather than quietly ignoring what you wrote.

```toml
# ~/.hawkshaw/config.toml
theme = "noir"
view  = "inline"
```

## How it's built

Rust, synchronous, no async. `ratatui` and `crossterm` drive the TUI, `git2`
(libgit2) reads status and diffs and applies your verdicts, `syntect` handles
highlighting, and `similar` does line pairing and intra-line change detection.

The crate splits into a thin binary and a fully testable library. CI enforces
**100% line and function coverage**.

## The name

I built hawkshaw (no, Claude Code and Codex built it) while working on
[Competitor Tracker](https://competitortracker.io), an app that tracks your
competitors and sends you a list of the most important changes every Monday.
Competitor Tracker speaks in a film-noir detective voice, so the same noir
detective theme carried over to this tool.

*Hawkshaw* is an old slang word for a detective. It goes back to the detective
character Hawkshaw in Tom Taylor's 1863 play *The Ticket-of-Leave Man*, and it
later titled Gus Mager's early twentieth-century newspaper comic strip
*Hawkshaw the Detective*. Of all the noir-detective names on the shortlist,
this one sounds good, types easily, sticks in memory, and is unique enough.

## Contributing

Bug reports and pull requests are welcome. Read
[CONTRIBUTING.md](CONTRIBUTING.md) first, particularly the part about the
coverage gate, which turns down any code that arrives without a test.

## License

MIT. See [LICENSE](LICENSE).
