//! String leaves (D1, D2). One type, `StrConstraint`, is both the wire format and
//! the thing that runs.

use crate::constraints::{Constraint, Constraints};
use crate::violation::{Param, Violation, ViolationCode};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// Options for hostname constraints. Every field has a default, so config may
/// give any subset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostnameOptions {
  /// Allow multi-label DNS names such as `example.com`.
  pub allow_dns: bool,
  /// Allow IPv4 / IPv6 addresses.
  pub allow_ip: bool,
  /// Allow single-label names such as `localhost`.
  pub allow_local: bool,
  /// IP inputs must be publicly routable (IPv4 and IPv6).
  pub require_public_ip: bool,
}

impl Default for HostnameOptions {
  fn default() -> Self {
    Self {
      allow_dns: true,
      allow_ip: true,
      allow_local: false,
      require_public_ip: false,
    }
  }
}

/// Options for email constraints.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EmailOptions {
  pub allow_dns: bool,
  pub allow_local: bool,
  pub max_local_part_length: usize,
}

impl Default for EmailOptions {
  fn default() -> Self {
    Self {
      allow_dns: true,
      allow_local: false,
      max_local_part_length: 64,
    }
  }
}

// ---------------------------------------------------------------------------
// Configuration errors, patterns and named constraints
// ---------------------------------------------------------------------------

/// A mistake in a constraint tree's configuration, reported by `Pattern::new` or `bind`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
  InvalidPattern { pattern: String, error: String },
  UnknownConstraint(String),
  InvertedRange { min: String, max: String },
  NonPositiveStep,
  InvalidNumber(&'static str),
}

impl fmt::Display for ConfigError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::InvalidPattern { pattern, error } => write!(f, "invalid pattern `{pattern}`: {error}"),
      Self::UnknownConstraint(name) => write!(f, "no constraint registered under `{name}`"),
      Self::InvertedRange { min, max } => write!(f, "range min {min} is greater than max {max}"),
      Self::NonPositiveStep => f.write_str("step must be greater than zero"),
      Self::InvalidNumber(what) => write!(f, "{what} must be a finite number"),
    }
  }
}

impl std::error::Error for ConfigError {}

/// A regex that must match somewhere in the value; anchor it with `^` and
/// `$` to match the whole value. Serializes as its source; deserializing
/// compiles it, so a bad regex is a parse error.
///
/// # Using a pattern in HTML or JavaScript
///
/// - The HTML `pattern` attribute matches the whole value, so the source
///   cannot be copied into it. Use [`Pattern::to_html_pattern`].
/// - In JavaScript, `new RegExp(source, "v").test(value)` searches the way
///   this type does, so the source can be used as is.
/// - Either way the source is Rust `regex` syntax. Browsers read it as
///   JavaScript: the common core (classes, groups, quantifiers, anchors,
///   alternation) is the same, but `(?P<name>..)`, `(?x)` and other inline
///   flags, `\z`, `\A`, and POSIX classes such as `[[:alpha:]]` are not
///   JavaScript, and `\d`, `\w` and `\s` are Unicode-aware here and ASCII
///   there. Nothing in this crate translates or verifies that.
#[derive(Clone)]
pub struct Pattern {
  source: String,
  regex: regex::Regex,
}

impl Pattern {
  pub fn new(source: &str) -> Result<Self, ConfigError> {
    let regex = regex::Regex::new(source).map_err(|e| ConfigError::InvalidPattern {
      pattern: source.to_owned(),
      error: e.to_string(),
    })?;
    Ok(Self {
      source: source.to_owned(),
      regex,
    })
  }

  /// The pattern as written.
  pub fn as_str(&self) -> &str {
    &self.source
  }

  /// The value for an HTML `pattern` attribute with the same meaning: the
  /// source wrapped so that it may match anywhere in the value. The regex
  /// syntax itself is not translated; see the type's docs.
  pub fn to_html_pattern(&self) -> String {
    format!(r"[\s\S]*(?:{})[\s\S]*", self.source)
  }

  pub fn is_match(&self, value: &str) -> bool {
    self.regex.is_match(value)
  }
}

impl PartialEq for Pattern {
  fn eq(&self, other: &Self) -> bool {
    self.source == other.source
  }
}

impl fmt::Debug for Pattern {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "Pattern({:?})", self.source)
  }
}

impl Serialize for Pattern {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&self.source)
  }
}

impl<'de> Deserialize<'de> for Pattern {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let source = String::deserialize(deserializer)?;
    Pattern::new(&source).map_err(serde::de::Error::custom)
  }
}

/// A shared custom constraint on strings.
pub type DynStrConstraint = Arc<dyn Constraint<str> + Send + Sync>;

/// A custom constraint, identified by name. Serializes as the name. A
/// deserialized one has no function until [`Constraints::bind`] attaches it; run
/// before that, it reports [`ViolationCode::UnboundConstraint`].
#[derive(Clone)]
pub struct Named {
  name: String,
  constraint: Option<DynStrConstraint>,
}

impl Named {
  pub fn name(&self) -> &str {
    &self.name
  }

  pub fn is_bound(&self) -> bool {
    self.constraint.is_some()
  }
}

impl PartialEq for Named {
  fn eq(&self, other: &Self) -> bool {
    self.name == other.name
  }
}

impl fmt::Debug for Named {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let state = if self.is_bound() { "bound" } else { "unbound" };
    write!(f, "Named({:?}, {state})", self.name)
  }
}

impl Serialize for Named {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&self.name)
  }
}

impl<'de> Deserialize<'de> for Named {
  fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    Ok(Self {
      name: String::deserialize(deserializer)?,
      constraint: None,
    })
  }
}

/// Named custom string constraints, for [`Constraints::bind`].
#[derive(Clone, Default)]
pub struct StrRegistry(HashMap<String, DynStrConstraint>);

impl StrRegistry {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn register<F>(&mut self, name: impl Into<String>, constraint: F) -> &mut Self
  where
    F: Fn(&str) -> Result<(), Violation> + Send + Sync + 'static,
  {
    self
      .0
      .insert(name.into(), Arc::new(FnConstraint(constraint)));
    self
  }
}

/// Adapts a closure to [`Constraint`].
pub struct FnConstraint<F>(pub F);

impl<T: ?Sized, F: Fn(&T) -> Result<(), Violation>> Constraint<T> for FnConstraint<F> {
  fn validate(&self, value: &T) -> Result<(), Violation> {
    (self.0)(value)
  }
}

// ---------------------------------------------------------------------------
// The leaf
// ---------------------------------------------------------------------------

/// A string constraint. Every variant serializes and deserializes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
pub enum StrConstraint {
  /// Not empty and not whitespace-only.
  NotBlank,
  /// Lengths are in characters.
  MinLength(usize),
  MaxLength(usize),
  ExactLength(usize),
  Pattern(Pattern),
  Equals(String),
  OneOf(Vec<String>),
  Email(#[serde(default)] EmailOptions),
  Hostname(#[serde(default)] HostnameOptions),
  /// A custom constraint, by name.
  Named(Named),
}

impl StrConstraint {
  /// A pattern constraint; the regex is compiled here.
  pub fn pattern(source: &str) -> Result<Self, ConfigError> {
    Pattern::new(source).map(StrConstraint::Pattern)
  }

  /// A custom constraint from a closure. The name is what gets serialized.
  pub fn custom<F>(name: impl Into<String>, constraint: F) -> Self
  where
    F: Fn(&str) -> Result<(), Violation> + Send + Sync + 'static,
  {
    StrConstraint::Named(Named {
      name: name.into(),
      constraint: Some(Arc::new(FnConstraint(constraint))),
    })
  }

  /// A custom constraint by name only, to be attached by [`Constraints::bind`].
  pub fn named(name: impl Into<String>) -> Self {
    StrConstraint::Named(Named {
      name: name.into(),
      constraint: None,
    })
  }

  fn bind(&self, registry: &StrRegistry) -> Result<Self, ConfigError> {
    match self {
      StrConstraint::Named(named) if !named.is_bound() => {
        let constraint = registry
          .0
          .get(&named.name)
          .cloned()
          .ok_or_else(|| ConfigError::UnknownConstraint(named.name.clone()))?;
        Ok(StrConstraint::Named(Named {
          name: named.name.clone(),
          constraint: Some(constraint),
        }))
      }
      other => Ok(other.clone()),
    }
  }
}

impl Constraints<StrConstraint> {
  /// Attaches registry functions to named constraints that have none. An unknown
  /// name is an error here, not at validation time.
  pub fn bind(&self, registry: &StrRegistry) -> Result<Self, ConfigError> {
    self.try_map(&mut |leaf| leaf.bind(registry))
  }
}

fn too_short(min: usize, actual: usize) -> Violation {
  Violation::new(ViolationCode::TooShort)
    .with("min", min)
    .with("actual", actual)
}

fn too_long(max: usize, actual: usize) -> Violation {
  Violation::new(ViolationCode::TooLong)
    .with("max", max)
    .with("actual", actual)
}

impl Constraint<str> for StrConstraint {
  fn validate(&self, value: &str) -> Result<(), Violation> {
    match self {
      Self::NotBlank => {
        if value.trim().is_empty() {
          Err(Violation::new(ViolationCode::ValueMissing))
        } else {
          Ok(())
        }
      }
      Self::MinLength(min) => {
        let actual = value.chars().count();
        if actual < *min {
          Err(too_short(*min, actual))
        } else {
          Ok(())
        }
      }
      Self::MaxLength(max) => {
        if value.len() <= *max {
          return Ok(()); // chars <= bytes
        }
        let actual = value.chars().count();
        if actual > *max {
          Err(too_long(*max, actual))
        } else {
          Ok(())
        }
      }
      Self::ExactLength(expected) => {
        let actual = value.chars().count();
        match actual.cmp(expected) {
          std::cmp::Ordering::Less => Err(too_short(*expected, actual)),
          std::cmp::Ordering::Greater => Err(too_long(*expected, actual)),
          std::cmp::Ordering::Equal => Ok(()),
        }
      }
      Self::Pattern(pattern) => {
        if pattern.is_match(value) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::PatternMismatch).with("pattern", pattern.as_str()))
        }
      }
      Self::Equals(expected) => {
        if value == expected {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::NotEqual).with("expected", expected.as_str()))
        }
      }
      Self::OneOf(allowed) => {
        if allowed.iter().any(|a| a == value) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::NotOneOf).with("allowed", Param::List(allowed.clone())))
        }
      }
      Self::Email(opts) => {
        if is_email(value, opts) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::TypeMismatch).with("type", "email"))
        }
      }
      Self::Hostname(opts) => {
        if is_hostname(value, opts) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::InvalidHostname))
        }
      }
      Self::Named(named) => match &named.constraint {
        Some(constraint) => constraint.validate(value),
        None => {
          Err(Violation::new(ViolationCode::UnboundConstraint).with("name", named.name.as_str()))
        }
      },
    }
  }
}

// `String` fields validate through the same leaves.
impl Constraint<String> for StrConstraint {
  fn validate(&self, value: &String) -> Result<(), Violation> {
    Constraint::<str>::validate(self, value)
  }
}

// ---------------------------------------------------------------------------
// Hostname / email logic (ported, with the review's fixes)
// ---------------------------------------------------------------------------

fn is_dns_label(label: &str) -> bool {
  let bytes = label.as_bytes();
  !bytes.is_empty()
    && bytes.len() <= 63
    && bytes[0].is_ascii_alphanumeric()
    && bytes[bytes.len() - 1].is_ascii_alphanumeric()
    && bytes
      .iter()
      .all(|b| b.is_ascii_alphanumeric() || *b == b'-')
}

fn is_reserved_v4(addr: Ipv4Addr) -> bool {
  let [a, b, c, _] = addr.octets();
  a == 0
    || a == 10
    || (a == 100 && (b & 0xC0) == 64)
    || a == 127
    || (a == 169 && b == 254)
    || (a == 172 && (b & 0xF0) == 16)
    || (a == 192 && b == 0 && (c == 0 || c == 2))
    || (a == 192 && b == 168)
    || (a == 198 && (b & 0xFE) == 18)
    || (a == 198 && b == 51 && c == 100)
    || (a == 203 && b == 0 && c == 113)
    || a >= 224
}

fn is_reserved_v6(addr: Ipv6Addr) -> bool {
  if let Some(v4) = addr.to_ipv4_mapped() {
    return is_reserved_v4(v4);
  }
  let seg = addr.segments();
  addr.is_unspecified()
    || addr.is_loopback()
    || addr.is_multicast()
    || (seg[0] & 0xFFC0) == 0xFE80 // link-local fe80::/10
    || (seg[0] & 0xFE00) == 0xFC00 // unique local fc00::/7
    || (seg[0] == 0x2001 && seg[1] == 0x0DB8) // documentation 2001:db8::/32
    || seg[..6].iter().all(|s| *s == 0) // IPv4-compatible ::a.b.c.d
}

fn is_hostname(value: &str, opts: &HostnameOptions) -> bool {
  if let Ok(v4) = value.parse::<Ipv4Addr>() {
    return opts.allow_ip && !(opts.require_public_ip && is_reserved_v4(v4));
  }
  if let Ok(v6) = value.parse::<Ipv6Addr>() {
    return opts.allow_ip && !(opts.require_public_ip && is_reserved_v6(v6));
  }

  let name = value.strip_suffix('.').unwrap_or(value);
  if name.is_empty() || name.len() > 253 {
    return false;
  }

  let mut labels = 0usize;
  let mut last = "";
  for label in name.split('.') {
    if !is_dns_label(label) {
      return false;
    }
    labels += 1;
    last = label;
  }

  if labels == 1 {
    return opts.allow_local;
  }
  // The last label must not be all digits (that would be a malformed IP).
  // Punycode labels such as `xn--p1ai` are accepted.
  opts.allow_dns && !last.bytes().all(|b| b.is_ascii_digit())
}

fn is_email(value: &str, opts: &EmailOptions) -> bool {
  let Some((local, domain)) = value.rsplit_once('@') else {
    return false;
  };
  let local_ok = !local.is_empty()
    && local.len() <= opts.max_local_part_length
    && !local.starts_with('.')
    && !local.ends_with('.')
    && !local.contains("..")
    && local
      .bytes()
      .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{|}~-.".contains(&b));

  local_ok
    && is_hostname(
      domain,
      &HostnameOptions {
        allow_dns: opts.allow_dns,
        allow_ip: false,
        allow_local: opts.allow_local,
        require_public_ip: false,
      },
    )
}
