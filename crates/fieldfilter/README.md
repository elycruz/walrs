# walrs_fieldfilter

Field-level validation and filtering for form processing.

## Overview

`walrs_fieldfilter` provides the core validation and filtering infrastructure for form processing, built around `Field<T>` for single-field configuration and `Fieldset` for typed multi-field structs.

## Key Types

### Field<T>

Unified field configuration for validation and filtering. A field owns `T`
values while its rule validates the borrowed form given by `FieldValue::Ref`,
so `Field<String>` holds a `Rule<str>` and custom rule functions take `&str`:

```rust
use walrs_fieldfilter::{Field, FieldBuilder};
use walrs_fieldfilter::FilterOp;
use walrs_fieldfilter::Rule;

// Simple field with just a rule (filters are optional)
let required_field: Field<String> = FieldBuilder::default()
    .rule(Rule::Required)
    .build()
    .unwrap();

// Field with rule and filter operations
let sanitized_field: Field<String> = FieldBuilder::default()
    .rule(Rule::Required.and(Rule::MinLength(3)))
    .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
    .build()
    .unwrap();

// Each builder slot has a singular setter taking one (possibly composed) value and a
// plural setter taking a list: `.rule(..)` / `.rules(vec![..])`, `.filter(..)` /
// `.filters(vec![..])`, `.try_filter(..)` / `.try_filters(vec![..])`. The plural forms
// store `Rule::All` / `FilterOp::Chain` / `TryFilterOp::Chain`, so these two are equal:
let composed_field: Field<String> = FieldBuilder::default()
    .rules(vec![Rule::Required, Rule::MinLength(3)])
    .filter(FilterOp::Trim.then(FilterOp::Lowercase))
    .build()
    .unwrap();
assert_eq!(composed_field, sanitized_field);

// Validate
assert!(required_field.validate("".to_string()).is_err());
assert!(sanitized_field.validate("hello".to_string()).is_ok());
```

`Field<T>` works the same way for the scalar types — every integer and float
primitive, `bool` and `char` — which are their own borrowed form:

```rust
use walrs_fieldfilter::{Field, FieldBuilder, FilterOp, Rule};

let age: Field<i64> = FieldBuilder::default()
    .filter(FilterOp::Clamp { min: 0, max: 150 })
    .rule(Rule::Min(18))
    .build()
    .unwrap();

assert!(age.validate_ref(&21).is_ok());
assert!(age.validate(17).is_err());
assert_eq!(age.sanitize(200).unwrap(), 150);
```

Optional values go through `validate_option` / `sanitize_option`: `None` passes
unless the rule requires a value, and filters are skipped for it.

```rust
use walrs_fieldfilter::{Field, FilterOp, Rule};

let nickname = Field::<String>::builder()
    .filter(FilterOp::Trim)
    .rule(Rule::MinLength(3))
    .build()
    .unwrap();

assert_eq!(nickname.sanitize_option(None).unwrap(), None);
assert_eq!(
    nickname.sanitize_option(Some("  abc  ".to_string())).unwrap(),
    Some("abc".to_string())
);
assert!(nickname.validate_option(Some("ab")).is_err());

let email = Field::<String>::builder()
    .rules(vec![Rule::Required, Rule::Email(Default::default())])
    .build()
    .unwrap();
assert!(email.validate_option(None).is_err());
```

`Field::locale` is handed to the rule's message providers on every call; a
locale set on the rule itself (`Rule::with_locale`) takes precedence.
Violations from a failing fallible filter carry the `FilterError` text and are
not localized.

`Field::break_on_failure` (default `true`) chooses between stopping at the
first violation and collecting every violation of the rule. It applies to the
`validate*` and `sanitize*` methods, and only makes a difference for composed
rules (`Rule::All`, `.and(..)`, `.rules(vec![..])`):

```rust
use walrs_fieldfilter::{Field, Rule};

let build = |break_on_failure: bool| {
    Field::<String>::builder()
        .rules(vec![Rule::MinLength(5), Rule::Email(Default::default())])
        .break_on_failure(break_on_failure)
        .build()
        .unwrap()
};

// "a" is too short and is not an email address.
assert_eq!(build(true).validate_ref("a").unwrap_err().len(), 1);
assert_eq!(build(false).validate_ref("a").unwrap_err().len(), 2);
```

It does not change filtering: in `sanitize*`, a failing fallible filter returns
its one violation and the rule is not run. In JSON it is the
`"break_on_failure"` key, which defaults to `true` when omitted. It is separate
from `#[fieldset(break_on_failure)]` on `#[derive(Fieldset)]`, which stops at
the first field with violations.

`Field<T>` also implements the `Filter` / `TryFilter` and `ValidateRef` /
`Validate` / `ValidateRefAll` traits (and their async counterparts), so it can
be passed wherever those are expected. Through the traits, `ValidateRef` and
`Validate` return the first violation and `ValidateRefAll` returns all of
them, independent of `break_on_failure`; `TryFilter` returns the `FilterError`.

### FilterOp<T> Enum

Serializable filter operations for value transformation (defined in `walrs_filter`, re-exported here):

```rust
use walrs_fieldfilter::FilterOp;

let filters: Vec<FilterOp<String>> = vec![
    FilterOp::Trim,
    FilterOp::Lowercase,
    FilterOp::StripTags,
];

// apply_ref accepts &str — no allocation needed at the call site
let mut value = "  <b>HELLO</b>  ".to_string();
for filter in &filters {
    value = filter.apply_ref(&value).into_owned();
}
assert_eq!(value, "hello");
```

Available filter operations:

- `Trim` - Remove whitespace
- `Uppercase` / `Lowercase` - Case transformation
- `StripTags` - Remove HTML tags
- `Slug` - URL-safe slug generation
- `Clamp(min, max)` - Numeric clamping
- `Chain(ops)` - Sequential filter chain
- `Custom(fn)` - Custom filter function

For fallible transformations (e.g., parsing), use `TryFilterOp` together with `FilterError`.

### Fieldset

Typed struct validation and filtering with compile-time guarantees — the recommended approach for multi-field forms. Use the `derive` feature to auto-generate implementations:

```rust
use walrs_fieldfilter::{DeriveFieldset, Fieldset};

#[derive(Debug, DeriveFieldset)]
struct ContactForm {
    #[validate(required, email)]
    #[filter(trim, lowercase)]
    email: String,

    #[validate(required, min_length = 2)]
    #[filter(trim)]
    name: String,
}

fn main() {
    let form = ContactForm {
        email: "  USER@EXAMPLE.COM  ".into(),
        name: "  Alice  ".into(),
    };

    match form.sanitize() {
        Ok(sanitized) => println!("Sanitized: {:?}", sanitized),
        Err(violations) => eprintln!("Errors: {}", violations),
    }
}
```

**Key features:**

- `sanitize()` — filter then validate (convenience method)
- `validate()` — validate without filtering
- `filter()` — filter without validation
- Nested struct support with `#[validate(nested)]` and `#[filter(nested)]` (see `examples/derive_nested.rs`)
- Cross-field validation with `#[cross_validate(...)]` (see `examples/derive_cross_validate.rs`)
- `Option<T>` handling
- Custom validators and filters

See the [`walrs_fieldset_derive` README](https://github.com/elycruz/walrs/blob/main/crates/fieldset_derive/README.md) for the full proc-macro reference (annotation tables, cross-field validation, async, etc.).

### Async (`FieldsetAsync`)

Behind the `async` feature, `walrs_fieldfilter` exposes `FieldsetAsync` — an async counterpart to `Fieldset` whose `validate`, `filter`, and `sanitize` methods return futures. The derive macro generates a `FieldsetAsync` impl when both `derive` and `async` features are enabled, allowing async validators and filters per field.

See `examples/derive_async.rs` for a runnable example, and `crates/fieldset_derive/README.md` for the async annotation reference.

## Public API surface

Top-level re-exports from `walrs_fieldfilter` (see `src/lib.rs`):

- **Core**: `Field<T>`, `FieldBuilder`, `FieldValue`, `Fieldset`, `Rule`, `RuleResult`, `Condition`
- **Filtering** (re-exported from `walrs_filter`): `FilterOp`, `TryFilterOp`, `FilterError`
- **Violations** (re-exported from `walrs_validation`): `Violation`, `Violations`, `FieldsetViolations`, `ViolationType`, `ViolationMessage`, `Message`, `MessageContext`, `MessageParams`, `Attributes`, `IsEmpty`, `ValidatorResult`
- **Whole crates**: `walrs_fieldfilter::validation` (`walrs_validation`) and `walrs_fieldfilter::filter` (`walrs_filter`), so `walrs_fieldfilter` can be your only dependency
- **Convenience**: `IndexMap` (re-exported from `indexmap`, used for ordered field iteration)
- **Derive macro** (feature `derive`): `DeriveFieldset` — alias for `walrs_fieldset_derive::Fieldset`
- **Async** (feature `async`): `FieldsetAsync`, `ValidateAsync`, `ValidateRefAsync`

## Installation

### Basic (without derive macro)

```toml
[dependencies]
walrs_fieldfilter = "0.1"
```

### With derive macro

```toml
[dependencies]
walrs_fieldfilter = { version = "0.1", features = ["derive"] }
```

### With derive + async

```toml
[dependencies]
walrs_fieldfilter = { version = "0.1", features = ["derive", "async"] }
```

### Feature flags

| Feature | Enables |
|---|---|
| `derive` | `#[derive(Fieldset)]` via `walrs_fieldset_derive`, re-exported as `DeriveFieldset`. |
| `async` | `FieldsetAsync` trait and async re-exports (`ValidateAsync`, `ValidateRefAsync`). Combine with `derive` for an async-derived impl. |

## Examples

Runnable examples live in [`examples/`](./examples/). Run any of them with `cargo run -p walrs_fieldfilter --example <name> [--features ...]`.

| Example | Demonstrates | Required features |
|---|---|---|
| `field_basics` | Core `Field<T>` API: rules, filters, `sanitize`/`validate`/`filter` | _none_ |
| `filters` | `FilterOp` transformations and chaining | _none_ |
| `rule_composition` | Combining rules with `and` / `or` / `not` | _none_ |
| `json_serialization` | Serializing/deserializing `Field` and `FilterOp` via Serde | _none_ |
| `localized_messages` | Localized violation messages via `MessageContext` | _none_ |
| `derive_simple` | Basic `#[derive(Fieldset)]` on a flat struct | `derive` |
| `derive_nested` | Nested struct validation with `#[validate(nested)]` / `#[filter(nested)]` | `derive` |
| `derive_cross_validate` | Cross-field validation via `#[cross_validate(...)]` | `derive` |
| `derive_async` | `FieldsetAsync` with async validators and filters | `derive`, `async` |

Example invocations:

```sh
cargo run -p walrs_fieldfilter --example field_basics
cargo run -p walrs_fieldfilter --example derive_nested --features derive
cargo run -p walrs_fieldfilter --example derive_async --features "derive async"
```

## Architecture

This crate sits between `walrs_validation` / `walrs_filter` and `walrs_fieldset_derive`:

```
walrs_validation    → walrs_filter      → walrs_fieldfilter ← walrs_fieldset_derive
(Rule<T> enum,        (Filter trait,       (Field<T>,           (#[derive(Fieldset)])
 ValidateAsync)        FilterOp<T> enum)    Fieldset,
                                            FieldsetAsync)
```

## License

Elastic-2.0
