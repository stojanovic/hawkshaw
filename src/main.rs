//! Thin binary entry point. All logic lives in the `triage` library so it can
//! be tested without a real terminal; this file is intentionally kept to glue
//! only and is excluded from coverage (see `.github/workflows/ci.yml`).

fn main() -> anyhow::Result<()> {
    Ok(())
}
