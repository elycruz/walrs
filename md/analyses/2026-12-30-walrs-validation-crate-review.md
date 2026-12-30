# `walrs_validation` crate review — 2026-12-30

Review of `crates/validation` on `main` at `c1a3db3`, covering correctness,
implementation approach, performance, flexibility, ease of use and idiom.

This file is the complete record of findings. Each finding has an ID and the
GitHub issue that tracks it; the issues carry the scope and proposed fixes.

## How findings were checked

- **Ran**: confirmed by a scratch program that depended on the crate by path
  (features `async` + `chrono`, and separately `async` + `jiff`), on
  `rustc 1.103.0-nightly (69d1f356e 2026-12-27)`. Outputs are quoted below.
- **Read**: established by reading the code only.

The existing test suite, benches and fuzz targets were not run as part of the
review.

## Summary

The core idea (rules as data: `Rule<T>` with `All` / `Any` / `Not` / `When`
composition) is sound. The problems are:

1. Rules that crash, return wrong answers, or silently skip checks (epic #349).
2. A rule-tree traversal that is hand-copied per value type and per mode; the
   copies have drifted and caused two of the bugs (epic #350).
3. Public API and wire-format choices that become breaking after the first
   publish (epic #351).

Suggested order: #352, #353, #355, #356 before any crates.io release; the
breaking API/format items (#369–#372, #353) before 0.1.0; #365 as the
highest-leverage structural change.

## Issue map

| Epic | Issue | Findings |
|------|-------|----------|
| #349 correctness | #352 `Step` panic and float remainder | C1, C2 |
| | #353 serialization failures | C3, C4 |
| | #354 `MessageParams` never filled | C5 |
| | #355 sync passes `CustomAsync` | C6 |
| | #356 sync date validation ignores `When` | C7 |
| | #357 `ExactLength` reports `TooShort` | C8 |
| | #358 punycode TLDs rejected | C9 |
| | #359 `require_public_ipv4` and IPv6 | C10 |
| | #360 `Condition::evaluate` and `Matches` | C11 |
| | #361 `Uri` accepts almost anything | B1 |
| | #362 date backends, `DateRange` docs | B2, B3, B4, B5, P5 |
| | #363 semantics to decide | B6, B7, B8, B9 |
| | #364 `Attributes::to_html` | B10, A12 |
| #350 structure / perf | #365 single traversal | S1, S2, S3 |
| | #366 dead length validation | S4 |
| | #367 impl coverage gaps | S5 |
| | #368 performance | P1, P2, P3, P4 |
| #351 API / wire format | #369 `Violation` / `Violations` access | A1, A2, A3 |
| | #370 `non_exhaustive`, derives | A4, A5 |
| | #371 constructors, `CompiledPattern` | A6, A7, A8 |
| | #372 serde wire format | A9, C4b |
| | #373 small cleanups | A10, A11, A13 |

Existing issues cross-linked: #323, #328, #338, #340, #344, #346.

---

## C — Correctness

### C1. `Step` panics on integer overflow (ran) — #352

`src/traits.rs:73-91`. `self % divisor` overflows for `MIN % -1`.

```
Rule::<i32>::Step(-1).validate(i32::MIN)
-> panicked at src/traits.rs:89:1: attempt to calculate the remainder with overflow
```

No fuzz target covers `Step`.

### C2. `Step` rejects valid float multiples (ran) — #352

`src/traits.rs:93-111`. `(self % divisor).abs() < EPSILON`.

```
0.3 % 0.1 -> rejected      1.0 % 0.1 -> rejected      1e9 % 0.1 -> rejected
0.7 % 0.1 -> rejected      2.5 % 0.5 -> accepted
```

### C3. `WithMessage` makes a tree unserializable (ran) — #353

`src/rule.rs:417` (`#[serde(skip)]`).

```
to_string(&Rule::<str>::MinLength(3).with_message("x"))
-> Err("the enum variant Rule::WithMessage cannot be serialized")
```

Same error when the `WithMessage` is nested inside `All`.

### C4. `Condition` value variants cannot be serialized (ran) — #353

`src/rule.rs:155-156` (internally tagged).

```
when(Condition::Equals(5))            -> Err("cannot serialize tagged newtype variant Condition::Equals containing an integer")
when(Condition::Equals("a".into()))   -> Err("... containing a string")
when(Condition::Matches(..))          -> Err("... Condition::Matches containing a string")
when(Condition::IsNotEmpty)           -> Ok
```

### C4b. Option structs have no `#[serde(default)]` (ran) — #372

`src/options.rs`.

```
{"type":"email","config":{"allow_ip":true}} -> Err("missing field `allow_dns`")
```

Unknown fields are ignored: `{"type":"minlength","config":3,"oops":1}` -> `Ok`.

### C5. Message providers get an empty `MessageParams` (ran) — #354

`src/message.rs:320-327`, `392-430`. Nothing in `src/rule_impls/` builds a
`MessageParams`.

```
MinLength(3).with_message_provider(|ctx| format!("name={:?} min_length={:?}", ..))
-> message: name="" min_length=None
```

Also: a `with_message` around `All` rewrites every inner violation to the same
text (`validate_ref_all` returns N violations with identical messages).

### C6. Sync validation silently passes `CustomAsync` (ran) — #355

`CustomAsync(_) => Ok(())` in `rule_impls/string.rs:495`, `scalar.rs:117`,
`steppable.rs:112`, `length.rs:88`, `date_chrono.rs:297`, `559`, and the
`date_jiff.rs` copies.

```
custom_async(always Err).validate_ref("x")        -> Ok(())
custom_async(always Err).not().validate_ref("x")  -> Err(negation failed)
```

Not documented in the README.

### C7. Sync date validation ignores `When` (read) — #356

`rule_impls/date_chrono.rs:232-313`, `490-574`; `date_jiff.rs:233`, `490`.
No `Rule::When` arm; falls into `_ => Ok(())`. The async functions handle it
(`date_chrono.rs:403`, `664`; `date_jiff.rs:403`, `664`).

### C8. `ExactLength` reports `TooShort` for a too-long value (ran) — #357

`src/violation.rs:80-88`.

```
ExactLength(5).validate_ref("hello!!")
-> Violation(TooShort, "Value length must be exactly 5 (got 7).")
```

Message formats are also inconsistent (`";  Received {}."` vs `"(got {})."`).

### C9. Punycode TLDs rejected (ran) — #358

`rule_impls/string.rs:247-251`.

```
hostname example.xn--p1ai       -> rejected
hostname xn--e1afmkfd.xn--p1ai  -> rejected
email    a@example.xn--p1ai     -> rejected
```

Other observed email behaviour (limits, not bugs): quoted local parts and
Unicode domains rejected; trailing newline and leading space rejected; no
254-character total-length check.

### C10. `require_public_ipv4` ignores IPv6 (ran) — #359

`rule_impls/string.rs:201-207`.

```
127.0.0.1 -> rejected    ::1 -> accepted    ::ffff:127.0.0.1 -> accepted
8.8.8.8   -> accepted    fe80::1 -> accepted
```

### C11. `Condition::evaluate` returns `false` for `Matches` (ran) — #360

`src/rule.rs:256-259`.

```
Condition::<str>::Matches("^a").evaluate("abc")     -> false
Condition::<str>::Matches("^a").evaluate_str("abc") -> true
```

---

## B — Behaviour

### B1. `Uri` validation is close to a no-op by default (ran) — #361

`rule_impls/string.rs:13-49`. Base URL parsed per call (`:38-39`).

```
"not a uri <>" -> ok    "ht!tp://x" -> ok    "://" -> ok    "\0" -> ok
"http://[bad"  -> rejected
```

`Url`: `"http:foo"` and `"HTTP://x"` accepted; `"http://"`, `"http://a b"`
rejected.

### B2. Date behaviour depends on the backend (ran) — #362

```
Date { Rfc2822, allow_time: false } on "Mon, 23 Feb 2026 18:00:00 +0000"
  chrono -> accepted      jiff -> rejected
```

When both features are on, chrono wins (`rule_impls/string.rs:345-355`).

### B3. ISO 8601 is lenient in some ways and strict in others (ran) — #362

Both backends: `"2026-2-3"` and `" 2026-02-03"` accepted. With
`allow_time: true`: `...T18:00:00Z`, `...T18:00:00.123`, `...T18:00` rejected.

### B4. `DateRangeOptions` docs contradict the code (ran) — #362

Docs (`src/options.rs:385-387`): an unparseable bound is skipped. Code
(`date_chrono.rs:121-130`, `183-192`):

```
DateRange { min: "garbage" } on "2026-01-01"
-> Violation(CustomError, "Invalid min date bound: 'garbage' cannot be parsed in the configured format.")
```

### B5. `Date` without a date feature fails at runtime (read) — #362

`rule_impls/string.rs:357-382`.

### B6. Inapplicable rules pass silently (ran / read) — #363

`Rule::<str>::Min("m")` on `"a"` -> `Ok` (ran). Each impl passes the variants
it does not handle (`string.rs:509`, `scalar.rs:134-145`,
`steppable.rs:126-136`).

### B7. Empty `Any` passes (ran) — #363

`Rule::<str>::Any(vec![]).validate_ref("x")` -> `Ok(())`. Fail-slow `Any`
returns every branch's violations; fail-fast returns the last only.

### B8. Inverted `Range` is accepted (ran) — #363

`Range { min: 10, max: 0 }.validate(5)` -> `RangeUnderflow`; never passes.

### B9. `requires_value` misses `When` and `Any` (ran) — #363

`src/rule.rs:614-621`. `Required.when(..)` -> `false`; `Any([Required])` ->
`false`.

### B10. `Attributes::to_html` rewrites invalid names (ran) — #364

`src/attributes.rs:166-172`.

```
insert("on click","x"); insert("","y"); insert("data-x","a\"b")
-> onclick="x" ="y" data-x="a&quot;b"
```

`maxlength` from `ToAttributesList` is a Unicode scalar count; browsers count
UTF-16 code units.

---

## S — Structure

### S1. The traversal is hand-copied (read) — #365

`All` / `Any` / `Not` / `When` / `WithMessage` handling is written out for
str, scalar, steppable, length, and two date types per backend, in up to four
modes (fail-fast, collect-all, async of each). Only the fail-slow async form
shares code (`collect_violations_async!` in `rule_impls/mod.rs`). C6 and C7
are drift between copies.

### S2. `scalar.rs` and `steppable.rs` are near-identical (read) — #365

They differ only in the `Step` arm.

### S3. `date_chrono.rs` and `date_jiff.rs` are largely the same file (read) — #365

About 180 of the first 747 lines differ.

### S4. `rule_impls/length.rs` is dead code (read) — #366

All entry points are `pub(crate)`, unused, `#[allow(dead_code)]`. `When`
ignores its condition and `else_rule` (`:69-81`); `Custom` is skipped
(`:82-86`). `Rule<Vec<T>>` etc. have no `Validate*` impl. Other dead helpers:
`string.rs:527-547`, `scalar.rs:167-184`, `steppable.rs:152-167` (the last
returns `value_missing` for `None` unconditionally).

### S5. Impl coverage is uneven (read) — #367

- Date types: no `ValidateRefAll`, `ValidateRefAllAsync`, `LocalizedRule`.
- Strings: no `ValidateRefAll<String>`, no `Option<&str>` impls, no
  `LocalizedRule` impls for `String` / `Option<String>`.
- No `ValidateRefAll<Option<T>>` for any `T`.
- `LocalizedRule` lacks `Debug` / `Clone` / `Copy`.

---

## P — Performance

### P1. Async boxes a future per node, sync leaves included (read) — #368

`validate_*_async_inner` in each `rule_impls` file; the fail-slow macro routes
leaves through it as well.

### P2. String length recounted per rule (read) — #368

`chars().count()` once per `MinLength` / `MaxLength` / `ExactLength`
(`rule_impls/string.rs:403-426`).

### P3. Small allocations (read) — #368

`validate_hostname` label `Vec` (`string.rs:221`); `Violations` `Display`
(`violation.rs:364-369`); temporary `Violations` per `Any` / `WithMessage`
node in fail-slow mode; `escape_html_attr_value` allocates per character
(tracked in #364).

### P4. Unbounded recursion (ran) — #368

A 200,000-deep `Not` chain overflowed a 2 MB thread stack during
`validate_ref`. `serde_json` caps input depth at 128, so this needs a
programmatically built tree or another deserializer.

### P5. Date bounds parsed on every validation (read) — #362

`date_chrono.rs:107-220`; up to two attempts per bound.

Measured sizes: `size_of::<Rule<str>>() == 80`, `Rule<i32> == 80`,
`Violation == 32`.

---

## A — API and idiom

### A1. `Violation` / `Violations` expose three access paths (read) — #369

Public tuple fields, accessors, and `Deref` / `DerefMut` to `String` /
`Vec<Violation>` (`src/violation.rs:25`, `220-232`, `242-256`).

### A2. `Violations::push` and `to_string_vec` (read) — #369

`push` returns `&mut Self`, shadowing `Vec::push`; inherent `len` / `is_empty`
/ `iter` duplicate `Deref`. `to_string_vec(self)` should be `into_`. An empty
`Violations` can be an `Err`.

### A3. `Violations::source()` returns its own first element (read) — #369

`src/violation.rs:371-376`.

### A4. `ViolationType` lacks `Eq`, `Hash`, `Serialize`, `#[non_exhaustive]` (read) — #370

`src/violation.rs:8-21`. `Serialize` itself is in #340.

### A5. `Rule` is exhaustive and `async` adds a variant (read) — #370

Feature unification can break a downstream exhaustive `match`. `Condition`,
`DateFormat` and the option structs are likewise closed.

### A6. `Rule::custom` / `custom_async` take a pre-built `Arc` (read) — #371

`src/rule.rs:740`, `766`; `with_message_provider` takes `impl Fn`. Its
positional `locale: Option<&str>` is `None` at almost every call site.

### A7. `CompiledPattern(pub regex::Regex)` (read) — #371

`src/rule.rs:69`.

### A8. `custom_async` doc example is `ignore`d and wrong (read) — #371

`src/rule.rs:748-763`: `value.clone()` on a `&str`.

### A9. Serde names are run-together lowercase (ran) — #372

```
{"type":"minlength","config":1}   {"type":"oneof","config":["a"]}
{"type":"when","config":{"condition":{"type":"isnotempty"},"then_rule":{..},"else_rule":null}}
{"type":"date","config":{"format":{"type":"iso8601"},"allow_time":false}}
```

`DateFormat` uses `snake_case`; `Rule` and `Condition` use `lowercase`.

### A10. Trait bounds heavier than needed (read) — #373

`ScalarValue: Default + Serialize` (`src/traits.rs:52`); `SteppableValue: Add
+ Sub + Mul + Div` (`:65`); redundant `+ Clone` in `steppable.rs`; doc refers
to a nonexistent `NumberValue`.

### A11. `RuleResult` and `ValidatorResult` are the same type (read) — #373

`src/rule.rs:136`, `src/traits.rs:6`.

### A12. `Attributes` is an HTML type in a validation crate (read) — #364

### A13. Stray docs and leftovers (read) — #373

- Misplaced doc comment at `rule_impls/string.rs:621`.
- `Message::resolve_or` / `Default for Message` still implement the empty
  `Static` sentinel that #229 replaced; `Message` docs still describe it.
- `Validate` docs say "`Copy` types" though `Validate<Option<String>>` exists.
- `IsEmpty for &str` next to `IsEmpty for str`; hand-written `IsEmpty for
  Vec<T>` beside the macro.
- `into_result` logic repeated in `validate_*_all`.
- Mid-module `use` at `src/rule.rs:1057`.
- `From<FieldsetViolations> for Result<(), FieldsetViolations>` reads worse
  than an `into_result()` method.

---

## Probe outputs not tied to a finding

- `Ip` default options: `"[1.2.3.4]"` accepted (bracketed IPv4 with
  `allow_literal`); `"[::1"` and `"é]"` rejected. No panic on malformed
  brackets.
- Hostname: `exa_mple.com` rejected; `EXAMPLE.COM.` accepted.

---

# Addendum — design alternatives for Rule / Filter / Field / Fieldset

Recorded after the review, in answer to two questions: how would these parts
be built from scratch, and what changes if the cost of a rewrite is ignored.

**Basis.** `walrs_validation` was read in full. `walrs_filter`,
`walrs_fieldfilter` and `walrs_fieldset_derive` were only skimmed (public
types, traits and method lists), so points D7 and D8 are the least grounded.
Nothing here was prototyped or compiled.

## D — Design points

The central idea is kept: rules and filters as data, composed with
`All` / `Any` / `Not` / `When`, with a derive on top. The layering changes.

### D1. Separate the combinator tree from the leaf constraints

Today `Rule<T>` is one enum where every variant exists for every `T`. Make the
tree generic over a leaf type, with one leaf enum per value kind and one trait
a value kind implements:

```rust
enum Rule<L> {
  Leaf(L),
  All(Vec<Rule<L>>),
  Any(Vec<Rule<L>>),
  Not(Box<Rule<L>>),
  When { condition: Condition<L>, then_rule: Box<Rule<L>>, else_rule: Option<Box<Rule<L>>> },
  WithMessage { rule: Box<Rule<L>>, message: MessageKey },
}

enum StrCheck { MinLength(usize), MaxLength(usize), Pattern(CompiledPattern), Email(EmailOptions), /* .. */ }
enum NumCheck<N> { Min(N), Max(N), Range { min: N, max: N }, Step(N) }
enum LenCheck { Min(usize), Max(usize), Exact(usize) }

trait Check<T: ?Sized> {
  fn check(&self, value: &T) -> Result<(), Violation>;
}
```

The walk is written once; `Rule::<i32>::Email` no longer compiles; a user type
only needs a `Check` impl.

### D2. A plain-data spec that compiles into a validator

The serializable form holds only data and derives `Serialize` / `Deserialize`
/ `Eq` with no skipped variants. A `compile()` step produces the runtime form:
regex compiled, date bounds parsed, named custom checks resolved from a
registry, "contains async" computed.

```rust
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
enum StrCheckSpec {
  MinLength(usize),
  Pattern(String),      // not yet compiled
  DateRange { min: Option<String>, max: Option<String>, format: DateFormat },
  Named(String),        // custom check, looked up in a registry
}

impl Rule<StrCheckSpec> {
  fn compile(&self, registry: &Registry) -> Result<Rule<StrCheck>, ConfigError>;
}
```

Config mistakes (bad regex, inverted range, unparseable bound, unknown name)
surface once, as a config error, not as a user-facing violation per call.

### D3. Presence belongs to the field, not the rule

`Required` is a no-op on scalars and needs the `requires_value` tree
inspection for `Option`. Make required / optional a property of the field and
run rules only on present values.

### D4. One validation trait with a context argument

Replace `Validate` / `ValidateRef` / `ValidateRefAll`, their async forms and
`LocalizedRule` with one method. Locale and stop-on-first travel in a context;
the result is always a collection.

```rust
struct Context<'a> { locale: Option<&'a str>, stop_on_first: bool }

trait Validate<T: ?Sized> {
  fn validate(&self, value: &T, cx: &Context<'_>) -> Result<(), Violations>;
}

impl<T: ?Sized, L: Check<T>> Validate<T> for Rule<L> { /* written once */ }
```

### D5. Async checks are a separate type

Async checks live at the field or fieldset level and run after sync rules
pass. No sync method accepts one, so it cannot be skipped by calling the wrong
method.

```rust
trait AsyncCheck<T: ?Sized + Sync>: Send + Sync {
  fn check<'a>(&'a self, value: &'a T) -> BoxFuture<'a, Result<(), Violation>>;
}
```

### D6. Violations carry data; messages render late

```rust
#[non_exhaustive]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize)]
enum ViolationCode { ValueMissing, TooShort, TooLong, RangeUnderflow, /* .. */ }

#[derive(Clone, PartialEq, Serialize)]
struct Violation {
  code: ViolationCode,
  params: Params,           // e.g. { min: 3, actual: 1 }
  message: Option<String>,  // only set by an explicit `with_message`
}

trait Messages {
  fn render(&self, v: &Violation, locale: Option<&str>) -> String;
}

enum PathSegment { Field(&'static str), Index(usize) }
struct FieldViolation { path: Vec<PathSegment>, violation: Violation } // empty path = form-level
```

Built-in messages become localizable through the catalogue, and clients can
render from the serialized code and params.

### D7. Filters: same leaf split; fallible filters may change type

`FilterOp<T>` has the same "string variants on every `T`" shape as `Rule`.
Fallible filters become parsing (`String` to `i64`), which `TryFilter::Output`
already allows but `TryFilterOp<T>` does not use.

```rust
enum StrFilter { Trim, Lowercase, Slug { max_length: Option<usize> }, /* .. */ }
enum NumFilter<N> { Clamp { min: N, max: N } }

trait Parse<In> {
  type Out;
  fn parse(&self, value: In) -> Result<Self::Out, Violation>;
}
```

### D8. `Field` and the derive share one engine

`Field` is the spec from D2 plus name, presence and filters. The derive
generates static compiled fields once, and the result is marked as validated.

```rust
struct Field<F, L> { name: &'static str, presence: Presence, filters: Vec<F>, rule: Option<Rule<L>> }

struct Validated<T>(T);

trait Fieldset: Sized {
  fn sanitize(self, cx: &Context<'_>) -> Result<Validated<Self>, Vec<FieldViolation>>;
}

fn create_user(form: Validated<SignupForm>) { /* handler requires validated input */ }
```

## How this differs from the current plan

| Area | Current code / open issues | Difference |
|------|----------------------------|------------|
| Traversal duplication | #365 adds a leaf trait under the existing enum | Same direction; the type-level split (D1) also removes the inapplicable-rule question in #363 |
| Serialization | #353 and #372 patch tagging and skipped variants | D2 removes the "some trees fail at runtime" class |
| Sync vs async | #355 picks between an error and documentation | D5: separate type, nothing to pick |
| Messages and locale | #354 fills `MessageParams`; #346 threads locale to providers only | D6 localizes built-in messages too, which #346 lists as out of scope |
| Trait surface | #367 fills the impl table | D4 makes the table one row |
| Violations | #369, #370, #340–#342 | Compatible; add params and structured paths before `Serialize` fixes the shape |
| Userland types | #344 is a spike on unsealing `FieldValue` | Falls out of the `Check` trait (D1) |
| Rule construction cost | Not tracked; #346's notes say the derive builds each rule inside every `validate()` call | D8: compile once into statics. The per-call cost was not verified in this review |

## Recommendation A — incremental (rewrite cost matters)

Do not rewrite. The open issues already move toward D1 and D6. Decide the
parts that are breaking and only cheap before 0.1.0:

- violation shape: code plus params, late rendering (D6);
- trait signature: the context-taking form (D4);
- presence: moving `Required` off the rule (D3);
- whether async stays a `Rule` variant (D5).

The compile step (D2) and `Validated<T>` (D8) can be added later without
breaking anyone. The type-level leaf split (D1) is the largest change and the
one to weigh hardest against simply landing #365.

## Recommendation B — full redesign (rewrite cost ignored)

Do all of D1–D8 as one coordinated breaking change before anything is
published.

**Order**

1. Violations (D6). Everything else returns them.
2. Leaf-typed rule tree with one walker (D1). With cost removed this is
   clearly better than #365 on the existing enum.
3. Spec and compile step (D2).
4. Context-taking trait, presence on the field, async as a separate type
   (D4, D3, D5).
5. Filters on the same pattern (D7).
6. `Field` and the derive on the shared engine, with the validated marker (D8).

**Effect on the open issues**

- Dissolved by the design: #353, #355, #356, #360, #363, #365, #366, #367,
  #370, and most of #369 and #372.
- Still needed as written (leaf-logic bugs a rewrite would carry over): #352,
  #358, #359, #361, #362, #364.
- Become simpler: #354, #346, #344.

**Kept from today**

- Rules and filters as data, with `All` / `Any` / `Not` / `When`.
- Existing leaf logic for email, hostname, IP and dates, with its tests and
  fuzz targets, ported rather than rewritten.
- `IndexMap` ordering and the derive's attribute syntax.

**Risks that are not about cost**

- Type-parameter noise: users see a rule over string checks instead of a rule
  over `str`. Aliases and the derive hide most of it; hand-written code gets
  wordier.
- Mixed-kind rules: a collection of strings wanting a length on the collection
  and a pattern on each item needs an explicit "each item" combinator. That is
  new design, not a port.
- A registry for named custom checks adds a lookup that can fail at compile
  and a second place to define behaviour.
- D7 and D8 rest on a skim of three crates; read them fully before committing.

**De-risking**

Spike steps 1 and 2 on a branch and port only the string rules. If the
user-facing code for a typical form reads as well as today, continue. If the
type noise is bad, fall back to #365 on the existing enum and keep D6, D2 and
D4, which do not depend on the leaf split.
