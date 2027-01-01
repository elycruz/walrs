//! Violations carry a code and parameters; text is rendered late (D6).

use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use std::borrow::Cow;
use std::fmt;

/// What went wrong, independent of any wording.
///
/// The first nine mirror the flags of the browser's `ValidityState`, so a
/// client can use one catalogue for browser and server errors.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViolationCode {
  ValueMissing,
  /// The value is not of the expected kind; the `type` param says which
  /// (`"email"`).
  TypeMismatch,
  /// The raw input could not be converted at all (`"forty"` for a number).
  BadInput,
  TooShort,
  TooLong,
  PatternMismatch,
  RangeUnderflow,
  RangeOverflow,
  StepMismatch,
  NotEqual,
  NotOneOf,
  InvalidHostname,
  /// A NaN where a number was needed.
  NotANumber,
  /// The rules inside a `Not` passed.
  NegationFailed,
  /// An `Any` had no alternatives.
  NoAlternatives,
  /// A named rule was run before `bind` attached its function.
  UnboundRule,
  /// A custom rule failed; the key identifies which one.
  Custom(&'static str),
}

impl ViolationCode {
  /// A stable key for catalogues and the wire: `"too_short"`, ... For
  /// `Custom`, the key it carries.
  pub fn as_str(&self) -> &'static str {
    match self {
      Self::ValueMissing => "value_missing",
      Self::TypeMismatch => "type_mismatch",
      Self::BadInput => "bad_input",
      Self::TooShort => "too_short",
      Self::TooLong => "too_long",
      Self::PatternMismatch => "pattern_mismatch",
      Self::RangeUnderflow => "range_underflow",
      Self::RangeOverflow => "range_overflow",
      Self::StepMismatch => "step_mismatch",
      Self::NotEqual => "not_equal",
      Self::NotOneOf => "not_one_of",
      Self::InvalidHostname => "invalid_hostname",
      Self::NotANumber => "not_a_number",
      Self::NegationFailed => "negation_failed",
      Self::NoAlternatives => "no_alternatives",
      Self::UnboundRule => "unbound_rule",
      Self::Custom(key) => key,
    }
  }
}

impl Serialize for ViolationCode {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(self.as_str())
  }
}

/// A replacement for a violation's catalogue text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageOverride {
  /// Literal text, used as is.
  Text(String),
  /// A key into the app's own catalogue, so the override can be translated.
  Key(String),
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

/// A single failed rule.
#[must_use]
#[derive(Clone, Debug, PartialEq)]
pub struct Violation {
  code: ViolationCode,
  params: Vec<(&'static str, Param)>,
  message: Option<MessageOverride>,
  path: Path,
}

impl Violation {
  pub fn new(code: ViolationCode) -> Self {
    Self {
      code,
      params: Vec::new(),
      message: None,
      path: Path::root(),
    }
  }

  /// Places this violation at item `i` of the value being validated. A rule
  /// over a collection uses it to say which item failed.
  pub fn at_index(mut self, i: usize) -> Self {
    self.path.0.insert(0, PathSegment::Index(i));
    self
  }

  /// Where inside the validated value this happened; the root for a rule
  /// about the value as a whole.
  pub fn path(&self) -> &Path {
    &self.path
  }

  /// Adds a named parameter (builder style).
  pub fn with(mut self, name: &'static str, value: impl Into<Param>) -> Self {
    self.params.push((name, value.into()));
    self
  }

  /// Sets literal text, which wins over the catalogue.
  pub fn with_message(mut self, text: impl Into<String>) -> Self {
    self.message = Some(MessageOverride::Text(text.into()));
    self
  }

  /// Points at an entry in the app's own catalogue.
  pub fn with_message_key(mut self, key: impl Into<String>) -> Self {
    self.message = Some(MessageOverride::Key(key.into()));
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

  /// The literal text attached with `with_message`, if any.
  pub fn explicit_message(&self) -> Option<&str> {
    match &self.message {
      Some(MessageOverride::Text(text)) => Some(text),
      _ => None,
    }
  }

  /// The catalogue key attached with `with_message_key`, if any.
  pub fn message_key(&self) -> Option<&str> {
    match &self.message {
      Some(MessageOverride::Key(key)) => Some(key),
      _ => None,
    }
  }

  pub(crate) fn set_message(&mut self, message: &MessageOverride) {
    self.message = Some(message.clone());
  }

  /// This violation with its text rendered by `messages`, for serializing.
  pub fn rendered<'a, M: Messages + ?Sized>(
    &'a self,
    messages: &'a M,
    locale: Option<&'a str>,
  ) -> Rendered<'a, Self, M> {
    Rendered::new(self, messages, locale)
  }
}

/// Writes `{path?, code, params, message? | message_key?}`. Without
/// `rendered`, only an override is written: no catalogue text is baked in.
fn write_violation<S: Serializer>(
  path: Option<&Path>,
  v: &Violation,
  rendered: Option<&str>,
  serializer: S,
) -> Result<S::Ok, S::Error> {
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

  let mut map = serializer.serialize_map(None)?;
  match path {
    Some(path) => map.serialize_entry("path", path)?,
    None if !v.path.is_root() => map.serialize_entry("path", &v.path)?,
    None => {}
  }
  map.serialize_entry("code", &v.code)?;
  map.serialize_entry("params", &Params(&v.params))?;
  match (rendered, &v.message) {
    (Some(text), _) => map.serialize_entry("message", text)?,
    (None, Some(MessageOverride::Text(text))) => map.serialize_entry("message", text)?,
    (None, Some(MessageOverride::Key(key))) => map.serialize_entry("message_key", key)?,
    (None, None) => {}
  }
  map.end()
}

impl Serialize for Violation {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    write_violation(None, self, None, serializer)
  }
}

impl fmt::Display for Violation {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&English.render(self, None))
  }
}

impl std::error::Error for Violation {}

/// A violation, or a list of them, paired with a catalogue. Serializes like
/// the wrapped value, with every `message` rendered for the locale.
pub struct Rendered<'a, T: ?Sized, M: ?Sized> {
  inner: &'a T,
  messages: &'a M,
  locale: Option<&'a str>,
}

impl<'a, T: ?Sized, M: ?Sized> Rendered<'a, T, M> {
  fn new(inner: &'a T, messages: &'a M, locale: Option<&'a str>) -> Self {
    Self {
      inner,
      messages,
      locale,
    }
  }
}

impl<M: Messages + ?Sized> Serialize for Rendered<'_, Violation, M> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let text = self.messages.render(self.inner, self.locale);
    write_violation(None, self.inner, Some(&text), serializer)
  }
}

impl<M: Messages + ?Sized> Serialize for Rendered<'_, FieldViolation, M> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let text = self.messages.render(&self.inner.violation, self.locale);
    write_violation(
      Some(&self.inner.path),
      &self.inner.violation,
      Some(&text),
      serializer,
    )
  }
}

impl<M: Messages + ?Sized> Serialize for Rendered<'_, Violations, M> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(
      self
        .inner
        .iter()
        .map(|v| Rendered::new(v, self.messages, self.locale)),
    )
  }
}

impl<M: Messages + ?Sized> Serialize for Rendered<'_, FieldViolations, M> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(
      self
        .inner
        .iter()
        .map(|fv| Rendered::new(fv, self.messages, self.locale)),
    )
  }
}

/// Turns a violation into text for a locale. This is the one place an app
/// plugs in its i18n library: the code is the message id, the params are the
/// arguments.
pub trait Messages {
  fn render(&self, violation: &Violation, locale: Option<&str>) -> String;
}

/// Built-in English catalogue. Literal override text always wins; an
/// override key means nothing to it, so the built-in text is used.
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
      ViolationCode::StepMismatch => format!(
        "Value must be {} plus a multiple of {}.",
        p("base"),
        p("step")
      ),
      ViolationCode::NotEqual => format!("Value must equal {}.", p("expected")),
      ViolationCode::NotOneOf => format!("Value must be one of: {}.", p("allowed")),
      ViolationCode::TypeMismatch => match v.param("type") {
        Some(Param::Str(kind)) if kind == "email" => "Invalid email address.".into(),
        _ => "Value is not of the expected type.".into(),
      },
      ViolationCode::BadInput => "Value could not be read.".into(),
      ViolationCode::InvalidHostname => "Invalid hostname.".into(),
      ViolationCode::NotANumber => "Value is not a valid number.".into(),
      ViolationCode::NegationFailed => "Value must not satisfy the negated rules.".into(),
      ViolationCode::NoAlternatives => "No alternative is available.".into(),
      ViolationCode::UnboundRule => format!("Check `{}` is not available.", p("name")),
      ViolationCode::Custom(_) => "Value is invalid.".into(),
    }
  }
}

/// A catalogue of `%{name}` templates behind a lookup function: the shape of
/// a rust-i18n locale file, so an app that has one needs no `Messages` impl
/// of its own.
///
/// The function gets a message id (the violation's message key if it has
/// one, then its code) and the locale, and returns the template. Params
/// fill the `%{name}` placeholders. An id the function does not know falls
/// back to [`English`].
///
/// ```
/// use walrs_validation_poc::{Messages, StrRule, Templates, Validate};
///
/// let messages = Templates(|id: &str, locale: Option<&str>| match (id, locale) {
///   ("too_short", Some("es")) => Some("Mínimo %{min} caracteres.".to_owned()),
///   _ => None,
/// });
/// let violation = StrRule::MinLength(3).validate("a").unwrap_err();
/// assert_eq!(messages.render(&violation, Some("es")), "Mínimo 3 caracteres.");
/// ```
pub struct Templates<F>(pub F);

impl<F: Fn(&str, Option<&str>) -> Option<String>> Messages for Templates<F> {
  fn render(&self, v: &Violation, locale: Option<&str>) -> String {
    if let Some(message) = v.explicit_message() {
      return message.to_owned();
    }
    let template = v
      .message_key()
      .and_then(|key| (self.0)(key, locale))
      .or_else(|| (self.0)(v.code().as_str(), locale));
    match template {
      Some(template) => v.params().fold(template, |text, (name, param)| {
        text.replace(&format!("%{{{name}}}"), &param.to_string())
      }),
      None => English.render(v, locale),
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

  /// These violations with their text rendered by `messages`.
  pub fn rendered<'a, M: Messages + ?Sized>(
    &'a self,
    messages: &'a M,
    locale: Option<&'a str>,
  ) -> Rendered<'a, Self, M> {
    Rendered::new(self, messages, locale)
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
#[derive(Clone, Debug, PartialEq)]
pub struct FieldViolation {
  pub path: Path,
  pub violation: Violation,
}

impl Serialize for FieldViolation {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    write_violation(Some(&self.path), &self.violation, None, serializer)
  }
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

  /// Records a single violation at `path`, extended by the violation's own
  /// path (`tags` and `[1]` make `tags[1]`).
  pub fn push(&mut self, path: Path, mut violation: Violation) {
    let path = std::mem::take(&mut violation.path).prefixed(&path);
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

  /// These violations with their text rendered by `messages`.
  pub fn rendered<'a, M: Messages + ?Sized>(
    &'a self,
    messages: &'a M,
    locale: Option<&'a str>,
  ) -> Rendered<'a, Self, M> {
    Rendered::new(self, messages, locale)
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
