# Theme Support + Config File

> **Status: ✅ Fully implemented and archived (2026-06-09).** All planned steps
> (1–8) shipped, plus follow-ups: theme-set revision (`default` = high-contrast,
> new `minimal`), minimal-theme comment/emphasis refinements, the wrapped-bottom
> scroll bugfix, and `F`/`B` full-page navigation. Verified green throughout
> (fmt, clippy `-D warnings`, full test suite, 100%/100% line/function coverage).
> Only deferred item: the pre-existing dependency advisories (see "Deferred"
> below) — out of scope for this work, to be handled separately.

## Executive Summary

**Current State**
- Colors live as ~20 `pub const` values in `src/theme.rs` and are referenced ~106 times across the render modules, plus baked directly into `CellTint::added/removed` constructors in `src/render/cell.rs:54-93`. The palette is fixed at compile time.
- The view mode (`Split` / `Inline`) is hardcoded to `ViewMode::Split` in `App::new` (`src/model.rs:372`) and only changeable at runtime via the `t` key (`src/event.rs:140`).
- There is no config file handling and no third-party CLI parser — `src/main.rs:80-88` hand-parses only `--version`/`--help`. The syntax highlighter hardcodes `base16-ocean.dark` (`src/render/highlight.rs:42`).

**Target State**
- A `Theme` enum (`default`, `high-contrast`, `noir`) selects one of three runtime `Palette`s. The render pipeline reads its colors from a `Palette` owned by `App`, not from `const`s.
- A TOML config at `~/.hawkshaw/config.toml` (overridable with `--config <path>`) sets the active theme and the default screen type (`split` / `inline`). The `t` key still toggles at runtime.
- Syntax highlighting respects the theme (noir renders monochrome).

**Benefits**
- One config file controls look-and-feel; three curated, accessibility-minded palettes; no behavioral change for users who never write a config (defaults reproduce today's appearance exactly).

## Architecture Overview

Three pillars, introduced in dependency order:

1. **Palette/Theme types** (`theme.rs`) — additive; existing `const`s stay until cleanup so every intermediate step compiles and renders identically on the default theme.
2. **Config + CLI parsing** (`config.rs`, `Cargo.toml`) — library-side and fully unit-testable; `main.rs` stays glue-only (it is coverage-excluded).
3. **Runtime threading** — `App` owns a `Palette`; render functions read `app.palette` and pass `&Palette` down the same way `&Highlighter` is already threaded (`render → body → cell/side/inline/overlay`).

**Key principle:** the **default** `Palette` is defined to equal the current `const` values, so palette threading is a no-op visually until a non-default theme is selected. This keeps every step independently verifiable against the current look.

**Initialization order (no circular dependencies):**
`main` parses args → loads `Config` (path from `--config` or default) → resolves `Theme` → builds `Palette` + initial `ViewMode` → constructs `App` → builds `Highlighter` for the theme. `App` gains the `palette` field (defaulted) *before* any render module reads it, so later threading steps have something to read.

## Components Analysis

- **`src/theme.rs`** — gains a `Palette` struct (same 20 fields), a `Theme` enum, and `default()`/`high_contrast()`/`noir()` builders. Today's `const`s become the source of the `default()` palette and are removed in cleanup.
- **`src/config.rs`** (new) — `Config { theme, view }` with serde `Deserialize`, default-path resolution (`~/.hawkshaw/config.toml`), `load`, and an arg-parse helper that returns the config path / help / version intent. Lives in the library so it is test-covered.
- **`src/model.rs`** — `ViewMode` gains `Deserialize` (kebab/lowercase rename to accept `split`/`inline`). `App` gains a `palette: Palette` field (defaulted in `App::new`, so existing call sites are untouched) and a way to apply a `Config` (set `view` + `palette`).
- **`src/main.rs`** — replaces the inline arg check with the library parser, loads the config, applies it to `App`, and builds the themed `Highlighter`. Help text (`USAGE`, `src/main.rs:61-77`) documents `--config`.
- **`src/render/*`** — `mod.rs`, `cell.rs`, `body.rs`, `side.rs`, `inline.rs`, `overlay.rs`, `highlight.rs` switch from `theme::CONST` to palette-sourced colors.
- **`Cargo.toml`** — adds `serde` (derive), `toml`, and `dirs` (home-directory resolution).

## Key Design Decisions

1. **Config format & location.** TOML at `~/.hawkshaw/config.toml`, matching the request. Schema:
   ```toml
   theme = "noir"     # default | high-contrast | noir
   view  = "inline"   # split | inline
   ```
   Both keys optional; omitted keys fall back to current defaults (`default` / `split`). The config key is `view`, matching the in-app vocabulary (the header shows `view`, the `t` key toggles it) and mapping to the internal `ViewMode`.

2. **`--config <path>` only.** CLI scope is limited to choosing the config file, as requested. Per-setting flags (`--theme`, `--view`) are deliberately out of scope; the door is left open by routing all arg parsing through one library function.

3. **Invalid config fails fast.** An unknown theme/view value or malformed TOML prints a clear error to stderr and exits non-zero *before* entering the alternate screen — a silent fallback would hide typos in an interactive tool. A **missing** file is not an error: defaults apply.

4. **Runtime palette, threaded — not global mutable state.** The codebase deliberately avoids globals for testability and runs tests in parallel; a swappable `static`/`thread_local` palette would be unsound there. Instead `App` owns a `Palette` and render reads `app.palette`, passing `&Palette` down exactly as `&Highlighter` is passed today.

5. **Default palette ≡ current constants.** `Palette::default()` reproduces the existing 20 `const`s value-for-value, so palette threading changes nothing visually until a non-default theme is chosen — every step stays verifiable against today's output.

6. **Theme-aware highlighting.** `noir` renders source monochrome (greyscale ramp; bands distinguished by brightness, not hue) for a true black-and-white film-noir look; `high-contrast` and `default` keep syntax colors. `Highlighter::new()` is retained as the default-theme constructor so existing render tests are untouched; a `for_theme` constructor selects per theme.

7. **Backward-compatible `App::new`.** `App::new(files)` keeps its signature (used across many tests); the `palette` field defaults and a separate config-application path sets theme/view. No test churn from the constructor.

## Implementation Plan

### Step 1: Palette and Theme types (foundation, no behavior change)
**Goal**: Introduce runtime color types without touching any call site.

**Files to modify**:
1. `src/theme.rs` — add `Palette` struct (mirrors the 20 fields), `Theme` enum (`Default`/`HighContrast`/`Noir`) with `Deserialize`, and `default()`/`high_contrast()`/`noir()` palette builders. Keep all existing `const`s (the `default()` builder reproduces them).

**Verification**:
- `cargo build && cargo test` pass.
- New unit tests assert `Palette::default()` fields equal the existing `const`s, and that the three palettes differ from one another.
- Nothing else references the new types yet — rendering is byte-for-byte unchanged.

### Step 2: Config module, dependencies, and CLI parsing (library only)
**Goal**: Parse a TOML config and CLI args in the testable library; no wiring into the app yet.

**Files to create**:
1. `src/config.rs` — `Config { theme, view }` (`Deserialize`), `default_path()` (`~/.hawkshaw/config.toml`), `load(path: Option<&Path>) -> Result<Config>`, and `parse_args(args) -> {config_path, help, version}`.

**Files to modify**:
2. `Cargo.toml` — add `serde` (derive), `toml`, `dirs`.
3. `src/lib.rs` — `pub mod config`.
4. `src/model.rs` — derive `Deserialize` on `ViewMode` (rename to accept `split`/`inline`).

**Verification**:
- Unit tests: valid TOML → expected `Config`; unknown theme/view → error; missing file → defaults; `parse_args` extracts `--config <path>`, `--help`, `--version`.
- `cargo test` passes; nothing user-visible changes yet.

### Step 3: Startup wiring + view default (end-to-end proof of concept)
**Goal**: First user-visible result — the config's `view` sets the initial view.

**Files to modify**:
1. `src/model.rs` — add `palette: Palette` to `App` (defaulted in `App::new`); add a config-application path that sets `view` and `palette`.
2. `src/main.rs` — parse args via `config::parse_args`, load the config (fail-fast on error before entering raw mode), apply it to `App`. Highlighter stays default for now.

**Verification**:
- A config with `view = "inline"` launches in inline view (header shows `inline`); `view = "split"` or no file → split.
- `--config /tmp/x.toml` is honored; a bad value exits non-zero with a clear stderr message and no terminal corruption.
- Themes are loaded but not yet rendered (colors still from `const`s) — appearance unchanged.

### Step 4: Thread palette through header, footer, and overlays
**Goal**: First colors sourced from the runtime palette.

**Files to modify**:
1. `src/render/mod.rs` — `render`/`draw_header`/`draw_footer` read `app.palette`; pass `&Palette` to overlay calls.
2. `src/render/overlay.rs` — help/confirm overlays take and use `&Palette`.

**Verification**:
- Default theme: header/footer/overlays render identically to today (compare `TestBackend` output).
- `high-contrast`/`noir`: header bar and help overlay colors change accordingly in a manual run.

### Step 5: Thread palette through cell primitives and body
**Goal**: The largest color cluster — diff text, gutters, bands, emphasis.

**Files to modify**:
1. `src/render/cell.rs` — `CellTint` constructors, `row_tints`, `char_style`, `pad_style`, `gutter_style`, `gutter_band_style` take `&Palette` instead of reading `const`s. Update the module's unit tests to pass a palette.
2. `src/render/body.rs` — thread `&app.palette` into the cell calls.

**Verification**:
- Updated `cell.rs` tests pass; default-theme body output unchanged.
- Diff body recolors under `high-contrast`/`noir` in a manual run.

### Step 6: Thread palette through split and inline views
**Goal**: Complete palette threading for both layouts.

**Files to modify**:
1. `src/render/side.rs` — side-by-side rendering reads the threaded palette.
2. `src/render/inline.rs` — inline rendering reads the threaded palette.

**Verification**:
- Both views render correctly under all three themes (manual run, toggle with `t`).
- Default-theme `TestBackend` output for both views matches pre-change output.

### Step 7: Theme-aware syntax highlighting
**Goal**: Make highlighting honor the theme; `noir` is monochrome.

**Files to modify**:
1. `src/render/highlight.rs` — add `Highlighter::for_theme(Theme)` (noir → monochrome/greyscale; high-contrast/default → syntax colors). Keep `new()` as the default constructor used by tests.
2. `src/main.rs` — build the `Highlighter` from `config.theme`.

**Verification**:
- Unit test: noir highlighter yields no chromatic syntax colors; default matches today.
- Manual run under noir shows true black-and-white source.

### Step 8: Cleanup and documentation
**Goal**: Remove the now-dead constants and document the feature.

**Files to modify**:
1. `src/theme.rs` — remove the standalone `pub const`s now that all reads go through `Palette` (retain their values inside `Palette::default()`).
2. `src/main.rs` — update `USAGE` (`src/main.rs:61-77`) to document `--config` and the config-file keys (`theme`/`view`).
3. `README.md` — document the config file location, keys (`theme`/`view`), themes, and `--config`.

**Verification**:
- `cargo build` shows no unused-const warnings; `cargo test` and `cargo clippy` clean.
- `hawkshaw --help` lists `--config`; README documents `theme`/`screen` and the three themes.

## Dependency Chain

- Step 1 defines `Palette`/`Theme`; Step 2 defines `Config` (needs `ViewMode: Deserialize`, `Theme: Deserialize` from Steps 1–2).
- Step 3 adds `App.palette` (default) — a prerequisite read target for Steps 4–6.
- Steps 4 → 5 → 6 thread the palette outward; each compiles because the default palette equals the old constants and untouched modules still read the (still-present) `const`s.
- Step 7 (highlighter) is independent of 4–6 and could move, but follows so themes look coherent progressively.
- Step 8 removes the `const`s only after Steps 4–7 have eliminated every reference (no circular dependency; strictly last).

## Success Criteria

- `~/.hawkshaw/config.toml` with `theme` + `view` is read on startup; `--config <path>` overrides the location.
- Three themes (`default`, `high-contrast`, `noir`) render distinctly; `default` is pixel-identical to today.
- `view` sets the initial view; `t` still toggles at runtime.
- Invalid config fails fast with a clear message and no terminal corruption; missing config uses defaults.
- `cargo test` / `cargo clippy` clean; coverage gate satisfied (config + parsing logic lives in the library, not `main.rs`).

---
**Progress Update — Steps 1–3** (2026-06-09)

✅ Completed (batched at user request)
- **Step 1**: `Palette` struct + `Theme` enum (`Default`/`HighContrast`/`Noir`) with builders in `src/theme.rs`; standalone `const`s retained as the source of `Palette::default()`. Tests pin the default palette to the constants and assert the three palettes differ.
- **Step 2**: `serde`/`toml`/`dirs` added to `Cargo.toml`; new `src/config.rs` (`Config { theme, view }`, `load`, `default_path`, `parse_args`); `ViewMode` gained `Deserialize` + `Default`; registered `pub mod config` in `lib.rs`.
- **Step 3**: `App` gained a `palette` field (defaulted) and `apply_config`; `main.rs` now parses args via the library, loads/validates config (fail-fast before terminal setup), and applies it. `USAGE` documents `--config` and the config keys.

📝 Important notes / deviations:
- **Decision applied**: config key is `view` (not `screen`); invalid config fails fast to stderr; CLI scope is `--config <path>` only.
- **Coverage-gate driven design**: two refactors were needed to hold the repo's 100%-line / 100%-function gate:
  - `load` resolves `$HOME` then delegates to a private `load_with_home(path, home)` so tests inject a temp home instead of mutating the shared `HOME` env var (mirrors `git::excludes`, which reads `HOME` concurrently). `default_path` returns `Option<PathBuf>` to avoid an untestable `?`-error region on a gated line.
  - `parse_args` takes `&[String]` (not a generic `IntoIterator`) so it has a single monomorphisation — the generic form produced per-array-size compiler regions that registered as a phantom uncovered line.
- Help text (`--config` + keys) was added now rather than deferred to Step 8 since `main.rs`'s `USAGE` was already being edited; the README doc remains for Step 8.
- Verified: `cargo fmt --check`, `cargo clippy --all-targets`, `cargo test` (225 tests) all clean; coverage gate (`--fail-under-lines 100 --fail-under-functions 100 --fail-under-regions 90`) exits 0. Smoke-tested `--version`, `--help`, fail-fast on a bad theme, unknown-arg rejection, and successful load of a valid `theme="noir"` / `view="inline"` config.

🔒 Deferred (not part of this feature; user opted to handle later):
- `cargo audit` shows 0 vulnerabilities, 5 informational warnings — all from pre-existing deps, none from the added `serde`/`toml`/`dirs`:
  - `git2` 0.19.0 unsound (RUSTSEC-2026-0008, fixed in ≥0.20.4) — direct dep, narrow trigger; candidate for a future bump.
  - `lru` 0.12.5 unsound (RUSTSEC-2026-0002) — transitive via ratatui 0.29; clears on a ratatui upgrade.
  - `bincode`/`yaml-rust` (syntect) + `paste` (ratatui) — unmaintained, trusted/compile-time only.
- Optional future: add a `cargo audit` step to `.github/workflows/ci.yml`.

🔍 Considerations for next steps (4–7):
- Render modules still read `theme::` `const`s; the `const`s must stay until Step 8 cleanup so intermediate steps render identically on the default theme.
- `App.palette` is now populated and ready to thread into the render pipeline (Steps 4–6).
- The `Highlighter` is still built unconditionally as `Highlighter::new()` in `app_loop.rs:38`; Step 7 will thread `config.theme` to it (noir → monochrome).
---

---
**Progress Update — Steps 4–8** (2026-06-09)

✅ Completed (batched at user request; parallel agents used where files were disjoint)
- **Steps 4–6 (render palette threading)** — done by the main session as one coherent change (the render modules are tightly coupled through shared function signatures and the `theme::COMMENT` sentinel, so they could not be safely split across agents):
  - `App` gained a `theme: Theme` field (alongside `palette`), set in `apply_config`, so the separately-built highlighter can match the theme.
  - `&Palette` is threaded from `app.palette` down through `render/mod.rs` → `body.rs` → `cell.rs` / `side.rs` / `inline.rs`, and into `overlay.rs`. Every production colour read now comes from the palette; `render/mod.rs` dropped its `theme` import entirely.
  - `cell.rs` constructors/helpers (`CellTint::added`/`removed`, `row_tints`, `cell_lines`, `char_style`, `gutter_style`, `pad_style`, `gutter_band_style`, `blank_cell`, `group_spans`) all take `&Palette`. The `theme::COMMENT` sentinel comparison stays; its *output* is now `palette.comment`.
- **Step 7 (theme-aware highlighter)** — done by a parallel background agent (touched only `highlight.rs` + `app_loop.rs`): added `Highlighter::for_theme(Theme)` with a `monochrome` flag; noir returns `None` for non-comment chars (renderer falls back to greys) while still tagging comments with the sentinel. `app_loop.rs` builds `Highlighter::for_theme(app.theme)`.
- **Step 8 (docs + cleanup)**:
  - README `## Configuration` section added by a parallel background agent (touched only `README.md`).
  - `theme.rs` module doc updated to describe the consts' final role.

📝 Important notes / deviations:
- **Consts were NOT removed** (the plan's original Step 8 said to inline+remove them). They are kept because `Palette::default()` is built from them, `theme::COMMENT` is the live highlighter sentinel, and the render unit tests assert against `theme::X` as the default-theme expected values. Removing them would force rewriting every colour assertion to `Palette::default().x` for zero behavioural gain. They are all referenced by production code, so there are no dead-code/unused warnings.
- **`run_lines` carries 8 args** (one over clippy's threshold) after gaining `palette`; added a documented `#[allow(clippy::too_many_arguments)]` rather than refactoring four more files + their tests into a context struct. Noted as a future cleanup in the code comment.
- **Parallelism rationale**: the render threading is one compile unit (shared signatures) and could not be parallelized without breaking compilation/coverage; the highlighter and README touch fully disjoint file sets and ran concurrently as background agents. Both self-verified green and integrated with no conflicts.
- **Verification (final, CI-equivalent)**: `cargo fmt --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` exits 0; `cargo test` → 229 pass; coverage gate (`--fail-under-lines 100 --fail-under-functions 100 --fail-under-regions 90`) exits 0 (every render file 100% lines/functions; TOTAL regions 99.32%). The default theme renders byte-identically to pre-theming (default palette ≡ the consts).

🏁 All planned steps (1–8) are complete.
---

---
**Follow-up — theme set revision** (2026-06-09)

✅ Completed (user request after trying the themes)
- **`default` is now the bright high-contrast palette** (the old `high-contrast` look). Done by repointing the `theme.rs` `const`s to the high-contrast RGB values — since `Palette::default()` is built from the consts, the look changed with zero churn to the render-test assertions (which pin `theme::X` as the default-palette expected values). `COMMENT` was deliberately left as `Indexed(240)` — it doubles as the highlighter's comment sentinel (an `Indexed` colour syntect never emits, so it never collides).
- **New `minimal` theme**: high-contrast *text* with no background fills. Implemented via a new `Palette.flat: bool` flag (data, not a code path per theme): when set, `CellTint::added/removed` return text-only tints (no bands/gutter/emphasis bg) and `char_style` bolds the intra-line change instead of painting a patch. Focus is shown by the existing cursor bar. Header bar + overlays keep their backgrounds (chrome). The diff layout (`side.rs`/`inline.rs`) needed no changes — it already derives backgrounds from `CellTint`, which now yields `None` under `flat`.
- **`noir` unchanged**; **`high-contrast` kept as a serde alias of `default`** so existing configs keep working.
- Theme enum is now `{ Default, Minimal, Noir }`. Updated `highlight.rs` test (`Minimal` is colored, only `Noir` is monochrome — the `matches!(theme, Noir)` guard needed no change), `config.rs` tests (alias + minimal), `main.rs` USAGE, and the README theme table/description.
- **Verification**: `cargo fmt --check` clean; `cargo clippy --all-targets --all-features -- -D warnings` exits 0; `cargo test` → 232 pass; coverage gate exits 0 (theme.rs/cell.rs/config.rs/highlight.rs all 100% lines + functions; TOTAL regions 99.33%). Reinstalled via `cargo install --path .`; confirmed `default`, `minimal`, and `high-contrast` (alias) all parse and `banded` (bogus) is rejected.

📝 Note: `minimal`'s removed colour is `Rgb(255, 90, 90)` (a readable bright red as plain text) rather than pure red; added is `Rgb(0, 255, 0)`. Both are easy to tweak in `Palette::minimal()`.

**Minimal-theme refinements** (2026-06-09): two `char_style` tweaks, scoped to `flat` palettes so the banded themes are untouched:
- **Comments**: grey on context lines, but take the line's diff colour on changed lines (`tint.fg.unwrap_or(palette.comment)` when `flat`) — so a comment-only add/remove still reads as a change rather than greying out like context.
- **Intra-line emphasis**: `Modifier::BOLD | Modifier::UNDERLINED` on the changed chars (bold alone was too weak on already-coloured text). Banded themes keep the background patch.
Both covered by new `cell.rs` tests; full gate green (233 tests, coverage exits 0).
---

---
**Bugfix — wrapped bottom rows unreachable in split** (2026-06-09, unrelated to themes)

Root cause: scroll was counted in logical diff rows, but the body renders soft-wrapped visual lines and clips to the viewport. `clamp_scroll` capped the max at `units - body_height`, so when bottom rows wrapped (common in the narrow split columns) the overflow couldn't be scrolled to — the last lines were unreachable.

Fix (option #1 — measure the tail, preserve virtualization):
- `src/render/body.rs`: added `wrapped()` / `unit_heights()` / `max_scroll(app, width, height)`. `max_scroll` walks the wrapped visual heights of the **tail** (bounded by the viewport) and caps scroll so the last visual line is always reachable. `unit_heights` mirrors the body's own walk — one entry per split row (taller column) or per inline sub-line (in the grouped removals-then-additions order), so it lines up with `app.scroll`. Re-exported as `crate::render::max_scroll`.
- `visible_lines` clamps the display scroll with it; `src/event.rs` `review()` clamps `app.scroll` with it (so `j`/`G`/half-page all reach the true bottom). `dispatch`/`review` gained a `body_width` param; `src/app_loop.rs` passes the terminal width.
- `src/model.rs`: removed the now-superseded `clamp_scroll` / `current_scroll_units` (the max is a layout concern — it needs the column width — so it can't live in the pure model) and their tests.
- New `body.rs` tests prove the regression is fixed (the last row is revealed at max scroll when rows wrap) and cover the inline grouped path + edge cases.

Verification: `cargo fmt --check` clean; `clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` → 235 pass; coverage gate exit 0 (body.rs 100% lines/functions; TOTAL 100%/100%, regions 99.35%). Reinstalled.

Known residual (row-granularity limit): if a *single* row wraps to more than a full viewport, scrolling to it pins its top (its own bottom still needs sub-row scroll, which the unit model doesn't have). Rare in practice; documented in `max_scroll`.

---

## Affected Files Summary

**New**
- `src/config.rs` — config types, loading, CLI arg parsing.

**Modified**
- `Cargo.toml` — `serde`, `toml`, `dirs`.
- `src/lib.rs` — register `config` module.
- `src/theme.rs` — `Palette`/`Theme` types; later, drop standalone `const`s.
- `src/model.rs` — `ViewMode: Deserialize`; `App.palette` + config application.
- `src/main.rs` — arg parsing, config load, themed `App`/`Highlighter`, help text.
- `src/render/mod.rs`, `overlay.rs`, `cell.rs`, `body.rs`, `side.rs`, `inline.rs`, `highlight.rs` — palette threading + theme-aware highlighting.
- `README.md` — config documentation.

**Deleted**
- None (the `theme.rs` `const`s are absorbed into `Palette::default()`, not relocated to a new file).
</content>
</invoke>
