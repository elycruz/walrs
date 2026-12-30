//! Violations carry a code and parameters; text is rendered late (D6).

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::borrow::Cow;
use std::fmt;

/// What went wrong, independent of any wording.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ViolationCode {
  ValueMissing,
  TooShort,
  TooLong,
  PatternMismatch,
  RangeUnderflow,
  RangeOverflow,
  StepMismatch,
  NotEqual,
  NotOneOf,
  InvalidEmail,
  InvalidHostname,
  NotANumber,
  /// A `Not` rule's inner rule passed.
  NegationFailed,
  /// An `Any` rule had no alternatives.
  NoAlternatives,
  Custom,
}

/// One parameter of a violation (a limit, the actual value, ...).
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Param {
  Int(i128),
  Float(f64),
  Str(String),
  List(Vec<String>),
}

impl fmt::Display for Param {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Param::Int(n) => write!(f, "{n}"),
      Param::Float(n) => write!(f, "{n}"),
      Param::Str(s) => f.write_str(s),
      Param::List(items) => f.write_str(&items.join(", ")),
    }
  }
}

impl From<usize> for Param {
  fn from(n: usize) -> Self {
    Param::Int(n as i128)
  }
}

impl From<&str> for Param {
  fn from(s: &str) -> Self {
    Param::Str(s.to_owned())
  }
}

/// A single failed check.
#[must_use]
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
  code: ViolationCode,
  params: Vec<(&'static str, Param)>,
  message: Option<String>,
}

impl Violation {
  pub fn new(code: ViolationCode) -> Self {
    Self {
      code,
      params: Vec::new(),
      message: None,
    }
  }

  /// Adds a named parameter (builder style).
  pub fn with(mut self, name: &'static str, value: impl Into<Param>) -> Self {
    self.params.push((name, value.into()));
    self
  }

  /// Sets an explicit message, which wins over the catalogue.
  pub fn with_message(mut self, message: impl Into<String>) -> Self {
    self.message = Some(message.into());
    self
  }

  pub fn code(&self) -> ViolationCode {
    self.code
  }

  pub fn param(&self, name: &str) -> Option<&Param> {
    self.params.iter().find(|(k, _)| *k == name).map(|(_, v)| v)
  }

  pub fn params(&self) -> impl Iterator<Item = (&'static str, &Param)> {
    self.params.iter().map(|(k, v)| (*k, v))
  }

  /// The explicit message, if one was attached with `with_message`.
  pub fn explicit_message(&self) -> Option<&str> {
    self.message.as_deref()
  }

  pub(crate) fn set_message(&mut self, message: &str) {
    self.message = Some(message.to_owned());
  }
}

impl Serialize for Violation {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    struct Params<'a>(&'a [(&'static str, Param)]);
    impl Serialize for Params<'_> {
      fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (k, v) in self.0 {
          map.serialize_entry(k, v)?;
        }
        map.end()
      }
    }

    let mut map = serializer.serialize_map(Some(3))?;
    map.serialize_entry("code", &self.code)?;
    map.serialize_entry("params", &Params(&self.params))?;
    map.serialize_entry("message", &English.render(self, None))?;
    map.end()
  }
}

impl fmt::Display for Violation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&English.render(self, None))
  }
}

impl std::error::Error for Violation {}

/// Turns a violation into text for a locale.
pub trait Messages {
  fn render(&self, violation: &Violation, locale: Option<&str>) -> String;
}

/// Built-in English catalogue. An explicit message always wins.
pub struct English;

impl Messages for English {
  fn render(&self, v: &Violation, _locale: Option<&str>) -> String {
    if let Some(message) = v.explicit_message() {
      return message.to_owned();
    }
    let p = |name: &str| v.param(name).map(ToString::to_string).unwrap_or_default();
    match v.code() {
      ViolationCode::ValueMissing => "Value is required.".into(),
      ViolationCode::TooShort => format!(
        "Value length must be at least {} (got {}).",
        p("min"),
        p("actual")
      ),
      ViolationCode::TooLong => format!(
        "Value length must be at most {} (got {}).",
        p("max"),
        p("actual")
      ),
      ViolationCode::PatternMismatch => format!("Value does not match pattern {}.", p("pattern")),
      ViolationCode::RangeUnderflow => format!("Value must be at least {}.", p("min")),
      ViolationCode::RangeOverflow => format!("Value must be at most {}.", p("max")),
      ViolationCode::StepMismatch => format!("Value must be a multiple of {}.", p("step")),
      ViolationCode::NotEqual => format!("Value must equal {}.", p("expected")),
      ViolationCode::NotOneOf => format!("Value must be one of: {}.", p("allowed")),
      ViolationCode::InvalidEmail => "Invalid email address.".into(),
      ViolationCode::InvalidHostname => "Invalid hostname.".into(),
      ViolationCode::NotANumber => "Value is not a valid number.".into(),
      ViolationCode::NegationFailed => "Value must not satisfy the negated rule.".into(),
      ViolationCode::NoAlternatives => "No alternative rule is available.".into(),
      ViolationCode::Custom => "Value is invalid.".into(),
    }
  }
}

/// The violations of one value. Never empty when returned as an `Err`.
#[must_use]
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct Violations(Vec<Violation>);

impl Violations {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn push(&mut self, violation: Violation) {
    self.0.push(violation);
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn len(&self) -> usize {
    self.0.len()
  }

  pub fn iter(&self) -> std::slice::Iter<'_, Violation> {
    self.0.iter()
  }

  pub fn first(&self) -> Option<&Violation> {
    self.0.first()
  }

  pub(crate) fn iter_mut(&mut self) -> std::slice::IterMut<'_, Violation> {
    self.0.iter_mut()
  }

  pub(crate) fn append(&mut self, other: &mut Violations) {
    self.0.append(&mut other.0);
  }

  /// `Ok(())` when empty, otherwise `Err(self)`.
  pub fn into_result(self) -> Result<(), Violations> {
    if self.0.is_empty() { Ok(()) } else { Err(self) }
  }
}

impl From<Violation> for Violations {
  fn from(violation: Violation) -> Self {
    Self(vec![violation])
  }
}

impl IntoIterator for Violations {
  type Item = Violation;
  type IntoIter = std::vec::IntoIter<Violation>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.into_iter()
  }
}

impl<'a> IntoIterator for &'a Violations {
  type Item = &'a Violation;
  type IntoIter = std::slice::Iter<'a, Violation>;

  fn into_iter(self) -> Self::IntoIter {
    self.0.iter()
  }
}

impl fmt::Display for Violations {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for (i, v) in self.0.iter().enumerate() {
      if i > 0 {
        f.write_str("; ")?;
      }
      write!(f, "{v}")?;
    }
    Ok(())
  }
}

impl std::error::Error for Violations {}

// ---------------------------------------------------------------------------
// Field-level violations with structured paths
// ---------------------------------------------------------------------------

/// One step of a path into a fieldset.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PathSegment {
  Field(Cow<'static, str>),
  Index(usize),
}

/// Where a violation happened. An empty path means the form as a whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Path(Vec<PathSegment>);

impl Path {
  /// The form-level path.
  pub fn root() -> Self {
    Self::default()
  }

  pub fn field(name: impl Into<Cow<'static, str>>) -> Self {
    Self(vec![PathSegment::Field(name.into())])
  }

  pub fn is_root(&self) -> bool {
    self.0.is_empty()
  }

  pub fn segments(&self) -> &[PathSegment] {
    &self.0
  }

  /// Returns this path extended by an index (`items` -> `items[2]`).
  pub fn index(mut self, i: usize) -> Self {
    self.0.push(PathSegment::Index(i));
    self
  }

  fn prefixed(&self, prefix: &Path) -> Path {
    let mut segments = prefix.0.clone();
    segments.extend(self.0.iter().cloned());
    Path(segments)
  }
}

impl fmt::Display for Path {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for (i, segment) in self.0.iter().enumerate() {
      match segment {
        PathSegment::Field(name) if i == 0 => f.write_str(name)?,
        PathSegment::Field(name) => write!(f, ".{name}")?,
        PathSegment::Index(n) => write!(f, "[{n}]")?,
      }
    }
    Ok(())
  }
}

impl Serialize for Path {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(self)
  }
}

/// A violation together with where it happened.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FieldViolation {
  pub path: Path,
  #[serde(flatten)]
  pub violation: Violation,
}

/// All violations of a fieldset, as a flat list.
#[must_use]
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct FieldViolations(Vec<FieldViolation>);

impl FieldViolations {
  pub fn new() -> Self {
    Self::default()
  }

  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  pub fn len(&self) -> usize {
    self.0.len()
  }

  pub fn iter(&self) -> std::slice::Iter<'_, FieldViolation> {
    self.0.iter()
  }

  /// Records a single violation at `path`.
  pub fn push(&mut self, path: Path, violation: Violation) {
    self.0.push(FieldViolation { path, violation });
  }

  /// Records the outcome of validating one field. Returns `true` if it failed.
  pub fn record(&mut self, path: Path, result: Result<(), Violations>) -> bool {
    match result {
      Ok(()) => false,
      Err(violations) => {
        for violation in violations {
          self.push(path.clone(), violation);
        }
        true
      }
    }
  }

  /// Records a nested fieldset's violations under `prefix`. Nested form-level
  /// violations keep their identity: they land on `prefix` itself.
  pub fn nest(&mut self, prefix: &Path, nested: FieldViolations) {
    for fv in nested.0 {
      self.0.push(FieldViolation {
        path: fv.path.prefixed(prefix),
        violation: fv.violation,
      });
    }
  }

  /// The violations recorded at exactly `path`.
  pub fn at<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a Violation> {
    self
      .0
      .iter()
      .filter(move |fv| &fv.path == path)
      .map(|fv| &fv.violation)
  }

  pub fn into_result(self) -> Result<(), FieldViolations> {
    if self.0.is_empty() { Ok(()) } else { Err(self) }
  }
}

impl fmt::Display for FieldViolations {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for (i, fv) in self.0.iter().enumerate() {
      if i > 0 {
        f.write_str("; ")?;
      }
      if fv.path.is_root() {
        write!(f, "(form): {}", fv.violation)?;
      } else {
        write!(f, "{}: {}", fv.path, fv.violation)?;
      }
    }
    Ok(())
  }
}

impl std::error::Error for FieldViolations {}
