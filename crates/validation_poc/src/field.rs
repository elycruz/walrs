//! Fields, presence, async checks, and the fieldset contract (D3, D5, D8).

use crate::rule::{Check, Context, Rule, Validate};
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

/// A boxed future, as returned by [`AsyncCheck`].
pub type BoxFuture<'a, O> = Pin<Box<dyn Future<Output = O> + Send + 'a>>;

/// A check that needs to await (a uniqueness lookup, a remote call).
///
/// It is a separate type from [`Rule`]: no sync method accepts one, so an
/// async check cannot be skipped by calling the wrong method.
pub trait AsyncCheck<T: ?Sized>: Send + Sync {
  fn check<'a>(&'a self, value: &'a T, cx: &'a Context) -> BoxFuture<'a, Result<(), Violation>>;
}

/// One named input: presence, a sync rule, and async checks.
pub struct Field<T: ?Sized, L> {
  pub name: &'static str,
  pub presence: Presence,
  pub rule: Option<Rule<L>>,
  async_checks: Vec<Arc<dyn AsyncCheck<T>>>,
}

impl<T: ?Sized, L: Check<T>> Field<T, L> {
  /// A required field with no rule.
  pub fn new(name: &'static str) -> Self {
    Self {
      name,
      presence: Presence::Required,
      rule: None,
      async_checks: Vec::new(),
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

  pub fn async_check(mut self, check: impl AsyncCheck<T> + 'static) -> Self {
    self.async_checks.push(Arc::new(check));
    self
  }

  /// `true` if this field has checks that only `validate_async` runs.
  pub fn has_async_checks(&self) -> bool {
    !self.async_checks.is_empty()
  }

  /// Validates a present value with the sync rule.
  pub fn validate(&self, value: &T, cx: &Context) -> Result<(), Violations> {
    match &self.rule {
      Some(rule) => rule.validate(value, cx),
      None => Ok(()),
    }
  }

  /// Validates a possibly missing value: presence first, then the rule.
  pub fn validate_option(&self, value: Option<&T>, cx: &Context) -> Result<(), Violations> {
    match (value, self.presence) {
      (Some(value), _) => self.validate(value, cx),
      (None, Presence::Optional) => Ok(()),
      (None, Presence::Required) => Err(Violation::new(ViolationCode::ValueMissing).into()),
    }
  }

  /// Runs the sync rule, then, only if it passed, the async checks.
  pub async fn validate_async(&self, value: &T, cx: &Context) -> Result<(), Violations>
  where
    T: Sync,
    L: Sync,
  {
    self.validate(value, cx)?;
    let mut out = Violations::new();
    for check in &self.async_checks {
      if let Err(violation) = check.check(value, cx).await {
        out.push(violation);
        if cx.stop_on_first {
          break;
        }
      }
    }
    out.into_result()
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
  fn validate(&self, cx: &Context) -> Result<(), FieldViolations>;

  /// Filters, validates, and marks the result as validated.
  fn sanitize(self, cx: &Context) -> Result<Validated<Self>, FieldViolations> {
    let filtered = self.filter();
    filtered.validate(cx)?;
    Ok(Validated(filtered))
  }
}
