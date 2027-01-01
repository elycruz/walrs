//! Fields, presence, async checks, and the fieldset contract (D3, D5, D8).

use crate::rule::{Rule, Validate};
use crate::violation::{FieldViolations, Violation, ViolationCode};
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

/// A check that needs to await (a uniqueness lookup, a remote call).
///
/// It is a separate type from [`Rule`]: no sync method accepts one, so an
/// async check cannot be skipped by calling the wrong method.
pub trait AsyncValidate<T: ?Sized>: Send + Sync {
  fn validate_async<'a>(&'a self, value: &'a T) -> BoxFuture<'a, Result<(), Violation>>;
}

/// One named input: presence, a sync rule, and async checks.
pub struct Field<T: ?Sized, L> {
  pub name: &'static str,
  pub presence: Presence,
  pub rule: Option<Rule<L>>,
  async_validators: Vec<Arc<dyn AsyncValidate<T>>>,
}

impl<T: ?Sized, L: Validate<T>> Field<T, L> {
  /// A required field with no rule.
  pub fn new(name: &'static str) -> Self {
    Self {
      name,
      presence: Presence::Required,
      rule: None,
      async_validators: Vec::new(),
    }
  }

  pub fn optional(mut self) -> Self {
    self.presence = Presence::Optional;
    self
  }

  pub fn rule(mut self, rule: impl Into<Rule<L>>) -> Self {
    self.rule = Some(rule.into());
    self
  }

  pub fn async_validator(mut self, validator: impl AsyncValidate<T> + 'static) -> Self {
    self.async_validators.push(Arc::new(validator));
    self
  }

  /// `true` if this field has checks that only `validate_async` runs.
  pub fn has_async_validators(&self) -> bool {
    !self.async_validators.is_empty()
  }

  /// Validates a present value with the sync rule.
  pub fn validate(&self, value: &T) -> Result<(), Violation> {
    match &self.rule {
      Some(rule) => rule.validate(value),
      None => Ok(()),
    }
  }

  /// Validates a possibly missing value: presence first, then the rule.
  pub fn validate_option(&self, value: Option<&T>) -> Result<(), Violation> {
    match (value, self.presence) {
      (Some(value), _) => self.validate(value),
      (None, Presence::Optional) => Ok(()),
      (None, Presence::Required) => Err(Violation::new(ViolationCode::ValueMissing)),
    }
  }

  /// Runs the sync rule, then, only if it passed, the async checks, in
  /// order, stopping at the first failure.
  pub async fn validate_async(&self, value: &T) -> Result<(), Violation>
  where
    T: Sync,
    L: Sync,
  {
    self.validate(value)?;
    for validator in &self.async_validators {
      validator.validate_async(value).await?;
    }
    Ok(())
  }
}

/// The client-side description of a field: `{name, required, rule?}`. This
/// is what a JavaScript validator receives; it carries the whole rule tree.
/// Async checks are server-only and are not included.
impl<T: ?Sized, L: Serialize> Serialize for Field<T, L> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(None)?;
    map.serialize_entry("name", self.name)?;
    map.serialize_entry("required", &(self.presence == Presence::Required))?;
    if let Some(rule) = &self.rule {
      map.serialize_entry("rule", rule)?;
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
