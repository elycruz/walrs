//! Fields, presence, async constraints, and the fieldset contract (D3, D5, D8).

use crate::constraints::{Constraint, Constraints};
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

/// A boxed future, as returned by [`AsyncConstraint`].
pub type BoxFuture<'a, O> = Pin<Box<dyn Future<Output = O> + Send + 'a>>;

/// A constraint that needs to await (a uniqueness lookup, a remote call).
///
/// It is a separate type from [`Constraints`]: no sync method accepts one, so an
/// async constraint cannot be skipped by calling the wrong method.
pub trait AsyncConstraint<T: ?Sized>: Send + Sync {
  fn validate_async<'a>(&'a self, value: &'a T) -> BoxFuture<'a, Result<(), Violation>>;
}

/// One named input: presence, sync constraints, and async constraints.
pub struct Field<T: ?Sized, L> {
  pub name: &'static str,
  pub presence: Presence,
  pub constraints: Option<Constraints<L>>,
  async_constraints: Vec<Arc<dyn AsyncConstraint<T>>>,
}

impl<T: ?Sized, L: Constraint<T>> Field<T, L> {
  /// A required field with no constraints.
  pub fn new(name: &'static str) -> Self {
    Self {
      name,
      presence: Presence::Required,
      constraints: None,
      async_constraints: Vec::new(),
    }
  }

  pub fn optional(mut self) -> Self {
    self.presence = Presence::Optional;
    self
  }

  pub fn constraints(mut self, constraints: impl Into<Constraints<L>>) -> Self {
    self.constraints = Some(constraints.into());
    self
  }

  pub fn async_constraint(mut self, validator: impl AsyncConstraint<T> + 'static) -> Self {
    self.async_constraints.push(Arc::new(validator));
    self
  }

  /// `true` if this field has constraints that only `validate_async` runs.
  pub fn has_async_constraints(&self) -> bool {
    !self.async_constraints.is_empty()
  }

  /// Validates a present value with the sync constraints.
  pub fn validate(&self, value: &T) -> Result<(), Violation> {
    match &self.constraints {
      Some(constraints) => constraints.validate(value),
      None => Ok(()),
    }
  }

  /// Validates a possibly missing value: presence first, then the constraints.
  pub fn validate_option(&self, value: Option<&T>) -> Result<(), Violation> {
    match (value, self.presence) {
      (Some(value), _) => self.validate(value),
      (None, Presence::Optional) => Ok(()),
      (None, Presence::Required) => Err(Violation::new(ViolationCode::ValueMissing)),
    }
  }

  /// Runs the sync constraints, then, only if they passed, the async ones, in
  /// order, stopping at the first failure.
  pub async fn validate_async(&self, value: &T) -> Result<(), Violation>
  where
    T: Sync,
    L: Sync,
  {
    self.validate(value)?;
    for validator in &self.async_constraints {
      validator.validate_async(value).await?;
    }
    Ok(())
  }
}

/// The client-side description of a field: `{name, required, constraints?}`. This
/// is what a JavaScript validator receives; it carries the whole constraint tree.
/// Async constraints are server-only and are not included.
impl<T: ?Sized, L: Serialize> Serialize for Field<T, L> {
  fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    let mut map = serializer.serialize_map(None)?;
    map.serialize_entry("name", self.name)?;
    map.serialize_entry("required", &(self.presence == Presence::Required))?;
    if let Some(constraints) = &self.constraints {
      map.serialize_entry("constraints", constraints)?;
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

  /// Validates every field and any cross-field constraints.
  fn validate(&self) -> Result<(), FieldViolations>;

  /// Filters, validates, and marks the result as validated.
  fn sanitize(self) -> Result<Validated<Self>, FieldViolations> {
    let filtered = self.filter();
    filtered.validate()?;
    Ok(Validated(filtered))
  }
}
