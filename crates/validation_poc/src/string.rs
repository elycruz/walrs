//! String leaves: the plain-data spec and its compiled form (D1, D2).

use crate::rule::{Check, Context, Rule};
use crate::violation::{Param, Violation, ViolationCode};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Options
// ---------------------------------------------------------------------------

/// Options for hostname checks. Every field has a default, so config may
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

/// Options for email checks.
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
// Spec (plain data)
// ---------------------------------------------------------------------------

/// A string check as plain data: every variant serializes and deserializes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
pub enum StrCheckSpec {
  /// Not empty and not whitespace-only.
  NotBlank,
  MinLength(usize),
  MaxLength(usize),
  ExactLength(usize),
  /// A regex, compiled by [`Rule::compile`].
  Pattern(String),
  Equals(String),
  OneOf(Vec<String>),
  Email(#[serde(default)] EmailOptions),
  Hostname(#[serde(default)] HostnameOptions),
  /// A custom check, looked up by name in a [`StrRegistry`] at compile.
  Named(String),
}

/// A mistake in a rule's configuration, reported once at compile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
  InvalidPattern { pattern: String, error: String },
  UnknownCheck(String),
  InvertedRange { min: String, max: String },
  ZeroStep,
  InvalidNumber(&'static str),
}

impl fmt::Display for ConfigError {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::InvalidPattern { pattern, error } => write!(f, "invalid pattern `{pattern}`: {error}"),
      Self::UnknownCheck(name) => write!(f, "no check registered under `{name}`"),
      Self::InvertedRange { min, max } => write!(f, "range min {min} is greater than max {max}"),
      Self::ZeroStep => f.write_str("step must not be zero"),
      Self::InvalidNumber(what) => write!(f, "{what} must be a finite number"),
    }
  }
}

impl std::error::Error for ConfigError {}

/// A shared custom check on strings.
pub type DynStrCheck = Arc<dyn Check<str> + Send + Sync>;

/// Named custom string checks, for [`StrCheckSpec::Named`].
#[derive(Clone, Default)]
pub struct StrRegistry(HashMap<String, DynStrCheck>);

impl StrRegistry {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn register<F>(&mut self, name: impl Into<String>, check: F) -> &mut Self
  where
    F: Fn(&str) -> Result<(), Violation> + Send + Sync + 'static,
  {
    self.0.insert(name.into(), Arc::new(FnCheck(check)));
    self
  }
}

/// Adapts a closure to [`Check`].
pub struct FnCheck<F>(pub F);

impl<T: ?Sized, F: Fn(&T) -> Result<(), Violation>> Check<T> for FnCheck<F> {
  fn check(&self, value: &T, _cx: &Context<'_>) -> Result<(), Violation> {
    (self.0)(value)
  }
}

impl StrCheckSpec {
  pub fn compile(&self, registry: &StrRegistry) -> Result<StrCheck, ConfigError> {
    Ok(match self {
      Self::NotBlank => StrCheck::NotBlank,
      Self::MinLength(n) => StrCheck::MinLength(*n),
      Self::MaxLength(n) => StrCheck::MaxLength(*n),
      Self::ExactLength(n) => StrCheck::ExactLength(*n),
      Self::Pattern(pattern) => {
        StrCheck::Pattern(
          regex::Regex::new(pattern).map_err(|e| ConfigError::InvalidPattern {
            pattern: pattern.clone(),
            error: e.to_string(),
          })?,
        )
      }
      Self::Equals(s) => StrCheck::Equals(s.clone()),
      Self::OneOf(items) => StrCheck::OneOf(items.clone()),
      Self::Email(opts) => StrCheck::Email(opts.clone()),
      Self::Hostname(opts) => StrCheck::Hostname(opts.clone()),
      Self::Named(name) => StrCheck::Custom(
        registry
          .0
          .get(name)
          .cloned()
          .ok_or_else(|| ConfigError::UnknownCheck(name.clone()))?,
      ),
    })
  }
}

impl Rule<StrCheckSpec> {
  /// Compiles the whole tree. Config mistakes surface here, not per call.
  pub fn compile(&self, registry: &StrRegistry) -> Result<Rule<StrCheck>, ConfigError> {
    self.try_map(&mut |leaf| leaf.compile(registry))
  }
}

// ---------------------------------------------------------------------------
// Compiled form
// ---------------------------------------------------------------------------

/// A string check ready to run.
#[derive(Clone)]
pub enum StrCheck {
  NotBlank,
  MinLength(usize),
  MaxLength(usize),
  ExactLength(usize),
  Pattern(regex::Regex),
  Equals(String),
  OneOf(Vec<String>),
  Email(EmailOptions),
  Hostname(HostnameOptions),
  Custom(DynStrCheck),
}

impl StrCheck {
  /// A custom check from a closure.
  pub fn custom<F>(check: F) -> Self
  where
    F: Fn(&str) -> Result<(), Violation> + Send + Sync + 'static,
  {
    StrCheck::Custom(Arc::new(FnCheck(check)))
  }

  /// A pattern check; the regex is compiled here.
  pub fn pattern(pattern: &str) -> Result<Self, ConfigError> {
    StrCheckSpec::Pattern(pattern.to_owned()).compile(&StrRegistry::new())
  }
}

impl fmt::Debug for StrCheck {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::NotBlank => f.write_str("NotBlank"),
      Self::MinLength(n) => write!(f, "MinLength({n})"),
      Self::MaxLength(n) => write!(f, "MaxLength({n})"),
      Self::ExactLength(n) => write!(f, "ExactLength({n})"),
      Self::Pattern(re) => write!(f, "Pattern({:?})", re.as_str()),
      Self::Equals(s) => write!(f, "Equals({s:?})"),
      Self::OneOf(items) => write!(f, "OneOf({items:?})"),
      Self::Email(opts) => write!(f, "Email({opts:?})"),
      Self::Hostname(opts) => write!(f, "Hostname({opts:?})"),
      Self::Custom(_) => f.write_str("Custom(<fn>)"),
    }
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

impl Check<str> for StrCheck {
  fn check(&self, value: &str, cx: &Context<'_>) -> Result<(), Violation> {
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
      Self::Pattern(re) => {
        if re.is_match(value) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::PatternMismatch).with("pattern", re.as_str()))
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
          Err(Violation::new(ViolationCode::InvalidEmail))
        }
      }
      Self::Hostname(opts) => {
        if is_hostname(value, opts) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::InvalidHostname))
        }
      }
      Self::Custom(check) => check.check(value, cx),
    }
  }
}

// `String` fields validate through the same leaves.
impl Check<String> for StrCheck {
  fn check(&self, value: &String, cx: &Context<'_>) -> Result<(), Violation> {
    Check::<str>::check(self, value, cx)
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
