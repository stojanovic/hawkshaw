# Contributing to hawkshaw

Thanks for taking an interest. This file covers how to build the project, what
CI enforces, and how the code is laid out.

## Prerequisites

A stable Rust toolchain. The dev container pins 1.96.0; anything recent should
work. There is no system `libgit2` requirement: `git2` is built with
`default-features = false`, so `libgit2-sys` compiles a bundled copy and skips
the OpenSSL and libssh2 dependencies entirely.

If you would rather not install a toolchain locally, `devtools/` ships an
optional Docker image. See [devtools/README.md](devtools/README.md).

## Build and run

```sh
cargo build
cargo run                    # review the working tree of this repo
cargo install --path .       # install the binary as `hawkshaw`
```

## The checks CI runs

Every pull request runs the four commands below. Run them locally before
opening one, in this order:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo build --all-targets
cargo llvm-cov \
  --ignore-filename-regex '(src/main\.rs|tests/)' \
  --fail-under-lines 100 \
  --fail-under-functions 100 \
  --fail-under-regions 90
```

Clippy warnings are errors. Formatting is not negotiable, so let `cargo fmt`
settle it.

### The coverage gate

This is the one that surprises people, so read it before you write code.

**Line and function coverage must be 100%.** New code without a test that
exercises it will fail CI. Regions are gated at 90% instead, because an exact
region bar fights compiler-generated regions (arithmetic overflow panic arms,
derive internals, let-else divergence) that represent no real test gap.

`src/main.rs` is the only excluded file. It is thin glue over a real terminal
and stdout, so keep it that way: anything with logic worth testing belongs in
the library, not the binary.

Install the coverage tool with:

```sh
cargo install cargo-llvm-cov
```

Then `cargo llvm-cov --html --open` to see exactly which lines you missed.

## How the code is organised

The crate is split into a thin binary (`src/main.rs`) and a fully testable
library (`src/lib.rs`). That split exists to serve the coverage gate.

| Path | What lives there |
|------|------------------|
| `src/model.rs` | `App` state: files, hunks, verdicts, cursor, view mode |
| `src/event.rs` | Key handling, one function per binding |
| `src/app_loop.rs` | The draw/read/dispatch loop |
| `src/git/` | Status snapshot, ignore rules, applying verdicts to the index |
| `src/diff/` | Line pairing and intra-line change detection (`similar`) |
| `src/render/` | Ratatui widgets: split, inline, cells, overlays, highlighting |
| `src/theme.rs` | The three palettes |
| `src/config.rs` | TOML config parsing and validation |
| `src/decisions.rs` | Reading the decision log and finding its places |
| `src/lint.rs` | `decision-file lint`, the strict check of that log |
| `src/undo.rs` | The undo stack behind `u` |
| `src/clip.rs` | OSC 52 clipboard writes |

Tests live in two places. Unit tests sit in `#[cfg(test)]` modules beside the
code they cover. Integration tests are in `tests/`, and the ones that touch git
build a throwaway on-disk repository through the `Scratch` helper in
`tests/support/mod.rs`, which cleans itself up on drop. Use it rather than
mocking `git2`.

## Pull requests

- One concern per pull request. A small diff gets reviewed; a large one waits.
- Explain what the change does and why in the description. If it changes what a
  key does or what a config value means, update `README.md` in the same PR.
- Add the test with the change, not after it. The coverage gate will insist
  anyway.
- Keep commits readable. Squashing before merge is fine.

## Reporting bugs

Open an issue with your OS, terminal emulator, `hawkshaw --version`, and the
steps that reproduce the problem. Rendering bugs are much easier to fix with a
screenshot and the terminal width you saw them at, since the layout switches
behaviour at 120 columns.

## Cutting a release

Releases are built by CI, not by hand. The process:

1. Land every change on `main` and update `CHANGELOG.md` — move the entries
   from `Unreleased` into a new `## [X.Y.Z] - YYYY-MM-DD` section.
2. Bump `version` in `Cargo.toml` to the same `X.Y.Z` and commit.
3. Tag and push:

   ```sh
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

The tag push triggers `.github/workflows/release.yml`. The four build jobs
(Linux and macOS, x86_64 and arm64) only compile and package tarballs as
workflow artifacts; they never touch the release. Once all four succeed, a
single `finalize` job creates the GitHub Release and attaches every tarball,
the merged `checksums.txt`, and `install.sh` in one call — so the release is
never published half-populated, and `/releases/latest` only ever points at a
complete release. The workflow refuses to build if the tag does not match
`Cargo.toml`'s version, so a release can never disagree with its manifest.
`install.sh` is what users pipe to `sh`; it verifies each tarball against
`checksums.txt` before installing.

## License

By contributing, you agree that your contributions are licensed under the MIT
License that covers this project. See [LICENSE](LICENSE).
