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
| D1 leaf-typed rule tree | `src/rules.rs`, `src/string.rs`, `src/number.rs` | `Rules<L>` with one traversal; `Rules::Rule(L)` holds a single rule; `StrRule`, `NumRule<N>` leaves; a leaf on the wrong value type does not compile |
| D2 rules are their own wire format | `src/string.rs`, `src/number.rs` | `StrRule` and `NumRule<N>` serialize and deserialize directly; a bad regex is a parse error; `bind()` attaches named rules and rejects unknown names, non-finite numbers, inverted ranges and non-positive steps |
| D3 presence on the field | `src/field.rs` | `Presence::{Required, Optional}`; rules only see present values |
| D4 one validation trait | `src/rules.rs` | `Validate::validate(&value) -> Result<(), Violation>`; implemented by leaves and by `Rules`, so a bare leaf validates without wrapping; a rule tree by itself reports its first failure |
| First or all violations | `src/rules.rs`, `src/field.rs` | `Ruleset::new(rules, stop_on_first)` fixes the choice at construction; `Ruleset::validate` and `Field::validate` return `Violations` |
| D5 async as a separate type | `src/field.rs` | `AsyncValidate`, run by `Field::validate_async` after the sync rules pass |
| D6 data-carrying violations | `src/violation.rs` | `ViolationCode` + params, `Messages` catalogue, message keys, `rendered()`, `Path` / `FieldViolations` |
| D7 filters and parsing | `src/filter.rs` | `StrFilter` (borrows when unchanged), `Parse` with a different output type |
| Browser constraints | `src/html.rs`, `src/field.rs` | `html_attributes()` for pages without JavaScript; `Field` serializes to `{name, required, rules, stop_on_first}` for pages with it |
| D8 field and fieldset | `src/field.rs`, `tests/poc.rs` | `Field`, `Validated<T>`, and a hand-written `Fieldset` with nested, indexed and form-level paths |

```rust
use walrs_validation_poc::{DEFAULT_STOP_ON_FIRST, Rules, Ruleset, StrRule, Validate};

let rules = Rules::from(StrRule::MinLength(8)).and(StrRule::MaxLength(21));
assert!(rules.validate("correct horse").is_ok());

// Every violation, or only the first: decided when the ruleset is built.
let ruleset = Ruleset::new(rules, DEFAULT_STOP_ON_FIRST);
assert!(ruleset.validate("short").is_err());
```

## First or all violations

`Rules<L>` is the tree and stays plain data. `Ruleset<L>` pairs a tree with
`stop_on_first`, so the choice is made where the rules are defined and no
call site passes a context:

- `Ruleset::new(rules, true)` reports the first violation;
  `Ruleset::new(rules, false)` reports every one, as a `Violations` list.
- `DEFAULT_STOP_ON_FIRST` is `false`. `Field::rules(..)` takes a bare rule, a
  tree or a `Ruleset`; the first two get the default.
- The option is on the wire: a `Ruleset` is `{"rules": .., "stop_on_first": ..}`
  and a `Field` carries `stop_on_first` next to `rules`, so a JavaScript
  validator can follow it.
- A field's async rules follow its ruleset's option too.
- `Rules::validate` (the `Validate` trait) always returns the first violation.

`tests/poc.rs` pins the behaviours the review found broken in
`walrs_validation`, each labelled with its finding ID.

## Messages and i18n

The crate has no i18n dependency. A violation is a code plus typed params,
and it serializes as exactly that (`{"code", "params"}`), with no English
text baked in. An app plugs in its own library by implementing `Messages`
once: `ViolationCode::as_str()` is the message id, the params are the
arguments (numbers stay numbers, so plural rules work), and the locale is an
argument to `render`. `errors.rendered(&catalogue, locale)` serializes with
the text filled in.

- `Rules::with_message("...")` sets literal text; `with_message_key("...")`
  points at an entry in the app's catalogue, so an override can be translated.
- `ViolationCode::Custom("name_taken")` gives each custom rule its own id.
- `Display` and the `English` catalogue are the fallback.

## Browser constraints

**Requirement:** the rules must be usable with the browser's Constraint
Validation API: as HTML attributes where there is no JavaScript, and as data
for a JavaScript validator that reports through `setCustomValidity` where
there is. Violation codes mirror the `ValidityState` flags, including
`TypeMismatch` and `BadInput`, so one client catalogue serves browser and
server errors.

| Check | HTML attribute | `ValidityState` flag / code |
|---|---|---|
| `Presence::Required` | `required` | `valueMissing` / `value_missing` |
| `StrRule::MinLength` | `minlength` | `tooShort` / `too_short` |
| `StrRule::MaxLength` | `maxlength` | `tooLong` / `too_long` |
| `StrRule::ExactLength` | `minlength` and `maxlength` | `tooShort`, `tooLong` / `too_short`, `too_long` |
| `StrRule::Pattern` | `pattern`, converted by `Pattern::to_html_pattern()` | `patternMismatch` / `pattern_mismatch` |
| `StrRule::NotBlank` | `pattern="[\s\S]*\S[\s\S]*"` | `patternMismatch` in the browser, `value_missing` from the server |
| `StrRule::Email` | `type="email"` | `typeMismatch` / `type_mismatch` with `type: "email"` |
| `NumRule::Min` | `min` | `rangeUnderflow` / `range_underflow` |
| `NumRule::Max` | `max` | `rangeOverflow` / `range_overflow` |
| `NumRule::Range` | `min` and `max` | `rangeUnderflow`, `rangeOverflow` |
| `NumRule::Step { min, step }` | `min` and `step` | `stepMismatch` / `step_mismatch` |
| `FromStrParse` failure | none (the browser does this for `type="number"`) | `badInput` / `bad_input` |
| `Equals`, `OneOf`, `Hostname`, named rules | none | JavaScript only |
| `Any`, `Not`, `When` | none | JavaScript only |

Decisions that follow from the requirement:

- A step counts from its `min`, so `Step` carries one and enforces it.
- A pattern searches the value. The HTML `pattern` attribute matches the
  whole value instead, so the emitter wraps the source
  (`[\s\S]*(?:source)[\s\S]*`, from `Pattern::to_html_pattern()`). In
  JavaScript, `new RegExp(source, "v").test(value)` already searches, so the
  source from the JSON is used as is.
- The regex syntax is not translated. Patterns are Rust `regex` syntax and
  browsers read them as JavaScript; the differences are listed on `Pattern`.
- Attributes are never stricter than the server. What HTML cannot express
  exactly is left out; two patterns are folded into one with a lookahead.
- `serde_json::to_string(&field)` is what JavaScript gets. It holds the whole
  rules, so a client validator does not need the attributes.

Still to do for this requirement:

- The JavaScript validator that walks the JSON rules and calls
  `setCustomValidity` is not written. Named rules would map to functions
  registered under the same name on the client.
- `TypeMismatch` is only produced for email so far; URL is not ported.
- Known differences: HTML counts length in UTF-16 units and this crate in
  characters, so they differ for emoji; JavaScript's `\s` and Rust's `trim` disagree on U+FEFF and U+0085.

## What is left out

- The derive (`#[derive(Fieldset)]`); the fieldset in the tests is written by
  hand, in the shape a derive would generate.
- Date, URL, URI and IP rules; collection-length rules and an "each item"
  combinator.
- Benchmarks, fuzz targets, and any migration of the existing crates.

## Findings from building it

**Went well**

- The traversal is about 60 lines and is the only one. String, numeric and a
  user-defined leaf all go through it.
- Making a `When` condition an ordinary rule tree removed the separate `Condition`
  type and its second evaluation path.
- Every rule tree serializes, including `with_message` and `when`, in
  `snake_case`, with defaulted option fields. Folding the spec type into
  `StrRule` left one type per value kind.
- `Step` needed no special care to be safe once it lived behind a `Number`
  trait with one method per numeric family.
- Structured paths made nested, indexed and form-level violations fall out of
  one `Vec`, with no reserved `""` key.

**Costs and rough edges**

- The first leaf in a chain needs `Rules::from(..)`; later ones take
  `impl Into<Rules<L>>`. `Rule::<str>::MinLength(3).and(Rule::MaxLength(20))` in `walrs_validation`
  becomes `Rules::from(StrRule::MinLength(3)).and(StrRule::MaxLength(20))`.
- Field types carry two parameters (`Field<str, StrRule>`); an alias per
  value kind is needed to keep signatures readable.
- A mistyped leaf name in JSON gets serde's generic
  "data did not match any variant of untagged enum Rules", because the leaf is
  an untagged variant. A hand-written `Deserialize` would be needed for a good
  message.
- `#[serde(default)]` inside the generic enum made the derive demand
  `L: Default`; it needed an explicit `serde(bound)`.
- One tree cannot mix leaf kinds. String rules that also want a
  user-defined leaf have to use `StrRule::custom` or a wrapper enum.
- A deserialized named rule has no function until `bind`. Run unbound, it
  reports `UnboundRule`, and `Not` and `When` pass that on instead of
  treating it as a failed condition; inside an `Any`, another alternative can
  still pass. "Every rule is runnable" is no longer a type-level guarantee.
- Rules on collection items are a loop in the fieldset, not a combinator.
- `Ruleset::new` takes a `Rules<L>`, not `impl Into<Rules<L>>`: with the
  blanket `From<L> for Rules<L>` the leaf type could not be inferred. A lone
  rule is `Ruleset::new(StrRule::NotBlank.into(), ..)`.
- `stop_on_first` is fixed per ruleset; one ruleset cannot report all
  violations for one caller and the first for another. There is no per-call
  context either (a clock for date rules, request state for a custom rule).

**Assessment**

The leaf split held up for the slice built here, and the type noise stayed
within what aliases and a derive can hide. The open questions before a go
decision are the derive's generated code and the "each item" combinator,
neither of which this crate exercises.
