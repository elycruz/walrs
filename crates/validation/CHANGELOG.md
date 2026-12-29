# Changelog

All notable changes to `walrs_validation` are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this crate adheres
to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

Initial crates.io release. The notes below describe changes that landed on
`main` before the first publish.

### Release preparation

- Minimum supported Rust version is 1.89.
- Dropped the unused `thiserror` dependency.

### Added — [issue #330](https://github.com/elycruz/walrs/issues/330)

- `Rule::localized(locale)` returns a `LocalizedRule`: the rule borrowed
  together with a default locale for its message providers. It implements
  `ValidateRef`, `ValidateRefAll` and their async counterparts for the same
  types as `Rule`, so a locale can be chosen per call without cloning the rule.
  A locale set on the rule itself (`with_locale`) still wins.

### Added — [issue #326](https://github.com/elycruz/walrs/issues/326)

- `ValidateRefAll<T>` and, under the `async` feature, `ValidateRefAllAsync<T>`:
  fail-slow validation that returns every violation instead of stopping at the
  first. Implemented for `Rule<str>`, the numeric rules, `Rule<bool>` and
  `Rule<char>`.

Removes the dynamic `Value` path. See
[`md/plans/2026-04-25-dynamic-path-removal.md`](https://github.com/elycruz/walrs/blob/main/md/plans/2026-04-25-dynamic-path-removal.md)
and [issue #267](https://github.com/elycruz/walrs/issues/267) for context.

### Removed (breaking)

- `Value` enum and all variants (`I64`, `U64`, `F64`, `Str`, `Bool`, `Array`,
  `Object`, `Null`).
- `ValueExt` trait and the `value!` macro.
- `Rule<Value>` and `Condition<Value>` dispatch (`crates/validation/src/rule_impls/value.rs`).
- `IsEmpty for Value` impl.
- The `value` feature flag.
- `value_validation` example.

### Changed (breaking)

- `serde_json_bridge` no longer implies the removed `value` feature. The
  bridge uses `serde_json::Value` directly and never required the now-removed
  `walrs_validation::Value`.
- `serde_json` is now an optional dependency, gated on `serde_json_bridge`.

### Migration

Replace `Field<Value>` / `Rule<Value>` / `FilterOp<Value>` with typed
struct definitions and `#[derive(Fieldset)]` from `walrs_fieldset_derive`.
