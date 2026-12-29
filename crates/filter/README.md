# walrs_filter

Filter/transformation structs for input filtering.

This crate provides reusable filter implementations that can transform input values. Filters are typically used in form processing pipelines to sanitize, normalize, or transform user input before, or after, validation.

It is the underlying filter layer consumed by [`walrs_fieldfilter`](https://github.com/elycruz/walrs/blob/main/crates/fieldfilter/README.md) (via the `validation` feature, enabled by default), which ties filtering and validation together at the field/struct level.

## Public API surface

Top-level re-exports from `walrs_filter` (see `src/lib.rs`):

- **Traits**: [`Filter<T>`](#the-filter-trait), [`TryFilter<T>`](#the-tryfilter-trait)
- **Filter structs**: `SlugFilter`, `StripTagsFilter`, `XmlEntitiesFilter`
- **Slug helpers**: `to_slug`, `to_pretty_slug`
- **Composable enums**: [`FilterOp<T>`](#filterop-enum) (infallible) and [`TryFilterOp<T>`](#tryfilterop-enum-fallible-filters) (fallible)
- **Errors**: [`FilterError`](#filtererror) — convertible to `Violation` / `Violations` when the `validation` feature is enabled

`FilterOp<T>` implements `Filter<T>` for `T = String` and the supported numeric types
(`i32`, `i64`, `u32`, `u64`, `usize`, `f32`, `f64`). `TryFilterOp<String>` implements `TryFilter<String>`.

## Available Filters

- **`SlugFilter`** - Converts strings to URL-friendly slugs.
- **`StripTagsFilter`** - Removes/sanitizes HTML tags using [Ammonia](https://docs.rs/ammonia).
- **`XmlEntitiesFilter`** - Encodes special characters as XML entities. Existing named, decimal, and hex entity references are preserved, so repeated application does not double-encode.

## FilterOp Enum

The `FilterOp<T>` enum provides a composable, serializable way to define filter operations for config-driven form processing. It delegates to the filter structs above.

Available operations:
- `Trim` - Remove leading/trailing whitespace
- `Uppercase` / `Lowercase` - Case transformation
- `StripTags` - Remove HTML tags
- `HtmlEntities` - Encode XML/HTML entities
- `Slug { max_length }` - URL-safe slug generation
- `Truncate { max_length }` - Clip string to at most `max_length` characters
- `Replace { from, to }` - Replace all occurrences of a substring
- `Digits` - Keep ASCII digits only
- `Alnum { allow_whitespace }` - Keep Unicode alphanumerics (optionally whitespace)
- `Alpha { allow_whitespace }` - Keep Unicode letters (optionally whitespace)
- `StripNewlines` - Remove `\r` and `\n`
- `NormalizeWhitespace` - Collapse runs of whitespace to a single space and trim
- `AllowChars { set }` - Keep only characters that appear in `set`
- `DenyChars { set }` - Drop characters that appear in `set`
- `UrlEncode { encode_unreserved }` - Percent-encode. With `encode_unreserved: false` (RFC 3986), keeps `-._~` unencoded; with `true`, matches the stricter `NON_ALPHANUMERIC` set
- `Clamp { min, max }` - Numeric clamping
- `Chain(ops)` - Sequential filter chain
- `Custom(fn)` - Runtime filter function (not serializable — see [Serde notes](#serde-notes))

```rust
use walrs_filter::FilterOp;
use std::borrow::Cow;

fn main() {
    let op = FilterOp::<String>::Chain(vec![
        FilterOp::Trim,
        FilterOp::Lowercase,
    ]);
    // apply_ref returns Cow — zero-copy when input is unchanged
    assert_eq!(op.apply_ref("  HELLO  "), "hello");

    // The same pipeline, built with the `then` combinator
    assert_eq!(op, FilterOp::Trim.then(FilterOp::Lowercase));

    // No-op case — returns Cow::Borrowed, no allocation
    let trim = FilterOp::<String>::Trim;
    let result = trim.apply_ref("already_trimmed");
    assert!(matches!(result, Cow::Borrowed(_)));

    // apply accepts an owned String (delegates to apply_ref)
    assert_eq!(op.apply("  HELLO  ".to_string()), "hello");

    // Truncate string to max 10 characters
    let truncate = FilterOp::<String>::Truncate { max_length: 10 };
    assert_eq!(truncate.apply("Hello World!".to_string()), "Hello Worl");

    // Replace substrings
    let replace = FilterOp::<String>::Replace {
        from: "foo".to_string(),
        to: "bar".to_string(),
    };
    assert_eq!(replace.apply("foo baz foo".to_string()), "bar baz bar");
}
```

### `apply_ref` vs `apply`

For `FilterOp<String>`:

- **`apply_ref(&self, value: &str) -> Cow<'_, str>`** — preferred when you already have a `&str`.
  Returns `Cow::Borrowed` for no-ops (zero allocation) and `Cow::Owned` when the value is transformed.
- **`apply(&self, value: String) -> String`** — convenience wrapper that delegates to `apply_ref`.

For `FilterOp<T>` where `T: Copy` (numeric types), only `apply(value: T) -> T` is available.

### FilterOp vs concrete filter structs

| Use case | Recommendation |
|----------|----------------|
| Config-driven pipeline (load from JSON/YAML) | `FilterOp<String>` |
| Static pipeline in code | Either — `FilterOp::Chain(...)` is ergonomic |
| Polymorphic dispatch via trait objects (`Box<dyn Filter<T>>`) | Concrete structs (`SlugFilter`, etc.) or `FilterOp<T>` itself where it implements `Filter<T>` |
| Numeric clamping | `FilterOp::Clamp { min, max }` |
| Custom runtime logic | `FilterOp::Custom(Arc::new(fn))` (not serializable) |

### Serde notes

`FilterOp` serializes with `#[serde(tag = "type", content = "config")]` (adjacent tagging):

```json
{"type":"Trim"}
{"type":"Slug","config":{"max_length":50}}
{"type":"Truncate","config":{"max_length":20}}
{"type":"Replace","config":{"from":"foo","to":"bar"}}
{"type":"Chain","config":[{"type":"Trim"},{"type":"Lowercase"}]}
```

**`Custom` cannot be serialized.** Attempting to serialize a `FilterOp::Custom` (or a `Chain`
that contains one) returns an error. If your pipeline must survive a round-trip, avoid `Custom`
or inject custom logic after deserialization.

## Serialization Guide

`FilterOp` is designed for config-driven pipelines — define your filter chain in JSON/YAML and
load it at runtime:

```rust
use walrs_filter::FilterOp;

fn main() {
    // Define a filter chain as JSON
    let json = r#"{"type":"Chain","config":[
        {"type":"Trim"},
        {"type":"Lowercase"},
        {"type":"Slug","config":{"max_length":50}}
    ]}"#;

    // Deserialize at runtime
    let filter: FilterOp<String> = serde_json::from_str(json).unwrap();

    // Apply to input
    let result = filter.apply("  Hello World!  ".to_string());
    assert_eq!(result, "hello-world");
}
```

Supported JSON variant types: `Trim`, `Lowercase`, `Uppercase`, `StripTags`, `HtmlEntities`,
`Slug` (with `max_length`), `Truncate` (with `max_length`), `Replace` (with `from`/`to`),
`Digits`, `Alnum` (with `allow_whitespace`), `Alpha` (with `allow_whitespace`),
`StripNewlines`, `NormalizeWhitespace`, `AllowChars` (with `set`), `DenyChars` (with `set`),
`UrlEncode` (with `encode_unreserved`), `Clamp` (with `min`/`max`), `Chain` (with array of ops).

## TryFilterOp Enum (Fallible Filters)

The `TryFilterOp<T>` enum is the fallible counterpart to `FilterOp<T>`. Use it for
filters that can legitimately fail (e.g., base64 decode, JSON parse, URL decode).
Errors are represented as [`FilterError`](#filtererror), which integrates with the
validation error pipeline.

Available variants:
- `Infallible(FilterOp<T>)` - Wraps an infallible filter, lifting it into the fallible pipeline
- `Chain(Vec<TryFilterOp<T>>)` - Sequential filter chain that short-circuits on the first error
- `ToBool` - Parse `"1"`/`"0"`/`"true"`/`"false"`/`"yes"`/`"no"`/`"on"`/`"off"` (case-insensitive).
  Normalises to canonical `"true"`/`"false"`.
- `ToInt` - Parse a decimal `i64`. Canonicalises on `String`.
- `ToFloat` - Parse an `f64`. Canonicalises on `String`.
- `UrlDecode` - Percent-decode, validating as UTF-8 (errors on invalid byte sequences).
- `TryCustom(Arc<dyn Fn(T) -> Result<T, FilterError>>)` - Custom fallible filter function (not serializable)

```rust
use walrs_filter::{TryFilterOp, FilterOp, FilterError};
use std::sync::Arc;

fn main() {
    // Lift an infallible filter into the fallible pipeline
    let trim: TryFilterOp<String> = TryFilterOp::Infallible(FilterOp::Trim);
    assert_eq!(trim.try_apply("  hello  ".to_string()).unwrap(), "hello");

    // From trait also works
    let lowercase: TryFilterOp<String> = FilterOp::Lowercase.into();
    assert_eq!(lowercase.try_apply("HELLO".to_string()).unwrap(), "hello");

    // Custom fallible filter
    let parse_hex: TryFilterOp<String> = TryFilterOp::TryCustom(Arc::new(|s: String| {
        if s.chars().all(|c| c.is_ascii_hexdigit()) {
            Ok(s.to_uppercase())
        } else {
            Err(FilterError::new("invalid hex string").with_name("HexNormalize"))
        }
    }));
    assert_eq!(parse_hex.try_apply("abcdef".to_string()).unwrap(), "ABCDEF");
    assert!(parse_hex.try_apply("xyz".to_string()).is_err());

    // Chain: trim → validate → lowercase (short-circuits on error)
    let pipeline: TryFilterOp<String> = TryFilterOp::Chain(vec![
        TryFilterOp::Infallible(FilterOp::Trim),
        TryFilterOp::TryCustom(Arc::new(|s: String| {
            if s.is_empty() {
                Err(FilterError::new("value must not be empty after trimming"))
            } else {
                Ok(s)
            }
        })),
        TryFilterOp::Infallible(FilterOp::Lowercase),
    ]);
    assert_eq!(pipeline.try_apply("  HELLO  ".to_string()).unwrap(), "hello");
    assert!(pipeline.try_apply("   ".to_string()).is_err());

    // Combinators: `TryFilterOp::then` accepts fallible or infallible filters;
    // `FilterOp::try_then` continues an infallible filter with a fallible one.
    let to_int = FilterOp::<String>::Trim.try_then(TryFilterOp::ToInt);
    assert_eq!(to_int.try_apply("  042  ".to_string()).unwrap(), "42");
    let decoded = TryFilterOp::<String>::UrlDecode.then(FilterOp::Trim);
    assert_eq!(decoded.try_apply("%20a%20".to_string()).unwrap(), "a");
}
```

**`TryCustom` cannot be serialized.** Attempting to serialize a `TryFilterOp::TryCustom` (or a
`Chain` that contains one) returns an error. If your pipeline must survive a round-trip, avoid
`TryCustom` or inject custom logic after deserialization.

When the `validation` feature is enabled (default), `FilterError` can be
converted to `Violation`/`Violations` for integration with the validation
error pipeline.

## FilterError

`FilterError` represents a failure during a fallible filter transformation.
It carries a human-readable message and an optional filter name for context.

```rust
use walrs_filter::FilterError;

fn main() {
    let err = FilterError::new("invalid base64 input")
        .with_name("Base64Decode");

    assert_eq!(err.message(), "invalid base64 input");
    assert_eq!(err.filter_name(), Some("Base64Decode"));
    assert_eq!(err.to_string(), "Filter 'Base64Decode' failed: invalid base64 input");
}
```

With the `validation` feature enabled, `FilterError` converts to `Violation`
(using `ViolationType::CustomError`) and `Violations` via `From` impls,
allowing seamless integration with the validation error pipeline.

## The Filter Trait

All filter structs implement the `Filter<T>` trait:

```rust
pub trait Filter<T> {
    type Output;
    fn filter(&self, value: T) -> Self::Output;
}
```

`FilterOp<T>` also implements `Filter<T>` — you can use it anywhere a `Filter<String>`
or `Filter<i32>` etc. is expected:

```rust
use walrs_filter::{Filter, FilterOp};

let filter: Box<dyn Filter<String, Output = String>> = Box::new(FilterOp::Trim);
assert_eq!(filter.filter("  hello  ".to_string()), "hello");
```

## The TryFilter Trait

The `TryFilter<T>` trait is the fallible counterpart to [`Filter<T>`](#the-filter-trait):

```rust
pub trait TryFilter<T> {
    type Output;
    fn try_filter(&self, value: T) -> Result<Self::Output, FilterError>;
}
```

`TryFilterOp<T>` implements `TryFilter<T>` for `String`:

```rust
use walrs_filter::{TryFilter, TryFilterOp, FilterOp, FilterError};

let filter: TryFilterOp<String> = TryFilterOp::Infallible(FilterOp::Trim);
assert_eq!(filter.try_filter("  hello  ".to_string()).unwrap(), "hello");
```

## Usage

Add to your `Cargo.toml`:

```toml
[dependencies]
walrs_filter = "0.1"
```

## Example

```rust
use walrs_filter::{Filter, SlugFilter, StripTagsFilter};
use std::borrow::Cow;

fn main () {
    // Create a slug from a title
    let slug_filter = SlugFilter::new(200, false);
    let slug = slug_filter.filter(Cow::Borrowed("Hello World!"));
    assert_eq!(slug, "hello-world");

    // Strip HTML tags
    let strip_filter = StripTagsFilter::new();
    let clean = strip_filter.filter(Cow::Borrowed("<script>alert('xss')</script>Hello"));
    assert_eq!(clean, "Hello");
}
```

## Feature flags

| Feature | Default | Enables |
|---|:---:|---|
| `validation` | yes | Pulls in `walrs_validation` and exposes `FilterError` → `Violation`/`Violations` conversions for integration with the validation error pipeline. |
| `fn_traits` | no | Implements nightly `Fn`/`FnMut`/`FnOnce` on `StripTagsFilter` and `XmlEntitiesFilter`, allowing them to be called as closures. **Requires a nightly compiler.** |
| `nightly` | no | Catch-all umbrella for nightly-only features; currently re-enables `fn_traits` (the underlying gate). **Requires a nightly compiler.** |

Because of these two features, `--all-features` only builds on nightly.

Disable defaults to drop the `walrs_validation` dependency and use just the core
filter types:

```toml
[dependencies]
walrs_filter = { version = "0.1", default-features = false }
```

## Examples

Runnable examples live in [`examples/`](./examples/). Run any of them with
`cargo run -p walrs_filter --example <name>`.

| Example | Demonstrates | Required features |
|---|---|---|
| `basic_filters` | Direct `Filter` trait usage with `SlugFilter`, `StripTagsFilter`, `XmlEntitiesFilter` | _none_ |
| `filter_chain` | Composing concrete filter structs into a custom processing pipeline | _none_ |
| `filter_op_usage` | All `FilterOp<T>` variants, numeric clamping, JSON serde round-trips | _none_ |
| `try_filters` | Fallible pipelines with `TryFilterOp`, custom fallible filters, `FilterError` | _none_ |

```bash
cargo run -p walrs_filter --example basic_filters
cargo run -p walrs_filter --example filter_chain
cargo run -p walrs_filter --example filter_op_usage
cargo run -p walrs_filter --example try_filters
```

## Running Benchmarks

Benchmarks are available to measure filter performance:

```bash
# Run all benchmarks
cargo bench -p walrs_filter

# Run specific benchmark group
cargo bench -p walrs_filter -- SlugFilter
cargo bench -p walrs_filter -- StripTagsFilter
cargo bench -p walrs_filter -- XmlEntitiesFilter
cargo bench -p walrs_filter -- FilterOp_Chain
cargo bench -p walrs_filter -- FilterOp_Clamp
cargo bench -p walrs_filter -- TryFilterOp
```

Benchmark groups include:
- **SlugFilter** - Tests slug generation with various input sizes
- **StripTagsFilter** - Tests HTML sanitization with different HTML complexity
- **XmlEntitiesFilter** - Tests XML entity encoding
- **FilterComparison** - Compares performance across all filters
- **FilterOp_noop_vs_mutation** - Zero-copy noop vs mutating apply_ref for all string variants
- **FilterOp_Chain** - Composition overhead for 1, 3, and 5-filter chains
- **FilterOp_Clamp** - Numeric clamping performance (i32, f64, in-range and out-of-range)
- **TryFilterOp** - Fallible pipeline overhead (Infallible wrapping, Chain, TryCustom)

## License

Elastic-2.0

