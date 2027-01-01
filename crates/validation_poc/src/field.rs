//! Fields, presence, async rules, and the fieldset contract (D3, D5, D8).

use crate::rules::{DEFAULT_STOP_ON_FIRST, Ruleset, Validate};
use crate::violation::{FieldViolations, Violation, ViolationCode, Violations};
use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::Arc;

/// Whether a field must have a value. Rules only ever see present values.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
  #[default]
  Required,
  Optional,
}

/// A boxed future, as returned by [`AsyncValidate`].
pub type BoxFuture<'a, O> = Pin<Box<dyn Future<Output = O> + Send + 'a>>;

/// A rule that needs to await (a uniqueness lookup, a remote call).
///
/// It is a separate type from [`Ruleset`]: no sync method accepts one, so an
/// async rule cannot be skipped by calling the wrong method.
pub trait AsyncValidate<T: ?Sized>: Send + Sync {
  fn validate_async<'a>(&'a self, value: &'a T) -> BoxFuture<'a, Result<(), Violation>>;
}

/// One named input: presence, sync rules, and async rules.
pub struct Field<T: ?Sized, L> {
  pub name: &'static str,
  pub presence: Presence,
  pub rules: Option<Ruleset<L>>,
  async_rules: Vec<Arc<dyn AsyncValidate<T>>>,
}

impl<T: ?Sized, L: Validate<T>> Field<T, L> {
  /// A required field with no rules.
  pub fn new(name: &'static str) -> Self {
    Self {
      name,
      presence: Presence::Required,
      rules: None,
      async_rules: Vec::new(),
    }
  }

  pub fn optional(mut self) -> Self {
    self.presence = Presence::Optional;
    self
  }

  /// Sets the sync rules. A bare rule or rule tree gets
  /// [`DEFAULT_STOP_ON_FIRST`]; pass a [`Ruleset`] to choose.
  pub fn rules(mut self, rules: impl Into<Ruleset<L>>) -> Self {
    self.rules = Some(rules.into());
    self
  }

  pub fn async_rule(mut self, validator: impl AsyncValidate<T> + 'static) -> Self {
    self.async_rules.push(Arc::new(validator));
    self
  }

  /// `true` if this field has rules that only `validate_async` runs.
  pub fn has_async_rules(&self) -> bool {
    !self.async_rules.is_empty()
  }

  /// The rules' `stop_on_first`; it also governs the async rules.
  fn stop_on_first(&self) -> bool {
    self
      .rules
      .as_ref()
      .map_or(DEFAULT_STOP_ON_FIRST, |rules| rules.stop_on_first)
  }

  /// Validates a present value with the sync rules.
  pub fn validate(&self, value: &T) -> Result<(), Violations> {
    match &self.rules {
      Some(rules) => rules.validate(value),
      None => Ok(()),
    }
  }

  /// Validates a possibly missing value: presence first, then the rules.
  pub fn validate_option(&self, value: Option<&T>) -> Result<(), Violations> {
    match (value, self.presence) {
      (Some(value), _) => self.validate(value),
      (None, Presence::Optional) => Ok(()),
      (None, Presence::Required) => Err(Violation::new(ViolationCode::ValueMissing).into()),
    }
  }

  /// Runs the sync rules, then, only if they passed, the async ones, in
  /// order; stops at the first async failure when the rules' `stop_on_first`
  /// is set.
  pub async fn validate_async(&self, value: &T) -> Result<(), Violations>
  where
    T: Sync,
    L: Sync,
  {
    self.validate(value)?;
    let mut out = Violations::new();
    for validator in &self.async_rules {
      if let Err(violation) = validator.validate_async(value).await {
        out.push(violation);
        if self.stop_on_first() {
          break;
        }
      }
    }
    out.into_result()
  }
}

/// The client-side description of a field: `{name, required, rules?, stop_on_first?}`. This
/// is what a JavaScript validator receives; it carries the whole rule tree.
/// Async rules are server-only and are not included.
impl<T: ?Sized, L: Serialize> Serialize for Field<T, L> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(None)?;
    map.serialize_entry("name", self.name)?;
    map.serialize_entry("required", &(self.presence == Presence::Required))?;
    if let Some(Ruleset {
      rules,
      stop_on_first,
    }) = &self.rules
    {
      map.serialize_entry("rules", rules)?;
      map.serialize_entry("stop_on_first", stop_on_first)?;
    }
    map.end()
  }
}

/// Proof that a value went through [`Fieldset::sanitize`].
///
/// It can only be built inside this crate, so a function that takes
/// `Validated<Form>` cannot be handed unchecked input.
#[derive(Clone, Debug, PartialEq)]
pub struct Validated<T>(T);

impl<T> Validated<T> {
  pub fn into_inner(self) -> T {
    self.0
  }
}

impl<T> Deref for Validated<T> {
  type Target = T;

  fn deref(&self) -> &T {
    &self.0
  }
}

/// A struct whose fields are filtered and validated together.
pub trait Fieldset: Sized {
  /// Normalizes field values (trim, case, ...).
  fn filter(self) -> Self {
    self
  }

  /// Validates every field and any cross-field rules.
  fn validate(&self) -> Result<(), FieldViolations>;

  /// Filters, validates, and marks the result as validated.
  fn sanitize(self) -> Result<Validated<Self>, FieldViolations> {
    let filtered = self.filter();
    filtered.validate()?;
    Ok(Validated(filtered))
  }
}
