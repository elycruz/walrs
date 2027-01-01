# AGENTS.md

Instructions for AI coding agents working in this repository.

## Project

`walrs` is a Rust workspace (edition 2024, MSRV 1.89) of web-application building blocks. The root `walrs` crate is an umbrella that re-exports the sub-crates behind feature flags.

| Path                     | Crate                   | Notes                                              |
|--------------------------|-------------------------|----------------------------------------------------|
| `crates/validation`      | `walrs_validation`      | crates.io-bound; has fuzz targets                  |
| `crates/validation_poc`  | `walrs_validation_poc`  | unpublished proof of concept (issue #376)          |
| `crates/validation_poc_derive` | `walrs_validation_poc_derive` | unpublished; proc-macro for `walrs_validation_poc` |
| `crates/filter`          | `walrs_filter`          | crates.io-bound; has fuzz targets                  |
| `crates/fieldfilter`     | `walrs_fieldfilter`     | crates.io-bound; has fuzz targets                  |
| `crates/fieldset_derive` | `walrs_fieldset_derive` | crates.io-bound; proc-macro for `walrs_fieldfilter` |
| `crates/acl`             | `walrs_acl`             |                                                    |
| `crates/rbac`            | `walrs_rbac`            |                                                    |
| `crates/acl-wasm`        | `walrs_acl_wasm`        | `wasm-pack` build, JS tests in `tests-js/`         |
| `crates/rbac-wasm`       | `walrs_rbac_wasm`       | `wasm-pack` build, JS tests in `tests-js/`         |
| `crates/graph`           | `walrs_graph`           |                                                    |
| `crates/digraph`         | `walrs_digraph`         |                                                    |
| `crates/navigation`      | `walrs_navigation`      |                                                    |

Toolchain constraints:

- The workspace as a whole is built and tested on **nightly** (`walrs_filter`'s `fn_traits` / `nightly` features need it).
- The crates.io-bound crates must also build and pass tests on **stable and 1.89**. Don't use nightly-only features, or APIs newer than 1.89, in them outside the nightly-gated features. If the MSRV has to move, say so — don't bump it silently.

## Working Principles

For trivial tasks, use judgment — these bias toward caution over speed.

### 1. Think before coding

- State your assumptions. If uncertain, ask.
- If a request has multiple interpretations, present them — don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If something is unclear, stop, name what's confusing, and ask.

### 2. Simplicity first

Write the minimum code that solves the problem:

- No features beyond what was asked.
- No abstractions for single-use code.
- No flexibility or configurability that wasn't requested.
- No error handling for impossible scenarios.

### 3. Surgical changes

Every changed line should trace directly to the request.

- Don't "improve" adjacent code, comments, or formatting, and don't refactor things that aren't broken.
- Match the existing style, even if you'd do it differently.
- Remove imports, variables, and functions that *your* change made unused. If you notice unrelated dead code, mention it — don't delete it.

This does not override [After Changing Code](#after-changing-code): updating what your change affects is part of the task, not scope creep.

### 4. Goal-driven execution

Turn the task into something verifiable, then loop until it is verified:

- "Add validation" → write tests for invalid inputs, then make them pass.
- "Fix the bug" → write a test that reproduces it, then make it pass.
- "Refactor X" → tests pass before and after.

For multi-step tasks, state a brief plan with a check per step. Work in small increments, and treat an unexpected result as a hypothesis to test rather than something to guess past.

## Commands

Run from the repo root (rustup's default toolchain is expected to be nightly; otherwise add `+nightly`).

```sh
# Format and lint
cargo fmt --all
cargo clippy --workspace --all-features --all-targets --fix --allow-dirty --allow-staged

# Build and test — mirrors CI
cargo build --all-features
cargo test --workspace --all-features

# Stable / MSRV check for the crates.io-bound crates — mirrors CI
cargo +stable test \
  -p walrs_validation -p walrs_filter -p walrs_fieldset_derive -p walrs_fieldfilter \
  --features walrs_validation/async,walrs_validation/chrono,walrs_validation/jiff,walrs_fieldfilter/derive,walrs_fieldfilter/async

# Coverage (HTML report; extra args are passed to cargo llvm-cov)
sh ./llvm-cov-all.sh --all-features

# WASM crates (from crates/acl-wasm or crates/rbac-wasm)
wasm-pack build --target nodejs && (cd tests-js && npm ci && npm test)

# Fuzz smoke test (from crates/validation, crates/filter, or crates/fieldfilter)
cargo fuzz list
cargo fuzz run <target> -- -max_total_time=60
```

While iterating, scope to the crate you are changing (`cargo test -p walrs_validation --all-features`), then run the full set before committing.

Formatting is 2-space indentation (`.rustfmt.toml`, `.editorconfig`) — let `cargo fmt` decide; don't hand-format.

## Git

- Use the local `gh` CLI for GitHub issues and PRs.
- **An issue must exist before work starts**, unless told otherwise. If there isn't one, ask whether to create it.
- **Never commit to `main`.** Work on a feature branch named `<issue-number>-<short-description>` (e.g. `321-field-api-completion`), in a git worktree when working in parallel.
- Commit messages follow Conventional Commits, scoped by crate name, with the issue number after the colon:
  - `feat(walrs_fieldfilter): #326 Field::break_on_failure defaults to true`
  - `fix(walrs_filter): #324 string-only TryFilterOp error no longer says "numeric" for bool/char`
  - Mark breaking changes with `!` — `feat(walrs_fieldfilter)!: #332 ...`.
  - Omit the scope for repo-wide changes — `docs: #324 ...`.
- Keep commits and PRs focused: one logical change each.
- Before committing, on your branch:
  - `cargo fmt` and `cargo clippy --fix` have been run.
  - Build and tests pass.
  - Changed code is above 80% coverage.

### Worktrees

Place new worktrees in `.claude/worktrees/` (Claude Code) or `.github/worktrees/` (other agents), named after the branch. Both are git-ignored.

## After Changing Code

A change isn't done until everything it affects is updated:

- Call-sites, tests, benches, examples, doc comments, and READMEs.
- The crate's `CHANGELOG.md`, where it has one — [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format, entries headed with the issue link (e.g. `### Added — [issue #330](...)`). Call out breaking changes.
- When a crate is added, renamed, or removed (in `crates/` and/or the workspace `Cargo.toml`): the root `README.md` (sub-crates table, feature flags list), the umbrella `walrs` crate's features and re-exports (root `Cargo.toml`, `src/lib.rs`), and the crate table in this file.
- When a crate that has a fuzz workflow entry or a `publishable` CI entry gains or loses features or fuzz targets: `.github/workflows/`.
- Coverage of the changed code stays above 80%.

## File/Code Scanning

Ignore the following unless instructed otherwise:

- `_recycler/`
- `**/archived/`
- `**/.idea/`
- `**/target/`, `**/pkg/`, `**/node_modules/`
- `.claude/worktrees/`, `.github/worktrees/` — other branches' checkouts; searching them returns duplicate, possibly stale, matches.

## Related Resources

- `.github/skills/` — agent skills for this repo (`issue-worktree-fleet`, `review-target`).
- `md/plans/`, `md/discussions/`, `md/comparisons/`, `md/analyses/` — design notes, plans and crate reviews.
- `crates/fieldfilter/DESIGN.md`, `crates/navigation/DESIGN.md` — per-crate design docs.
