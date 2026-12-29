//! `hawkshaw` — a focused, fullscreen, side-by-side git review tool.
//!
//! The crate is split into a thin binary (`src/main.rs`) and this library so
//! that every piece of logic is reachable from tests without driving a real
//! terminal. Modules are added incrementally per the implementation plan in
//! `roadmap/triage-implementation-plan.md`; this root currently establishes the
//! crate and its 100% coverage gate.

pub mod app_loop;
pub mod clip;
pub mod config;
pub mod decisions;
pub mod diff;
pub mod event;
pub mod git;
pub mod lint;
pub mod model;
pub mod render;
pub mod terminal;
pub mod theme;
pub mod undo;

/// The package version string, surfaced by the binary's `--version`/`--help`
/// output (wired in the final step). Defined here so the library — not the
/// coverage-excluded `main.rs` — owns it.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_cargo_manifest() {
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
        assert!(!version().is_empty());
    }
}
