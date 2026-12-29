//! Field validation configuration.
//!
//! This module provides the `Field<T>` struct for defining validation and filtering
//! rules for a single form field. It replaces the old `Input`/`RefInput` API with
//! a unified, serializable design.

use serde::{Deserialize, Serialize};
use std::borrow::{Borrow, Cow};
use walrs_filter::{FilterError, FilterOp, TryFilterOp};
#[allow(deprecated)]
use walrs_validation::{Rule, ValidateRef, ValidateRefAll, Violation, Violations};

#[cfg(feature = "async")]
use std::future::Future;
#[cfg(feature = "async")]
use walrs_validation::{ValidateRefAllAsync, ValidateRefAsync};

mod sealed {
  pub trait Sealed {}
}

/// An owned field value type, paired with the borrowed form its rules validate.
///
/// `Field<T>` stores, filters and returns owned `T` values, while its
/// [`Rule`] is written against the borrowed form (`Rule<str>` for
/// `Field<String>`), so custom rule functions receive `&str`.
///
/// Implemented for `String`, the integer and float primitives, `bool` and
/// `char`. The trait is sealed: its hidden methods are how `Field<T>` filters
/// and validates each supported type.
pub trait FieldValue: Clone + Borrow<<Self as FieldValue>::Ref> + sealed::Sealed {
  /// The borrowed form rules validate (`str` for `String`).
  type Ref: ?Sized + ToOwned<Owned = Self>;

  /// Applies infallible filters in order.
  #[doc(hidden)]
  fn apply_filters(filters: &[FilterOp<Self>], value: Self) -> Self;

  /// Applies a single fallible filter.
  #[doc(hidden)]
  fn try_apply_filter(filter: &TryFilterOp<Self>, value: Self) -> Result<Self, FilterError>;

  /// Validates against `rule`, stopping at the first violation.
  #[doc(hidden)]
  fn validate_rule(rule: &Rule<Self::Ref>, value: &Self::Ref) -> Result<(), Violation>;

  /// Validates against `rule`, collecting every violation.
  #[doc(hidden)]
  fn validate_rule_all(rule: &Rule<Self::Ref>, value: &Self::Ref) -> Result<(), Violations>;

  /// Async counterpart of [`validate_rule`](Self::validate_rule).
  #[cfg(feature = "async")]
  #[doc(hidden)]
  fn validate_rule_async(
    rule: &Rule<Self::Ref>,
    value: &Self::Ref,
  ) -> impl Future<Output = Result<(), Violation>> + Send;

  /// Async counterpart of [`validate_rule_all`](Self::validate_rule_all).
  #[cfg(feature = "async")]
  #[doc(hidden)]
  fn validate_rule_all_async(
    rule: &Rule<Self::Ref>,
    value: &Self::Ref,
  ) -> impl Future<Output = Result<(), Violations>> + Send;
}

impl sealed::Sealed for String {}

impl FieldValue for String {
  type Ref = str;

  fn apply_filters(filters: &[FilterOp<Self>], value: String) -> String {
    let mut result = value;
    for f in filters {
      match f.apply_ref(&result) {
        Cow::Borrowed(_) => {} // No change, keep result as-is
        Cow::Owned(s) => result = s,
      }
    }
    result
  }

  fn try_apply_filter(filter: &TryFilterOp<Self>, value: Self) -> Result<Self, FilterError> {
    filter.try_apply(value)
  }

  fn validate_rule(rule: &Rule<str>, value: &str) -> Result<(), Violation> {
    rule.validate_ref(value)
  }

  fn validate_rule_all(rule: &Rule<str>, value: &str) -> Result<(), Violations> {
    rule.validate_ref_all(value)
  }

  #[cfg(feature = "async")]
  fn validate_rule_async(
    rule: &Rule<str>,
    value: &str,
  ) -> impl Future<Output = Result<(), Violation>> + Send {
    rule.validate_ref_async(value)
  }

  #[cfg(feature = "async")]
  fn validate_rule_all_async(
    rule: &Rule<str>,
    value: &str,
  ) -> impl Future<Output = Result<(), Violations>> + Send {
    rule.validate_ref_all_async(value)
  }
}

/// Implements [`FieldValue`] for scalar types, which are their own borrowed form.
macro_rules! impl_field_value_scalar {
  ($($t:ty),+ $(,)?) => {
    $(
      impl sealed::Sealed for $t {}

      impl FieldValue for $t {
        type Ref = $t;

        fn apply_filters(filters: &[FilterOp<Self>], value: Self) -> Self {
          filters.iter().fold(value, |v, f| f.apply(v))
        }

        fn try_apply_filter(
          filter: &TryFilterOp<Self>,
          value: Self,
        ) -> Result<Self, FilterError> {
          filter.try_apply(value)
        }

        fn validate_rule(rule: &Rule<Self>, value: &Self) -> Result<(), Violation> {
          rule.validate_ref(value)
        }

        fn validate_rule_all(rule: &Rule<Self>, value: &Self) -> Result<(), Violations> {
          rule.validate_ref_all(value)
        }

        #[cfg(feature = "async")]
        fn validate_rule_async(
          rule: &Rule<Self>,
          value: &Self,
        ) -> impl Future<Output = Result<(), Violation>> + Send {
          rule.validate_ref_async(value)
        }

        #[cfg(feature = "async")]
        fn validate_rule_all_async(
          rule: &Rule<Self>,
          value: &Self,
        ) -> impl Future<Output = Result<(), Violations>> + Send {
          rule.validate_ref_all_async(value)
        }
      }
    )+
  };
}

impl_field_value_scalar!(
  i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize, f32, f64, bool, char,
);

/// Validation configuration for a single field.
///
/// `Field<T>` provides a unified API for field validation and filtering,
/// replacing the old `Input`/`RefInput` split. It supports:
///
/// - Rule-based validation using the `Rule` enum (`Rule<str>` for `Field<String>`)
/// - String and scalar values: `String`, the integer and float primitives, `bool`, `char`
/// - Filter-based transformation using the `FilterOp<T>` enum
/// - Fallible filter-based transformation using the `TryFilterOp<T>` enum
/// - Builder pattern via `FieldBuilder`
/// - JSON/YAML serialization for config-driven forms
///
/// # Example
///
/// ```rust
/// use walrs_fieldfilter::field::{Field, FieldBuilder};
/// use walrs_fieldfilter::{FilterOp, TryFilterOp, FilterError};
/// use walrs_fieldfilter::Rule;
/// use std::sync::Arc;
///
/// // Simple field with just a rule (no filters)
/// let field = FieldBuilder::<String>::default()
///     .name("username")
///     .rule(Rule::Required)
///     .build()
///     .unwrap();
///
/// // Field with infallible and fallible filters
/// let field = FieldBuilder::<String>::default()
///     .name("encoded_data")
///     .filters(vec![FilterOp::Trim])
///     .try_filters(vec![
///         TryFilterOp::TryCustom(Arc::new(|s: String| {
///             if s.contains('\0') {
///                 Err(FilterError::new("input contains null bytes"))
///             } else {
///                 Ok(s)
///             }
///         })),
///     ])
///     .build()
///     .unwrap();
///
/// // sanitize() applies infallible filters, then fallible filters, then validates
/// assert!(field.sanitize("  hello  ".to_string()).is_ok());
/// assert!(field.sanitize("  \0bad  ".to_string()).is_err());
/// ```
#[derive(Clone, Debug, Serialize, Deserialize, Builder)]
#[builder(setter(into, strip_option), default)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct Field<T>
where
  T: FieldValue,
{
  /// Optional field name for error reporting.
  #[serde(skip_serializing_if = "Option::is_none")]
  #[builder(default = "None")]
  pub name: Option<Cow<'static, str>>,

  /// Optional locale for localized error messages.
  #[serde(skip_serializing_if = "Option::is_none")]
  #[builder(default = "None")]
  pub locale: Option<Cow<'static, str>>,

  /// Validation rule to apply.
  ///
  /// Compose several with [`Rule::and`], or pass a list to
  /// [`FieldBuilder::rules`] (stored as `Rule::All`).
  #[serde(skip_serializing_if = "Option::is_none")]
  #[builder(default = "None")]
  pub rule: Option<Rule<T::Ref>>,

  /// Filter to apply before validation.
  ///
  /// Compose several with [`FilterOp::then`], or pass a list to
  /// [`FieldBuilder::filters`] (stored as `FilterOp::Chain`).
  #[serde(skip_serializing_if = "Option::is_none")]
  #[builder(default = "None")]
  pub filter: Option<FilterOp<T>>,

  /// Fallible filter to apply after the infallible filter, before validation.
  ///
  /// If it fails, the error is converted to a `Violation` and returned as
  /// part of the validation error pipeline.
  ///
  /// Compose several with [`TryFilterOp::then`], or pass a list to
  /// [`FieldBuilder::try_filters`] (stored as `TryFilterOp::Chain`). The
  /// builder's `try_filter` setter also accepts a plain [`FilterOp`].
  #[serde(skip_serializing_if = "Option::is_none")]
  #[builder(default = "None")]
  pub try_filter: Option<TryFilterOp<T>>,

  /// When true (the default), validation stops at the first violation. When
  /// false, every violation of the rule is collected and returned.
  #[serde(default = "default_break_on_failure")]
  #[builder(default = "true")]
  pub break_on_failure: bool,
}

/// Serde default for [`Field::break_on_failure`].
fn default_break_on_failure() -> bool {
  true
}

impl<T: FieldValue> Default for Field<T> {
  fn default() -> Self {
    Self {
      name: None,
      locale: None,
      rule: None,
      filter: None,
      try_filter: None,
      break_on_failure: true,
    }
  }
}

impl<T: FieldValue + PartialEq> PartialEq for Field<T>
where
  Rule<T::Ref>: PartialEq,
  FilterOp<T>: PartialEq,
  TryFilterOp<T>: PartialEq,
{
  fn eq(&self, other: &Self) -> bool {
    self.name == other.name
      && self.locale == other.locale
      && self.rule == other.rule
      && self.filter == other.filter
      && self.try_filter == other.try_filter
      && self.break_on_failure == other.break_on_failure
  }
}

impl<T: FieldValue> FieldBuilder<T> {
  /// Sets several validation rules, all of which must pass.
  ///
  /// Shorthand for `.rule(Rule::All(rules))`; replaces any rule set earlier.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_fieldfilter::{FieldBuilder, Rule};
  ///
  /// let field = FieldBuilder::<String>::default()
  ///     .rules(vec![Rule::Required, Rule::MinLength(3)])
  ///     .build()
  ///     .unwrap();
  ///
  /// assert!(field.validate_ref("abc").is_ok());
  /// assert!(field.validate_ref("ab").is_err());
  /// ```
  pub fn rules(&mut self, rules: Vec<Rule<T::Ref>>) -> &mut Self {
    self.rule = Some(Some(Rule::All(rules)));
    self
  }

  /// Sets several infallible filters, applied in order.
  ///
  /// Shorthand for `.filter(FilterOp::Chain(filters))`; replaces any filter
  /// set earlier.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_fieldfilter::{FieldBuilder, FilterOp};
  ///
  /// let listed = FieldBuilder::<String>::default()
  ///     .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
  ///     .build()
  ///     .unwrap();
  /// let composed = FieldBuilder::<String>::default()
  ///     .filter(FilterOp::Trim.then(FilterOp::Lowercase))
  ///     .build()
  ///     .unwrap();
  ///
  /// assert_eq!(listed.filter_ref("  HELLO  "), "hello");
  /// assert_eq!(listed, composed);
  /// ```
  pub fn filters(&mut self, filters: Vec<FilterOp<T>>) -> &mut Self {
    self.filter = Some(Some(FilterOp::Chain(filters)));
    self
  }

  /// Sets several fallible filters, applied in order and short-circuiting on
  /// the first error.
  ///
  /// Shorthand for `.try_filter(TryFilterOp::Chain(filters))`; replaces any
  /// fallible filter set earlier.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_fieldfilter::{FieldBuilder, FilterOp, TryFilterOp};
  ///
  /// let field = FieldBuilder::<String>::default()
  ///     .try_filters(vec![FilterOp::Trim.into(), TryFilterOp::ToInt])
  ///     .build()
  ///     .unwrap();
  ///
  /// assert_eq!(field.try_filter_ref("  042  ").unwrap(), "42");
  /// assert!(field.try_filter_ref("abc").is_err());
  /// ```
  pub fn try_filters(&mut self, filters: Vec<TryFilterOp<T>>) -> &mut Self {
    self.try_filter = Some(Some(TryFilterOp::Chain(filters)));
    self
  }
}

impl<T: FieldValue> Field<T> {
  /// Bakes the stored locale into the rule so that subsequent
  /// `validate_ref` calls avoid cloning the rule.
  ///
  /// After this call `locale` is `None` and the rule carries the locale
  /// internally via [`Rule::WithMessage`].
  ///
  /// This is an opt-in performance optimisation — calling code that never
  /// sets a locale is unaffected.
  pub fn apply_locale(&mut self) {
    if let Some(locale) = &self.locale
      && let Some(rule) = self.rule.take()
    {
      self.rule = Some(rule.with_locale(locale.as_ref()));
      self.locale = None;
    }
  }
}

// ============================================================================
// Private helpers
// ============================================================================

/// Views a filter as the steps to run: a top-level `Chain`'s ops, or the op
/// itself. Lets `Field` loop over a chain's steps directly (no per-call
/// allocation) while a single filter needs no `Vec` at all.
fn filter_steps<T>(op: &FilterOp<T>) -> &[FilterOp<T>] {
  match op {
    FilterOp::Chain(ops) => ops,
    op => std::slice::from_ref(op),
  }
}

/// Fallible counterpart of [`filter_steps`].
fn try_filter_steps<T>(op: &TryFilterOp<T>) -> &[TryFilterOp<T>] {
  match op {
    TryFilterOp::Chain(ops) => ops,
    op => std::slice::from_ref(op),
  }
}

// ============================================================================
// Field operations
// ============================================================================

impl<T: FieldValue> Field<T> {
  /// Apply all filters to a borrowed value (`&str` for `Field<String>`),
  /// returning an owned `T`.
  ///
  /// Prefer this method when you already have a reference, avoiding an
  /// allocation at the call site.
  pub fn filter_ref(&self, value: &T::Ref) -> T {
    self.filter(value.to_owned())
  }

  /// Apply all filters to the value sequentially.
  pub fn filter(&self, value: T) -> T {
    match &self.filter {
      Some(filter) => T::apply_filters(filter_steps(filter), value),
      None => value,
    }
  }

  /// Apply all fallible filters to a borrowed value.
  ///
  /// Returns `Ok(filtered_value)` if all filters succeed, or `Err(Violations)` with
  /// the filter error converted to a `Violation`.
  pub fn try_filter_ref(&self, value: &T::Ref) -> Result<T, Violations> {
    self.try_filter(value.to_owned())
  }

  /// Apply all fallible filters to an owned value.
  ///
  /// Returns `Ok(filtered_value)` if all filters succeed, or `Err(Violations)` with
  /// the filter error converted to a `Violation`.
  pub fn try_filter(&self, value: T) -> Result<T, Violations> {
    match &self.try_filter {
      Some(try_filter) => {
        let mut result = value;
        for f in try_filter_steps(try_filter) {
          result = T::try_apply_filter(f, result).map_err(|e| -> Violations {
            let violation: Violation = e.into();
            Violations::new(vec![violation])
          })?;
        }
        Ok(result)
      }
      None => Ok(value),
    }
  }

  /// Validate the value against the rule.
  ///
  /// Takes the borrowed form (`&str` for `Field<String>`, `&i64` for
  /// `Field<i64>`), avoiding any allocation at the call site.
  ///
  /// Returns `Ok(())` if the rule passes, or `Err(Violations)` with the first
  /// violation — or every violation when `break_on_failure` is `false`.
  /// If the field has a locale set, it is applied to the rule for internationalized
  /// error messages.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_fieldfilter::{FieldBuilder, FilterOp, Rule};
  ///
  /// let age = FieldBuilder::<i64>::default()
  ///     .filter(FilterOp::Clamp { min: 0, max: 150 })
  ///     .rule(Rule::Min(18))
  ///     .build()
  ///     .unwrap();
  ///
  /// assert!(age.validate_ref(&21).is_ok());
  /// assert!(age.validate(17).is_err());
  /// assert_eq!(age.sanitize(200).unwrap(), 150);
  /// ```
  pub fn validate_ref(&self, value: &T::Ref) -> Result<(), Violations> {
    match &self.rule {
      Some(rule) => {
        // Apply locale to rule if set, then validate via trait method
        // @todo `locale` should be set directly on `rule`.
        let localized;
        let rule = match &self.locale {
          Some(locale) => {
            localized = rule.clone().with_locale(locale.as_ref());
            &localized
          }
          None => rule,
        };
        if self.break_on_failure {
          T::validate_rule(rule, value).map_err(Violations::from)
        } else {
          T::validate_rule_all(rule, value)
        }
      }
      None => Ok(()),
    }
  }

  /// Validate an owned value. Custom rule functions receive it without a copy.
  pub fn validate(&self, value: T) -> Result<(), Violations> {
    self.validate_ref(value.borrow())
  }

  /// Filter the value and then validate it.
  ///
  /// Applies infallible filters first, then fallible filters, then validates.
  /// Returns `Ok(filtered_value)` if all steps pass, or `Err(Violations)`.
  pub fn sanitize(&self, value: T) -> Result<T, Violations> {
    let filtered = self.try_filter(self.filter(value))?;
    self.validate_ref(filtered.borrow())?;
    Ok(filtered)
  }

  /// Filter a borrowed value and then validate the result.
  ///
  /// Like [`sanitize`](Self::sanitize) but starts from a reference,
  /// avoiding the need for the caller to allocate an owned value up-front.
  pub fn sanitize_ref(&self, value: &T::Ref) -> Result<T, Violations> {
    self.sanitize(value.to_owned())
  }
}

// ============================================================================
// Async Field operations
// ============================================================================

#[cfg(feature = "async")]
impl<T: FieldValue> Field<T> {
  /// Validate the value asynchronously against the rule.
  ///
  /// Works like [`validate_ref`](Self::validate_ref) but supports
  /// `Rule::CustomAsync` validators.
  pub async fn validate_ref_async(&self, value: &T::Ref) -> Result<(), Violations> {
    match &self.rule {
      Some(rule) => {
        let localized;
        let rule = match &self.locale {
          Some(locale) => {
            localized = rule.clone().with_locale(locale.as_ref());
            &localized
          }
          None => rule,
        };
        if self.break_on_failure {
          T::validate_rule_async(rule, value)
            .await
            .map_err(Violations::from)
        } else {
          T::validate_rule_all_async(rule, value).await
        }
      }
      None => Ok(()),
    }
  }

  /// Validate an owned value asynchronously.
  pub async fn validate_async(&self, value: T) -> Result<(), Violations> {
    self.validate_ref_async(value.borrow()).await
  }

  /// Filter the value synchronously (infallible + fallible), then validate asynchronously.
  ///
  /// Returns `Ok(filtered_value)` if all steps pass, or `Err(Violations)`.
  pub async fn sanitize_async(&self, value: T) -> Result<T, Violations> {
    let filtered = self.try_filter(self.filter(value))?;
    self.validate_ref_async(filtered.borrow()).await?;
    Ok(filtered)
  }

  /// Like [`sanitize_async`](Self::sanitize_async) but starts from a reference.
  pub async fn sanitize_ref_async(&self, value: &T::Ref) -> Result<T, Violations> {
    self.sanitize_async(value.to_owned()).await
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::sync::Arc;
  use walrs_filter::{FilterError, TryFilterOp};
  use walrs_validation::Rule;

  #[test]
  fn test_field_builder_defaults() {
    let field = FieldBuilder::<String>::default().build().unwrap();
    assert_eq!(field.name, None);
    assert!(field.rule.is_none());
    assert!(field.filter.is_none());
  }

  #[test]
  fn test_field_builder_with_values() {
    let field = FieldBuilder::<String>::default()
      .name("email")
      .rule(Rule::Required.and(Rule::MinLength(5)))
      .filters(vec![FilterOp::Trim])
      .build()
      .unwrap();

    assert_eq!(field.name.as_deref(), Some("email"));
    assert!(field.rule.is_some());
    assert_eq!(field.filter, Some(FilterOp::Chain(vec![FilterOp::Trim])));
  }

  #[test]
  fn test_string_field_filter() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
      .build()
      .unwrap();

    let result = field.filter("  HELLO  ".to_string());
    assert_eq!(result, "hello");
  }

  #[test]
  fn test_string_field_validate_ref() {
    let field = FieldBuilder::<String>::default()
      .rule(Rule::Required.and(Rule::MinLength(3)))
      .build()
      .unwrap();

    assert!(field.validate_ref("hello").is_ok());
    assert!(field.validate_ref("hi").is_err());
    assert!(field.validate_ref("").is_err());
  }

  #[test]
  fn test_string_field_validate_passes() {
    let field = FieldBuilder::<String>::default()
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    assert!(field.validate_ref("hello").is_ok());
  }

  #[test]
  fn test_string_field_validate_fails() {
    let field = FieldBuilder::<String>::default()
      .rule(Rule::MinLength(10))
      .build()
      .unwrap();

    assert!(field.validate_ref("hello").is_err());
  }

  #[test]
  fn test_string_field_required() {
    let field = FieldBuilder::<String>::default()
      .rule(Rule::Required)
      .build()
      .unwrap();

    assert!(field.validate_ref("").is_err());
    assert!(field.validate_ref("   ").is_err());
    assert!(field.validate_ref("hello").is_ok());
  }

  #[test]
  fn test_string_field_sanitize() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim])
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    let result = field.sanitize("  hello  ".to_string());
    assert_eq!(result.unwrap(), "hello");
  }

  #[test]
  fn test_break_on_failure() {
    let build = |break_on_failure: bool| {
      FieldBuilder::<String>::default()
        .rule(
          Rule::Required
            .and(Rule::MinLength(5))
            .and(Rule::Email(Default::default())),
        )
        .break_on_failure(break_on_failure)
        .build()
        .unwrap()
    };

    // false: every violation is collected.
    let all = build(false).validate_ref("ab").unwrap_err();
    assert_eq!(all.len(), 2);
    assert_eq!(build(false).sanitize_ref("ab").unwrap_err().len(), 2);

    // true (the default): stops at the first violation.
    let first = build(true).validate_ref("ab").unwrap_err();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0], all[0]);
    assert!(Field::<String>::default().break_on_failure);
    assert!(
      FieldBuilder::<String>::default()
        .build()
        .unwrap()
        .break_on_failure
    );

    assert!(build(false).validate_ref("user@example.com").is_ok());
    assert!(build(true).validate_ref("user@example.com").is_ok());
  }

  #[test]
  fn test_break_on_failure_with_locale_and_scalar() {
    let field = FieldBuilder::<i64>::default()
      .locale("es")
      .rules(vec![Rule::Min(10), Rule::Step(4)])
      .break_on_failure(false)
      .build()
      .unwrap();
    assert_eq!(field.validate(3).unwrap_err().len(), 2);

    let mut strict = field.clone();
    strict.break_on_failure = true;
    assert_eq!(strict.validate(3).unwrap_err().len(), 1);
  }

  #[test]
  fn test_field_deserializes_without_break_on_failure() {
    let empty: Field<String> = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Field::default());

    let rule_only: Field<String> = serde_json::from_str(r#"{"rule":{"type":"required"}}"#).unwrap();
    assert_eq!(rule_only.rule, Some(Rule::Required));
    assert!(rule_only.break_on_failure);

    let explicit: Field<String> = serde_json::from_str(r#"{"break_on_failure":false}"#).unwrap();
    assert!(!explicit.break_on_failure);
  }

  #[test]
  fn test_field_serialization() {
    let field = FieldBuilder::<String>::default()
      .name("username")
      .rule(Rule::Required)
      .build()
      .unwrap();

    let json = serde_json::to_string(&field).unwrap();
    assert!(json.contains("username"));
    assert!(json.contains("required")); // lowercase due to serde rename_all
  }

  // ====================================================================
  // filter_ref tests
  // ====================================================================

  #[test]
  fn test_string_field_filter_ref() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
      .build()
      .unwrap();

    // filter_ref accepts &str directly — no .to_string() needed
    let result = field.filter_ref("  HELLO  ");
    assert_eq!(result, "hello");
  }

  #[test]
  fn test_string_field_filter_ref_no_filters() {
    let field = FieldBuilder::<String>::default().build().unwrap();
    let result = field.filter_ref("unchanged");
    assert_eq!(result, "unchanged");
  }

  // ====================================================================
  // try_filter / try_filter_ref tests — Field<String>
  // ====================================================================

  #[test]
  fn test_string_field_try_filter_success() {
    let field = FieldBuilder::<String>::default()
      .try_filters(vec![TryFilterOp::TryCustom(Arc::new(|s: String| {
        Ok(s.to_uppercase())
      }))])
      .build()
      .unwrap();

    let result = field.try_filter("hello".to_string());
    assert_eq!(result.unwrap(), "HELLO");
  }

  #[test]
  fn test_string_field_try_filter_failure() {
    let field = FieldBuilder::<String>::default()
      .try_filters(vec![TryFilterOp::TryCustom(Arc::new(|s: String| {
        if s.is_empty() {
          Err(FilterError::new("empty after trim"))
        } else {
          Ok(s)
        }
      }))])
      .build()
      .unwrap();

    assert!(field.try_filter("hello".to_string()).is_ok());
    assert!(field.try_filter("".to_string()).is_err());
  }

  #[test]
  fn test_string_field_try_filter_ref() {
    let field = FieldBuilder::<String>::default()
      .try_filters(vec![TryFilterOp::Infallible(FilterOp::Lowercase)])
      .build()
      .unwrap();

    let result = field.try_filter_ref("HELLO");
    assert_eq!(result.unwrap(), "hello");
  }

  #[test]
  fn test_string_field_try_filter_none() {
    let field = FieldBuilder::<String>::default().build().unwrap();
    let result = field.try_filter("hello".to_string());
    assert_eq!(result.unwrap(), "hello");
  }

  #[test]
  fn test_string_field_sanitize_with_try_filters() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim])
      .try_filters(vec![TryFilterOp::TryCustom(Arc::new(|s: String| {
        if s.is_empty() {
          Err(FilterError::new("value must not be empty after trimming"))
        } else {
          Ok(s)
        }
      }))])
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    // Happy path: trim -> try_filter passes -> validation passes
    assert_eq!(field.sanitize("  hello  ".to_string()).unwrap(), "hello");

    // Try filter fails (empty after trim)
    let err = field.sanitize("     ".to_string()).unwrap_err();
    assert_eq!(err.len(), 1);
    assert!(err[0].message().contains("empty after trimming"));

    // Try filter passes but validation fails (too short)
    let err = field.sanitize("  hi  ".to_string()).unwrap_err();
    assert_eq!(err.len(), 1);
  }

  #[test]
  fn test_string_field_sanitize_try_filter_short_circuits() {
    let field = FieldBuilder::<String>::default()
      .try_filters(vec![
        TryFilterOp::TryCustom(Arc::new(|_| Err(FilterError::new("first fails")))),
        TryFilterOp::TryCustom(Arc::new(|_| {
          panic!("should not reach second filter");
        })),
      ])
      .build()
      .unwrap();

    let err = field.sanitize("hello".to_string()).unwrap_err();
    assert!(err[0].message().contains("first fails"));
  }

  // ====================================================================
  // Builder with try_filters
  // ====================================================================

  #[test]
  fn test_field_builder_defaults_include_try_filters() {
    let field = FieldBuilder::<String>::default().build().unwrap();
    assert!(field.try_filter.is_none());
  }

  #[test]
  fn test_field_builder_with_try_filters() {
    let field = FieldBuilder::<String>::default()
      .try_filters(vec![TryFilterOp::Infallible(FilterOp::Trim)])
      .build()
      .unwrap();

    assert_eq!(
      field.try_filter,
      Some(TryFilterOp::Chain(vec![TryFilterOp::Infallible(
        FilterOp::Trim
      )]))
    );
  }

  // ====================================================================
  // sanitize_ref tests — Field<String>
  // ====================================================================

  #[test]
  fn test_string_field_sanitize_ref() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim])
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    // Happy path: starts from &str
    assert_eq!(field.sanitize_ref("  hello  ").unwrap(), "hello");

    // Validation fails
    assert!(field.sanitize_ref("  hi  ").is_err());
  }

  #[test]
  fn test_string_field_sanitize_ref_with_try_filters() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim])
      .try_filters(vec![TryFilterOp::TryCustom(Arc::new(|s: String| {
        if s.is_empty() {
          Err(FilterError::new("empty after trim"))
        } else {
          Ok(s)
        }
      }))])
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    assert_eq!(field.sanitize_ref("  hello  ").unwrap(), "hello");
    assert!(field.sanitize_ref("     ").is_err()); // empty after trim
    assert!(field.sanitize_ref("  hi  ").is_err()); // too short
  }

  #[test]
  fn test_string_field_sanitize_ref_no_filters_no_rule() {
    let field = FieldBuilder::<String>::default().build().unwrap();
    assert_eq!(field.sanitize_ref("hello").unwrap(), "hello");
  }

  // ====================================================================
  // apply_locale tests
  // ====================================================================

  #[test]
  fn test_apply_locale_bakes_into_rule() {
    let mut field = FieldBuilder::<String>::default()
      .locale("es")
      .rule(Rule::Required)
      .build()
      .unwrap();

    assert!(field.locale.is_some());
    field.apply_locale();
    assert!(field.locale.is_none());
    // Rule still validates correctly
    assert!(field.validate_ref("").is_err());
    assert!(field.validate_ref("hello").is_ok());
  }

  #[test]
  fn test_apply_locale_no_op_without_locale() {
    let mut field = FieldBuilder::<String>::default()
      .rule(Rule::Required)
      .build()
      .unwrap();

    let rule_before = field.rule.clone();
    field.apply_locale();
    assert_eq!(field.rule, rule_before);
  }

  #[test]
  fn test_apply_locale_no_op_without_rule() {
    let mut field = FieldBuilder::<String>::default()
      .locale("es")
      .build()
      .unwrap();

    field.apply_locale();
    // locale preserved when rule is None
    assert!(field.locale.is_some());
    assert!(field.rule.is_none());
  }
}

#[cfg(test)]
mod scalar_field_tests {
  use super::*;
  use std::sync::Arc;

  #[test]
  fn test_integer_field_filter_validate_sanitize() {
    let field = FieldBuilder::<i64>::default()
      .filter(FilterOp::Clamp { min: 0, max: 150 })
      .rule(Rule::Min(18).and(Rule::Step(3)))
      .build()
      .unwrap();

    assert_eq!(field.filter(200), 150);
    assert_eq!(field.filter_ref(&-5), 0);
    assert!(field.validate_ref(&21).is_ok());
    assert!(field.validate(17).is_err());
    assert!(field.validate(20).is_err()); // not a multiple of 3
    assert_eq!(field.sanitize(200).unwrap(), 150);
    assert_eq!(field.sanitize_ref(&21).unwrap(), 21);
    assert!(field.sanitize(-5).is_err()); // clamped to 0, below Min(18)
  }

  #[test]
  fn test_integer_field_try_filter() {
    let field = FieldBuilder::<u8>::default()
      .try_filters(vec![
        FilterOp::Clamp { min: 1, max: 9 }.into(),
        TryFilterOp::TryCustom(Arc::new(|v: u8| {
          if v == 5 {
            Err(FilterError::new("five is not allowed"))
          } else {
            Ok(v * 2)
          }
        })),
      ])
      .build()
      .unwrap();

    assert_eq!(field.try_filter(200).unwrap(), 18);
    assert_eq!(field.try_filter_ref(&2).unwrap(), 4);
    let err = field.sanitize(5).unwrap_err();
    assert!(err[0].message().contains("five is not allowed"));
  }

  #[test]
  fn test_string_only_try_filter_on_scalar_field_errors() {
    let field = FieldBuilder::<i32>::default()
      .try_filter(TryFilterOp::ToInt)
      .build()
      .unwrap();
    assert!(field.try_filter(1).is_err());
  }

  #[test]
  fn test_float_field() {
    let field = FieldBuilder::<f64>::default()
      .filter(FilterOp::Clamp { min: 0.0, max: 1.0 })
      .rule(Rule::Range {
        min: 0.25,
        max: 1.0,
      })
      .build()
      .unwrap();

    assert_eq!(field.sanitize(7.5).unwrap(), 1.0);
    assert!(field.sanitize(0.1).is_err());
  }

  #[test]
  fn test_bool_and_char_fields() {
    let agreed = FieldBuilder::<bool>::default()
      .rule(Rule::Custom(Arc::new(|v: &bool| {
        if *v {
          Ok(())
        } else {
          Err(Violation::value_missing())
        }
      })))
      .build()
      .unwrap();
    assert!(agreed.validate(true).is_ok());
    assert!(agreed.sanitize(false).is_err());

    let grade = FieldBuilder::<char>::default()
      .filter(FilterOp::Custom(Arc::new(|c: char| c.to_ascii_uppercase())))
      .rule(Rule::Range { min: 'A', max: 'F' })
      .build()
      .unwrap();
    assert_eq!(grade.sanitize('b').unwrap(), 'B');
    assert!(grade.validate_ref(&'z').is_err());
  }

  #[test]
  fn test_scalar_field_without_rule_or_filter_passes_through() {
    let field = FieldBuilder::<usize>::default().build().unwrap();
    assert_eq!(field.sanitize(7).unwrap(), 7);
    assert_eq!(field.try_filter_ref(&7).unwrap(), 7);
  }

  #[test]
  fn test_scalar_field_locale_applies() {
    let field = FieldBuilder::<i32>::default()
      .locale("es")
      .rule(Rule::Max(3))
      .build()
      .unwrap();
    assert!(field.validate(4).is_err());
    assert!(field.validate(3).is_ok());
  }

  #[test]
  fn test_scalar_field_serde_round_trip() {
    let field = FieldBuilder::<i64>::default()
      .rule(Rule::Min(1))
      .filter(FilterOp::Clamp { min: 0, max: 10 })
      .build()
      .unwrap();
    let json = serde_json::to_string(&field).unwrap();
    let back: Field<i64> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, field);
    assert_eq!(back.sanitize(99).unwrap(), 10);
  }
}

#[cfg(test)]
mod builder_filter_tests {
  use super::*;

  #[test]
  fn test_singular_setters_store_op_without_chain() {
    let field = FieldBuilder::<String>::default()
      .rule(Rule::Required)
      .filter(FilterOp::Trim)
      .try_filter(TryFilterOp::ToInt)
      .build()
      .unwrap();
    assert_eq!(field.rule, Some(Rule::Required));
    assert_eq!(field.filter, Some(FilterOp::Trim));
    assert_eq!(field.try_filter, Some(TryFilterOp::ToInt));
    assert_eq!(field.sanitize("  042 ".to_string()).unwrap(), "42");
    assert!(field.sanitize("  x ".to_string()).is_err());
  }

  #[test]
  fn test_plural_setters_wrap_in_all_and_chain() {
    let field = FieldBuilder::<String>::default()
      .rules(vec![Rule::Required, Rule::MinLength(3)])
      .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
      .try_filters(vec![TryFilterOp::UrlDecode, TryFilterOp::ToInt])
      .build()
      .unwrap();
    assert_eq!(
      field.rule,
      Some(Rule::All(vec![Rule::Required, Rule::MinLength(3)]))
    );
    assert_eq!(
      field.filter,
      Some(FilterOp::Chain(vec![FilterOp::Trim, FilterOp::Lowercase]))
    );
    assert_eq!(
      field.try_filter,
      Some(TryFilterOp::Chain(vec![
        TryFilterOp::UrlDecode,
        TryFilterOp::ToInt
      ]))
    );
  }

  #[test]
  fn test_rules_behaves_like_and() {
    let listed = FieldBuilder::<String>::default()
      .rules(vec![Rule::Required, Rule::MinLength(3)])
      .build()
      .unwrap();
    let composed = FieldBuilder::<String>::default()
      .rule(Rule::Required.and(Rule::MinLength(3)))
      .build()
      .unwrap();
    assert_eq!(listed, composed);
    for input in ["", "ab", "abc"] {
      assert_eq!(listed.validate_ref(input), composed.validate_ref(input));
    }
  }

  #[test]
  fn test_filter_matches_filters() {
    let composed = FieldBuilder::<String>::default()
      .filter(FilterOp::Trim.then(FilterOp::Lowercase))
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();
    let listed = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Trim, FilterOp::Lowercase])
      .rule(Rule::MinLength(3))
      .build()
      .unwrap();

    assert_eq!(composed, listed);
    for input in ["  HELLO  ", "hello", "  A ", ""] {
      assert_eq!(
        composed.sanitize(input.to_string()),
        listed.sanitize(input.to_string())
      );
      assert_eq!(composed.filter_ref(input), listed.filter_ref(input));
    }
  }

  #[test]
  fn test_later_setter_replaces_earlier() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![FilterOp::Uppercase])
      .filter(FilterOp::Trim)
      .build()
      .unwrap();
    assert_eq!(field.filter_ref(" a "), "a");
  }

  #[test]
  fn test_nested_chain_steps_all_apply() {
    let field = FieldBuilder::<String>::default()
      .filters(vec![
        FilterOp::Trim,
        FilterOp::Lowercase.then(FilterOp::Truncate { max_length: 2 }),
      ])
      .build()
      .unwrap();
    assert_eq!(field.filter("  HELLO ".to_string()), "he");
  }

  #[test]
  fn test_try_filter_composed_and_short_circuit() {
    let field = FieldBuilder::<String>::default()
      .try_filter(FilterOp::Trim.try_then(TryFilterOp::ToInt))
      .build()
      .unwrap();
    assert_eq!(field.sanitize("  +7 ".to_string()).unwrap(), "7");
    assert_eq!(field.try_filter_ref("  +7 ").unwrap(), "7");
    assert!(field.sanitize("seven".to_string()).is_err());
  }

  #[test]
  fn test_try_filter_accepts_filter_op() {
    let field = FieldBuilder::<String>::default()
      .try_filter(FilterOp::Uppercase)
      .build()
      .unwrap();
    assert_eq!(field.try_filter("a".to_string()).unwrap(), "A");
  }

  #[test]
  fn test_serde_round_trip_single_and_chain() {
    let field = FieldBuilder::<String>::default()
      .filter(FilterOp::Trim)
      .try_filters(vec![TryFilterOp::ToInt])
      .build()
      .unwrap();
    let json = serde_json::to_value(&field).unwrap();
    assert_eq!(json["filter"], serde_json::json!({ "type": "Trim" }));
    assert_eq!(
      json["try_filter"],
      serde_json::json!({ "type": "Chain", "config": [{ "type": "ToInt" }] })
    );
    let back: Field<String> = serde_json::from_value(json).unwrap();
    assert_eq!(back, field);
  }
}
