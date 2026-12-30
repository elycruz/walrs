# walrs_validation_poc

Proof of concept for a redesigned validation engine ([issue #376](https://github.com/elycruz/walrs/issues/376)).
Not published, not re-exported by the `walrs` umbrella crate, and not a
replacement for `walrs_validation` yet.

It implements design points D1–D8 from
[`md/analyses/2026-12-30-walrs-validation-crate-review.md`](../../md/analyses/2026-12-30-walrs-validation-crate-review.md)
for string and numeric values, so the ergonomics can be judged before
committing to a rewrite.

## What is in it

| Design point | Where | What it shows |
|---|---|---|
| D1 leaf-typed rule tree | `src/rule.rs`, `src/string.rs`, `src/number.rs` | `Rule<L>` with one traversal; `StrCheck`, `NumCheck<N>` leaves; a leaf on the wrong value type does not compile |
| D2 spec and compile | `src/string.rs`, `src/number.rs` | `StrCheckSpec` is plain data and round-trips; `compile()` reports bad regexes, unknown named checks, inverted ranges and zero steps |
| D3 presence on the field | `src/field.rs` | `Presence::{Required, Optional}`; rules only see present values |
| D4 one validation trait | `src/rule.rs` | `Validate::validate(&value, &Context)`; `Context` carries locale and stop-on-first |
| D5 async as a separate type | `src/field.rs` | `AsyncCheck`, run by `Field::validate_async` after the sync rule passes |
| D6 data-carrying violations | `src/violation.rs` | `ViolationCode` + params, `Messages` catalogue, `Path` / `FieldViolations` |
| D7 filters and parsing | `src/filter.rs` | `StrFilter` (borrows when unchanged), `Parse` with a different output type |
| D8 field and fieldset | `src/field.rs`, `tests/poc.rs` | `Field`, `Validated<T>`, and a hand-written `Fieldset` with nested, indexed and form-level paths |

```rust
use walrs_validation_poc::{Context, Rule, StrCheck, Validate};

let rule = Rule::from(StrCheck::MinLength(3)).and(StrCheck::MaxLength(20));
assert!(rule.validate("hello", &Context::new()).is_ok());
```

`tests/poc.rs` pins the behaviours the review found broken in
`walrs_validation`, each labelled with its finding ID.

## What is left out

- The derive (`#[derive(Fieldset)]`); the fieldset in the tests is written by
  hand, in the shape a derive would generate.
- Date, URL, URI and IP rules; collection-length rules and an "each item"
  combinator.
- `Display` on a violation always uses the English catalogue; a locale-aware
  catalogue has to be called explicitly.
- Benchmarks, fuzz targets, and any migration of the existing crates.

## Findings from building it

**Went well**

- The traversal is about 60 lines and is the only one. String, numeric and a
  user-defined leaf all go through it.
- Making a `When` condition an ordinary rule removed the separate `Condition`
  type and its second evaluation path.
- Every spec tree serializes, including `with_message` and `when`, in
  `snake_case`, with defaulted option fields.
- `Step` needed no special care to be safe once it lived behind a `Number`
  trait with one method per numeric family.
- Structured paths made nested, indexed and form-level violations fall out of
  one `Vec`, with no reserved `""` key.

**Costs and rough edges**

- The first leaf in a chain needs `Rule::from(..)`; later ones take
  `impl Into<Rule<L>>`. `Rule::<str>::MinLength(3).and(Rule::MaxLength(20))`
  becomes `Rule::from(StrCheck::MinLength(3)).and(StrCheck::MaxLength(20))`.
- Field types carry two parameters (`Field<str, StrCheck>`); an alias per
  value kind is needed to keep signatures readable.
- A mistyped leaf name in JSON gets serde's generic
  "data did not match any variant of untagged enum Rule", because the leaf is
  an untagged variant. A hand-written `Deserialize` would be needed for a good
  message.
- `#[serde(default)]` inside the generic enum made the derive demand
  `L: Default`; it needed an explicit `serde(bound)`.
- One rule cannot mix leaf kinds. A string rule that also wants a
  user-defined leaf has to use `StrCheck::Custom` or a wrapper enum.
- Rules on collection items are a loop in the fieldset, not a combinator.

**Assessment**

The leaf split held up for the slice built here, and the type noise stayed
within what aliases and a derive can hide. The open questions before a go
decision are the derive's generated code and the "each item" combinator,
neither of which this crate exercises.
