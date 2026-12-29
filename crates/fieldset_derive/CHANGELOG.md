# Changelog

All notable changes to `walrs_fieldset_derive` are documented here. The format
follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and this crate
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - Unreleased

Initial crates.io release. The notes below describe changes that landed on
`main` before the first publish.

### Release preparation

- `#[validate(custom = "f")]` on `String` / `Option<String>` fields takes
  `fn(&str) -> RuleResult`, matching `custom_async`. String fields now
  generate `Rule<str>`, so `fn(&String)` validators and
  `MessageContext<String>` message functions must switch to `&str` /
  `MessageContext<str>`.
- Minimum supported Rust version is 1.89.
- Generated code resolves `walrs_validation` and `walrs_filter` through
  `walrs_fieldfilter::validation` and `walrs_fieldfilter::filter`, so neither
  needs to be a direct dependency.
- `#[fieldset(async)]` no longer wraps the generated `FieldsetAsync` impl in
  `#[cfg(feature = "async")]`. Enabling `walrs_fieldfilter`'s `async` feature
  is now sufficient; the consuming crate does not need its own `async` feature.

Removes the dynamic `FormData` bridge. See
[`md/plans/2026-04-25-dynamic-path-removal.md`](https://github.com/elycruz/walrs/blob/main/md/plans/2026-04-25-dynamic-path-removal.md)
and [issue #267](https://github.com/elycruz/walrs/issues/267) for context.

### Removed (breaking)

- `#[fieldset(into_form_data)]` and `#[fieldset(try_from_form_data)]` struct
  attributes.
- `gen_form_data` codegen module (the `From<&T> for FormData` and
  `TryFrom<FormData> for T` impl emitters).

### Migration

The bridge attributes existed only to interoperate with the now-removed
`walrs_form::FormData`. Typed struct fields no longer need a dynamic
counterpart — derive `Fieldset` directly on the struct.
