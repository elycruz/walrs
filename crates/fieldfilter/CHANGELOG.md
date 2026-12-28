# Changelog

All notable changes to `walrs_fieldfilter` are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this crate adheres
to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

Initial crates.io release. The notes below describe changes that landed on
`main` before the first publish.

### Release preparation

- Minimum supported Rust version is 1.89.
- `walrs_validation` and `walrs_filter` are re-exported whole as
  `walrs_fieldfilter::validation` and `walrs_fieldfilter::filter`, and
  `ValidatorResult` is re-exported at the root. `#[derive(Fieldset)]` output
  resolves through these, so neither crate needs to be a direct dependency.

Removes the dynamic `FieldFilter` / `Value` path. See
[`md/plans/2026-04-25-dynamic-path-removal.md`](https://github.com/elycruz/walrs/blob/main/md/plans/2026-04-25-dynamic-path-removal.md)
and [issue #267](https://github.com/elycruz/walrs/issues/267) for context.

### Removed (breaking)

- `FieldFilter` type and the `field_filter` module.
- `CrossFieldRule` and `CrossFieldRuleType` types.
- `Field<Value>` impls (sync and async).
- Re-exports of `Value` and `ValueExt` from `walrs_validation`.
- `field_filter` example.
- `fuzz_fieldfilter_validate` fuzz target.

### Migration

Define a typed struct describing your fields and use `#[derive(Fieldset)]`
from `walrs_fieldset_derive`. Cross-field rules are expressed via the
`#[cross_validate(...)]` derive attribute.
