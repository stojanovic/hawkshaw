# roadmap

Historical planning documents, kept for the record.

Everything under [`archive/`](archive/) describes how a piece of hawkshaw was
designed before it was built. These are **not** current specifications and are
not maintained. Where a document disagrees with the code, the code is right.
Read `src/` and [CONTRIBUTING.md](../CONTRIBUTING.md) for how things actually
work today, and open an issue for anything still on the table.

| Document | What it covers |
|----------|----------------|
| [`archive/triage-git-review-tool.md`](archive/triage-git-review-tool.md) | The original product brief: the problem, the scope, what was ruled out |
| [`archive/triage-implementation-plan.md`](archive/triage-implementation-plan.md) | Step-by-step build plan for the first version |
| [`archive/triage-pseudocode.md`](archive/triage-pseudocode.md) | Pseudocode sketches of the diff pairing and render pipeline |
| [`archive/themes-and-config-file.md`](archive/themes-and-config-file.md) | Design of the three themes and the TOML config, shipped 2026-06-09 |

One note on `themes-and-config-file.md`: it defers a set of dependency security
advisories to separate work. That work is done. `git2` 0.21 and `lru` 0.18 are
in `Cargo.lock`, and the advisories it mentions no longer apply.

The project name changed during development. Documents written before the
rename call the tool "triage".
