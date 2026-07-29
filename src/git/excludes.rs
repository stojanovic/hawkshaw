//! Honoring the user's **global** git ignore configuration.
//!
//! libgit2's status walk already honors in-repo `.gitignore` and
//! `.git/info/exclude`, and it honors `core.excludesfile` when that value is an
//! *absolute* path. But, unlike git itself, libgit2 does **not** expand a
//! leading `~`/`~/` in `core.excludesfile`, nor fall back to the XDG default
//! `~/.config/git/ignore` when the value is unset. It also never consults the
//! other conventional locations people point `core.excludesfile` at
//! (`~/.gitignore_global`, `~/.gitignore`).
//!
//! So we resolve those files ourselves and feed their rules to libgit2 via
//! [`Repository::add_ignore_rule`], which the subsequent status walk honors —
//! giving the global-ignore parity the in-repo `.gitignore` handling already
//! has.
//!
//! Precedence note: for plain matches libgit2 ranks these below in-repo
//! `.gitignore`, but — exactly as with its own `core.excludesfile` handling —
//! it does not let an in-repo *negation* (`!foo`) re-include a globally-ignored
//! path. That divergence from git is a libgit2 limitation, identical whichever
//! way the global rules are supplied, so we accept it rather than reimplement
//! gitignore matching.

use std::path::PathBuf;

use anyhow::Result;
use git2::Repository;

/// The environment inputs that determine where the global ignore files live.
///
/// Injected rather than read inline so the path resolution is unit-testable
/// without mutating shared process state (`HOME`/`XDG_CONFIG_HOME`), which would
/// race across parallel tests.
struct Env {
    home: Option<PathBuf>,
    xdg_config_home: Option<PathBuf>,
    /// The `core.excludesfile` config value, if set to something non-empty.
    excludesfile: Option<String>,
}

impl Env {
    /// Read the relevant environment variables and the repo's
    /// `core.excludesfile` (which libgit2 resolves across system/global/local
    /// config for us).
    fn from_process(repo: &Repository) -> Env {
        let excludesfile = repo
            .config()
            .ok()
            .and_then(|c| c.get_string("core.excludesfile").ok())
            .filter(|s| !s.trim().is_empty());
        Env {
            home: std::env::var_os("HOME").map(PathBuf::from),
            xdg_config_home: std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            excludesfile,
        }
    }

    /// The ordered candidate global-ignore file paths.
    ///
    /// When `core.excludesfile` is set we trust it (after `~` expansion), like
    /// git. Otherwise we look in the usual spots: git's real XDG default first,
    /// then the common `~/.gitignore_global` / `~/.gitignore` conventions.
    fn candidates(&self) -> Vec<PathBuf> {
        if let Some(raw) = &self.excludesfile {
            return self.expand_tilde(raw).into_iter().collect();
        }
        let mut out = Vec::new();
        let xdg = self
            .xdg_config_home
            .clone()
            .or_else(|| self.home.as_ref().map(|h| h.join(".config")));
        if let Some(x) = xdg {
            out.push(x.join("git").join("ignore"));
        }
        if let Some(home) = &self.home {
            out.push(home.join(".gitignore_global"));
            out.push(home.join(".gitignore"));
        }
        out
    }

    /// Expand a leading `~` / `~/` to `$HOME`; other paths pass through. Yields
    /// nothing when expansion is needed but `$HOME` is unknown.
    fn expand_tilde(&self, raw: &str) -> Option<PathBuf> {
        let raw = raw.trim();
        if raw == "~" {
            return self.home.clone();
        }
        match raw.strip_prefix("~/") {
            Some(rest) => self.home.as_ref().map(|h| h.join(rest)),
            None => Some(PathBuf::from(raw)),
        }
    }
}

/// Load the user's global ignore rules into `repo` so the working-tree status
/// walk excludes the same files git would. Best-effort: missing or unreadable
/// candidates are skipped.
pub fn load_global(repo: &Repository) -> Result<()> {
    load_from(repo, &Env::from_process(repo))
}

fn load_from(repo: &Repository, env: &Env) -> Result<()> {
    for path in env.candidates() {
        // A missing file is the common case (the user only has one of the
        // candidates); skip it rather than failing the snapshot.
        if let Ok(contents) = std::fs::read_to_string(&path) {
            if !contents.trim().is_empty() {
                repo.add_ignore_rule(&contents)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use git2::StatusOptions;

    fn env(home: Option<&str>, xdg: Option<&str>, excludesfile: Option<&str>) -> Env {
        Env {
            home: home.map(PathBuf::from),
            xdg_config_home: xdg.map(PathBuf::from),
            excludesfile: excludesfile.map(String::from),
        }
    }

    /// Untracked paths a snapshot-style walk would surface (i.e. not ignored).
    fn untracked(repo: &Repository) -> Vec<String> {
        let mut opts = StatusOptions::new();
        opts.include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false);
        let mut v: Vec<String> = repo
            .statuses(Some(&mut opts))
            .unwrap()
            .iter()
            .filter(|s| s.status().is_wt_new())
            .filter_map(|s| s.path().ok().map(str::to_string))
            .collect();
        v.sort();
        v
    }

    #[test]
    fn excludesfile_expands_tilde_slash() {
        let c = env(Some("/home/u"), None, Some("~/.gitignore_global")).candidates();
        assert_eq!(c, vec![PathBuf::from("/home/u/.gitignore_global")]);
    }

    #[test]
    fn excludesfile_bare_tilde_is_home() {
        let c = env(Some("/home/u"), None, Some("~")).candidates();
        assert_eq!(c, vec![PathBuf::from("/home/u")]);
    }

    #[test]
    fn excludesfile_tilde_without_home_yields_nothing() {
        assert!(env(None, None, Some("~")).candidates().is_empty());
        assert!(env(None, None, Some("~/x")).candidates().is_empty());
    }

    #[test]
    fn excludesfile_absolute_passes_through() {
        let c = env(None, None, Some("/etc/gitignore")).candidates();
        assert_eq!(c, vec![PathBuf::from("/etc/gitignore")]);
    }

    #[test]
    fn fallbacks_prefer_explicit_xdg() {
        let c = env(Some("/home/u"), Some("/xdg"), None).candidates();
        assert_eq!(
            c,
            vec![
                PathBuf::from("/xdg/git/ignore"),
                PathBuf::from("/home/u/.gitignore_global"),
                PathBuf::from("/home/u/.gitignore"),
            ]
        );
    }

    #[test]
    fn fallbacks_derive_xdg_from_home() {
        let c = env(Some("/home/u"), None, None).candidates();
        assert_eq!(
            c,
            vec![
                PathBuf::from("/home/u/.config/git/ignore"),
                PathBuf::from("/home/u/.gitignore_global"),
                PathBuf::from("/home/u/.gitignore"),
            ]
        );
    }

    #[test]
    fn no_home_no_xdg_yields_no_candidates() {
        assert!(env(None, None, None).candidates().is_empty());
    }

    #[test]
    fn load_from_excludes_matching_untracked_files() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();

        // A fake "home" holding the three conventional candidates: a populated
        // XDG file (matches), an empty global file (skipped), and a missing
        // `~/.gitignore` (skipped) — exercising every read branch at once.
        let home = dir.path().join("home");
        let xdg = home.join(".config/git");
        std::fs::create_dir_all(&xdg).unwrap();
        std::fs::write(xdg.join("ignore"), "# editor cruft\n*.swp\nbuild/\n").unwrap();
        std::fs::write(home.join(".gitignore_global"), "   \n").unwrap();

        std::fs::write(dir.path().join("notes.swp"), "x").unwrap();
        std::fs::create_dir(dir.path().join("build")).unwrap();
        std::fs::write(dir.path().join("build/out.o"), "x").unwrap();
        std::fs::write(dir.path().join("keep.rs"), "x").unwrap();

        let e = env(home.to_str(), None, None);
        load_from(&repo, &e).unwrap();

        let got = untracked(&repo);
        assert!(!got.iter().any(|p| p == "notes.swp"), "{got:?}");
        assert!(!got.iter().any(|p| p.starts_with("build")), "{got:?}");
        assert!(got.iter().any(|p| p == "keep.rs"), "{got:?}");
    }

    #[test]
    fn from_process_reads_excludesfile_config() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();

        // Unset by default.
        assert!(Env::from_process(&repo).excludesfile.is_none());

        // A blank value is treated as unset.
        repo.config()
            .unwrap()
            .set_str("core.excludesfile", "  ")
            .unwrap();
        assert!(Env::from_process(&repo).excludesfile.is_none());

        // A real value is surfaced.
        repo.config()
            .unwrap()
            .set_str("core.excludesfile", "/tmp/ignore")
            .unwrap();
        assert_eq!(
            Env::from_process(&repo).excludesfile.as_deref(),
            Some("/tmp/ignore")
        );
    }

    #[test]
    fn load_global_is_best_effort_on_a_real_repo() {
        let dir = tempfile::tempdir().unwrap();
        let repo = Repository::init(dir.path()).unwrap();
        // Reads the ambient environment; must not error regardless of whether
        // the host actually has global ignore files.
        load_global(&repo).unwrap();
    }
}
