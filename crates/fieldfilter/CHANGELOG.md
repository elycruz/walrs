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

### Added — [issue #325](https://github.com/elycruz/walrs/issues/325)

- `Field::validate_option` and `Field::sanitize_option` (and
  `validate_option_async` / `sanitize_option_async`) handle optional values:
  `None` passes unless the rule requires a value, and filters are skipped.

### Added — [issue #331](https://github.com/elycruz/walrs/issues/331)

- `Field<T>` implements `Filter<T>`, `TryFilter<T>`, `ValidateRef<T::Ref>`,
  `Validate<T>` and `ValidateRefAll<T::Ref>`, plus `ValidateRefAsync`,
  `ValidateAsync` and `ValidateRefAllAsync` under `async`. `ValidateRef` /
  `Validate` return the first violation and `ValidateRefAll` returns all of
  them, whatever `break_on_failure` says. `TryFilter` returns the `FilterError`
  rather than `Violations`.

### Added — [issue #332](https://github.com/elycruz/walrs/issues/332)

- `Field::builder()`, shorthand for `FieldBuilder::<T>::default()`.

### Changed (breaking) — [issue #332](https://github.com/elycruz/walrs/issues/332)

- `FieldBuilder::build()` returns `Result<Field<T>, Infallible>`: it could
  never fail, and the error type now says so. The generated
  `FieldBuilderError` type is gone. Existing `.build().unwrap()` calls compile
  unchanged.

### Removed (breaking) — [issue #329](https://github.com/elycruz/walrs/issues/329)

- `Field::name` and `FieldBuilder::name`: nothing read the name. A `"name"`
  key in serialized config is ignored when deserializing.

### Changed (breaking) — [issue #330](https://github.com/elycruz/walrs/issues/330)

- `Field::locale` is passed to the rule on each call instead of cloning the
  rule tree, so `Field::apply_locale` is removed. A locale set on the rule
  itself (`Rule::with_locale`) now takes precedence over the field's.
  Violations from a failing fallible filter are not localized.

### Added — [issue #324](https://github.com/elycruz/walrs/issues/324)

- `Field<T>` operations (`filter`, `try_filter`, `validate`, `sanitize`, their
  `_ref` forms and the async variants) now work for every `FieldValue` type —
  the integer and float primitives, `bool` and `char` — not just `String`.

### Changed (breaking) — [issue #324](https://github.com/elycruz/walrs/issues/324)

- `FieldValue` is sealed and can no longer be implemented outside the crate.
- `Field`'s `_ref` methods take `&T::Ref` (`&str` for `Field<String>`, as before).

### Changed — [issue #326](https://github.com/elycruz/walrs/issues/326)

- `Field::break_on_failure` now takes effect and defaults to `true`, so
  `validate*` and `sanitize*` return the first violation, as before. Set it to
  `false` to collect every violation of the rule. Previously the flag
  defaulted to `false` and was ignored.

### Fixed — [issue #327](https://github.com/elycruz/walrs/issues/327)

- `Field` deserializes when `break_on_failure` is omitted (it defaults to `true`).

### Changed (breaking) — [issue #319](https://github.com/elycruz/walrs/issues/319)

- `Field::filters: Option<Vec<FilterOp<T>>>` is now `Field::filter: Option<FilterOp<T>>`,
  and `Field::try_filters: Option<Vec<TryFilterOp<T>>>` is now
  `Field::try_filter: Option<TryFilterOp<T>>`, mirroring `Field::rule`. The
  serialized keys change accordingly (`"filters": [..]` becomes
  `"filter": {"type": "Chain", "config": [..]}`).
- `FieldBuilder` has a singular and a plural setter for each slot:
  `rule` / `rules`, `filter` / `filters`, `try_filter` / `try_filters`. The
  singular setters store the value as-is; the plural setters wrap the `Vec` in
  `Rule::All` / `FilterOp::Chain` / `TryFilterOp::Chain`. Existing
  `.filters(vec![..])` / `.try_filters(vec![..])` builder calls keep working.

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
