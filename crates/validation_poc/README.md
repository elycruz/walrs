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
| D4 one validation trait | `src/rules.rs` | `Validate::validate(&value) -> Result<(), Violation>` is what a rule implements: it checks one thing and reports one violation; a rule over the parts of a value also overrides `collect` to report several |
| First or all violations | `src/rules.rs`, `src/field.rs` | `Rules::validate` and `Field::validate` return a `Violations` list; a tree stops at its first violation unless it is told to `report_all()` |
| D5 async as a separate type | `src/field.rs` | `AsyncValidate`, run by `Field::validate_async` after the sync rules pass |
| D6 data-carrying violations | `src/violation.rs` | `ViolationCode` + params, `Messages` catalogue, message keys, `rendered()`, `Path` / `FieldViolations` |
| D7 filters and parsing | `src/filter.rs` | `StrFilter` (borrows when unchanged), `Parse` with a different output type |
| Browser constraints | `src/html.rs`, `src/field.rs` | `html_attributes()` for pages without JavaScript; `Field` serializes to `{name, required, rules}` for pages with it |
| D8 field and fieldset | `src/field.rs`, `tests/poc.rs` | `Field`, `Validated<T>`, and a hand-written `Fieldset` with nested, indexed and form-level paths |
| "Each item" | `src/collection.rs` | `CollectionRule<L>`: `MinLength`, `MaxLength`, `ExactLength` and `Each(Rules<L>)`, so one tree holds rules on a collection and on its items; item violations carry their index; works on anything that implements `Collection` |
| Merging trees | `src/rules.rs` | `a.merge(b)` joins two trees as if their rules had been written in one list |
| Extension points | `tests/userland.rs` | an app's own rule, multi-violation rule, collection, number type, catalogue, parser and derive field, each through one trait |
| The derive | `../validation_poc_derive`, `tests/derive.rs` | `#[derive(Fieldset)]` generates the fields, `filter` and `validate`; the same form as the hand-written one gives the same output |

```rust
use walrs_validation_poc::{Rules, StrRule, Validate};

// A single rule reports one violation.
assert!(StrRule::MinLength(8).validate("short").is_err());

// Rules report a list. They stop at the first violation...
let rules = Rules::from(StrRule::MinLength(8)).and(StrRule::pattern("[0-9]")?);
assert_eq!(rules.validate("short").unwrap_err().len(), 1);
// ...unless told otherwise, where the rules are defined.
let rules = rules.report_all();
assert_eq!(rules.validate("short").unwrap_err().len(), 2);
```

## First or all violations

A single rule (`StrRule`, `NumRule`, a user's own) returns one `Violation`.
`Rules<L>` returns a `Violations` list, and so does `Field`. The result has
one shape whether it holds one violation or several, so a client has one
code path.

- **Rules stop at the first violation by default.** Nothing after it runs.
  This is what most interfaces show: the browser's Constraint Validation API
  holds one message per control. A fieldset still reports every failing
  field, one violation each.
- `rules.report_all()` wraps the tree in `Rules::ReportAll`, which reports
  every violation: for a password checklist, or an API client that wants
  them all. No call site passes a flag or a context.
- It is a node like `Not` or `WithMessage`: it is on the wire
  (`{"type": "report_all", "config": ..}`), so a JavaScript validator can
  follow it, and it can wrap one part of a tree.
- A field's async rules stop at their first failure unless its rules report
  all.
- **`report_all` reaches every depth.** It passes through `All`, `Any`,
  `When` and `WithMessage`, into a collection's items through
  `CollectionRule::Each`, into collections nested inside those, and into a
  user's own rule through `Validate::collect`. `Not` and a `When` condition
  only ever need a yes or no, so they still stop early.
- `rules.passes(&value)` is the yes/no form.

## Merging rule trees

`a.merge(b)` gives one tree that requires both, as if their rules had been
written in one list: a shared base plus what one form adds.

```rust
let name = Rules::from(StrRule::NotBlank).and(StrRule::MaxLength(50));
let handle = name.clone().merge(StrRule::pattern("^[a-z0-9_]+$")?);
```

- `and` keeps its argument as one item; `merge` flattens `All` on both
  sides, so the result is `All[not_blank, max_length, pattern]`.
- A tree that is not an `All` (an `Any`, a `When`, a single rule) is merged
  as one item.
- If either tree reports all, the merged tree does, over all its rules.
- Both trees have the same leaf type; rules of different kinds meet through
  `CollectionRule::Each`, not `merge`.

## Extension points

An application adds its own types through these traits; `tests/userland.rs`
does each one from outside the crate.

| To add | Implement | Notes |
|---|---|---|
| A rule | `Validate<T>` | `validate` returns one violation; that is the whole impl |
| A rule that reports several violations | `Validate<T>`, overriding `collect` | `collect(value, report_all, out)` pushes them and passes `report_all` on; `validate` is `first_violation(self, value)` |
| An async rule | `AsyncValidate<T>` | run by `Field::validate_async` |
| A collection type | `Collection` | `len` and `items`; `CollectionRule` then works on it |
| A number type | `Number` | `NumRule` then works on it, HTML attributes included |
| A value type in a derived fieldset | `Validatable` | names the type's rule type; the field then takes `rules = <expr>` |
| HTML attributes for a rule | `ToHtmlAttributes` | |
| A message catalogue | `Messages`, or the `Templates` wrapper | |
| A parser | `Parse<In>` | |
| A form | `Fieldset`, by hand or derived | |

`StrRule::custom` and `FnRule` cover a one-off rule without a new type.

Stopping early saves the work of the rules that do not run. It does not
save much memory: a passing value allocates nothing either way, and a
failing one allocates for its violation's params whether or not it is put
in a list. This is read off the code; there are no benchmarks yet.

`tests/poc.rs` pins the behaviours the review found broken in
`walrs_validation`, each labelled with its finding ID.

## Messages and i18n

The crate has no i18n dependency. A violation is a code plus typed params,
and it serializes as exactly that (`{"code", "params"}`), with no English
text baked in. `errors.rendered(&catalogue, locale)` serializes with the text
filled in.

An app with `%{name}` templates in locale files, which is what rust-i18n
loads, writes no `Messages` impl. `Templates` wraps a lookup function: it is
handed the message id (`ViolationCode::as_str()`, or the message key) and the
locale, and the params fill the placeholders. This is the whole adapter for
an app that calls `rust_i18n::i18n!("locales")` and keeps its entries under
`validation.<code>.message`, as ecms-rs does:

```rust
let messages = Templates(|id: &str, locale: Option<&str>| {
  let key = format!("validation.{id}.message");
  let locale = locale.map_or_else(|| rust_i18n::locale().to_string(), str::to_owned);
  let text = rust_i18n::t!(&key, locale = &locale);
  (text != key).then(|| text.into_owned()) // rust-i18n returns the key when it has no entry
});
```

That closure was run against rust-i18n 3 outside this workspace; the crate
does not depend on it, and `tests/poc.rs` uses a stand-in lookup of the same
shape. An id with no entry falls back to the `English` catalogue. A library
that wants typed arguments (Fluent, plural rules) implements `Messages`
directly: the params stay numbers there.

The locale entries are the app's, keyed by this crate's codes and param
names. ecms-rs's current `locales/en.yaml` already uses the same codes
(`too_short`, `range_underflow`, ...), but its placeholders differ:
`%{len}` is `%{actual}` here, `%{in_pattern}` is `%{pattern}`,
`%{rhs_value}` is `%{expected}`, and a violation does not carry the rejected
`%{value}`.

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
| `NumRule::Step { base, step }` | `step`, when the browser's base matches | `stepMismatch` / `step_mismatch` |
| `FromStrParse` failure | none (the browser does this for `type="number"`) | `badInput` / `bad_input` |
| `Equals`, `OneOf`, `Hostname`, named rules | none | JavaScript only |
| `Any`, `Not`, `When` | none | JavaScript only |

Decisions that follow from the requirement:

- `Step { base, step }` is alignment only; a lower bound is `Min` or `Range`,
  stated once. The browser counts steps from the `min` attribute, or from
  zero without one, so `step` is emitted only when that base lands on the
  same values as the rule's (`Min(10)` with `Step { base: 0, step: 5 }`
  does; `Min(5)` with `Step { base: 0, step: 2 }` does not). A `value`
  attribute also moves the browser's base when there is no `min`; the page
  has to keep that default on the step.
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

## The derive

```rust
#[derive(Fieldset)]
#[fieldset(check = passwords_match)]
struct Signup {
  #[field(filter(trim, lowercase), rules(email))]
  email: String,
  #[field(rules(min_length = 8))]
  password: String,
  password_confirm: String,
  #[field(filter(trim), rules(min_length = 2, max_length = 20))]
  nickname: Option<String>,
  #[field(rules(each(pattern = "^[a-z]+$")))]
  tags: Vec<String>,
  #[field(nested)]
  address: Address,
}
```

The attributes are documented on the `Fieldset` derive in `src/lib.rs`. For
each `#[field]` the macro generates `Signup::email_field()`, a
`&'static Field<str, StrRule>` built once, so `html_attributes()` and the
field's JSON come from the definition the server validates with.
`rules(..)` is checked at compile time against the field's type;
`rules = <expr>` takes any rule or tree, for `Any`, `When`,
custom rules and messages.

## What is left out

- In the derive: async rules, `Option` / `Vec` of a nested fieldset, and
  parsing (`Parse`). The `rules(..)` shorthand covers strings, numbers and
  `Vec`; any other type takes `rules = <expr>`.
- Date, URL, URI and IP rules.
- `bind()` does not reach the rules inside `CollectionRule::Each`; an unbound
  named rule there reports `UnboundRule` when it runs. Collections have no
  HTML attributes, and there is no `Unique` rule (it would require every
  item type to be comparable).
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
- "Each item" fitted as a leaf, not a new combinator: `CollectionRule::Each` holds a
  `Rules<L>`, so it nests (`Vec<Vec<u8>>`), serializes, and sits under `Not`
  and `When` like any other rule. The traversal changed by one line.
- The derive's output is the hand-written fieldset: the same form gives the
  same violations, word for word. A user never writes `Field<str, StrRule>`;
  a rule on the wrong kind of field and a pattern that does not compile are
  compile errors that name the rules the field does take.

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
- One tree cannot mix leaf kinds at one level. String rules that also want
  a user-defined leaf have to use `StrRule::custom` or a wrapper enum; a
  collection and its items mix through `CollectionRule::Each`.
- A deserialized named rule has no function until `bind`. Run unbound, it
  reports `UnboundRule`, and `Not` and `When` pass that on instead of
  treating it as a failed condition; inside an `Any`, another alternative can
  still pass. "Every rule is runnable" is no longer a type-level guarantee.
- "Each item" needed two engine changes. A `Violation` now carries a path
  relative to the value, which a field prefixes with its name. `Validate`
  gained a provided `collect` method so that a leaf can report several
  violations.
- `validate` and `collect` are one trait, not two. A separate `Collect`
  trait with a blanket impl for every `Validate` is rejected by the compiler
  (`Validate<T>` is generic, so another crate could implement it for
  `CollectionRule`, and the two impls would overlap). The price is that a
  multi-violation rule writes a one-line `validate` as well, and forgetting
  to override `collect` there recurses.
- Collection length reuses `too_short` / `too_long`, and now the names
  `MinLength` / `MaxLength` too, so a catalogue cannot word "at least 2
  items" differently from "at least 2 characters" without looking at the
  field.
- The derive recognizes `String`, the number types, `Vec` and `Option` by
  name for its `rules(..)` shorthand. Any other type, a type alias or
  another collection included, goes through `Validatable` and takes
  `rules = <expr>`.
- The derive has its own list of rule names next to the leaf enums; a new
  rule is added in two places. `rules = <expr>` is the way around it.
- The derive is about 420 lines for this slice, against about 2,850 in
  `walrs_fieldset_derive`, which also covers async, cross-field attributes
  and more rules; the two are not like for like.
- A single rule and a tree no longer share a trait: `Validate` is for single
  rules, and `Rules::validate` is an inherent method with a different
  return type. Generic code cannot take "a rule or a tree", and a tree
  cannot be another tree's leaf.
- Whether to report all is fixed in the tree; the same rules cannot report
  all violations for one caller and the first for another without building
  two trees. There is no per-call context either (a clock for date rules,
  request state for a custom rule).
- In the derive, `report_all = false` on a field undoes the fieldset's
  `report_all = true`, but cannot undo a `report_all()` written inside
  `rules = <expr>`.

**Assessment: go / no-go on #376**

The derive and the "each item" rule were the two pieces most likely to
change the verdict. Both are now built and tested, and neither turned up a
blocker:

- The derive generates the same code a person would write against this
  engine, and hides the two-parameter field types.
- "Each item" is an ordinary leaf. It cost a path on `Violation` and one
  provided method on `Validate`, not a second traversal.
- An application's own rules, collections, numbers and value types plug in
  through one trait each, and the derive builds fields for them.

That supports a **go** on the leaf split. What this crate still does not
show, and a rewrite would have to settle early:

- async rules in the derive;
- the JavaScript validator for the JSON rules;
- date, URL and IP leaves, which are ports and not new design.
