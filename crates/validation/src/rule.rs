//! # Rule Enum - Composable Validation Rules
//!
//! This module provides a serializable, composable validation rule system based on
//! the `Rule<T>` enum. Rules can be combined using tree composition (`All`, `Any`, `Not`, `When`)
//! and support both built-in validation types and custom closures.
//!
//! ## Design Philosophy
//!
//! - **Serialization-friendly**: Most variants are JSON/YAML serializable via serde
//! - **Composable**: Rules can be combined with `and()`, `or()`, `not()`, `when()` combinators
//! - **Type-safe**: Strongly typed with generic parameter `T`
//!
//! ## Example
//!
//! ```rust
//! use walrs_validation::rule::{Rule, Condition};
//!
//! // Simple rules
//! let min_length = Rule::<str>::MinLength(3);
//! let max_length = Rule::<str>::MaxLength(50);
//!
//! // Composed rule using combinators
//! let length_rule = min_length.and(max_length);
//!
//! // Conditional rule
//! let conditional = Rule::<str>::When {
//!     condition: Condition::IsNotEmpty,
//!     then_rule: Box::new(Rule::MinLength(5)),
//!     else_rule: None,
//! };
//! ```

use serde::{Deserialize, Serialize};
use std::borrow::Borrow;
use std::fmt::{self, Debug};
use std::sync::Arc;

#[cfg(feature = "async")]
use std::pin::Pin;

use crate::options::{
  DateOptions, DateRangeOptions, EmailOptions, HostnameOptions, IpOptions, UriOptions, UrlOptions,
};
use crate::traits::IsEmpty;
use crate::{Message, MessageContext, Violation};

// ============================================================================
// CompiledPattern — pre-compiled regex wrapper
// ============================================================================

/// A pre-compiled regex pattern for use in `Rule::Pattern` and `Condition::Matches`.
///
/// Wraps a [`regex::Regex`] so that the pattern is compiled once at construction
/// time rather than on every validation call. Implements `Serialize`/`Deserialize`
/// as a plain pattern string for backward-compatible JSON/YAML configs.
///
/// # Construction
///
/// ```rust
/// use walrs_validation::CompiledPattern;
///
/// // From &str (fallible)
/// let cp = CompiledPattern::try_from(r"^\d+$").unwrap();
///
/// // From String
/// let cp = CompiledPattern::try_from(String::from(r"^\d+$")).unwrap();
/// ```
#[derive(Clone)]
pub struct CompiledPattern(pub regex::Regex);

impl CompiledPattern {
  /// Returns the pattern string.
  pub fn as_str(&self) -> &str {
    self.0.as_str()
  }
}

impl Debug for CompiledPattern {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_tuple("CompiledPattern")
      .field(&self.0.as_str())
      .finish()
  }
}

impl PartialEq for CompiledPattern {
  fn eq(&self, other: &Self) -> bool {
    self.0.as_str() == other.0.as_str()
  }
}

impl TryFrom<&str> for CompiledPattern {
  type Error = regex::Error;

  fn try_from(pattern: &str) -> Result<Self, Self::Error> {
    regex::Regex::new(pattern).map(CompiledPattern)
  }
}

impl std::str::FromStr for CompiledPattern {
  type Err = regex::Error;

  fn from_str(pattern: &str) -> Result<Self, Self::Err> {
    Self::try_from(pattern)
  }
}

impl TryFrom<String> for CompiledPattern {
  type Error = regex::Error;

  fn try_from(pattern: String) -> Result<Self, Self::Error> {
    regex::Regex::new(&pattern).map(CompiledPattern)
  }
}

impl Serialize for CompiledPattern {
  fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(self.0.as_str())
  }
}

impl<'de> Deserialize<'de> for CompiledPattern {
  fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let pattern = String::deserialize(deserializer)?;
    regex::Regex::new(&pattern)
      .map(CompiledPattern)
      .map_err(serde::de::Error::custom)
  }
}

// ============================================================================
// Result Types
// ============================================================================

/// Result of applying a rule to a value.
pub type RuleResult = Result<(), Violation>;

/// Type alias for the async custom validation function pointer used by `Rule::CustomAsync`.
#[cfg(feature = "async")]
pub type CustomAsyncFn<T> = Arc<
  dyn Fn(&T) -> Pin<Box<dyn std::future::Future<Output = RuleResult> + Send + '_>> + Send + Sync,
>;

// ============================================================================
// Condition Enum
// ============================================================================

/// Conditions for `When` rules.
///
/// Conditions determine whether the `then_rule` or `else_rule` of a `When` rule
/// should be applied. Most variants are serializable for config-driven validation.
///
/// `T` is the borrowed form of the value (`str` for strings); comparison
/// operands are stored in its owned form (`String`).
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
#[serde(bound(
  serialize = "T::Owned: Serialize",
  deserialize = "T::Owned: Deserialize<'de>"
))]
pub enum Condition<T: ?Sized + ToOwned> {
  /// Value is empty (for strings: empty or whitespace-only)
  IsEmpty,

  /// Value is not empty
  IsNotEmpty,

  /// Value equals the specified value
  Equals(T::Owned),

  /// Value is greater than the specified value
  GreaterThan(T::Owned),

  /// Value is less than the specified value
  LessThan(T::Owned),

  /// Value matches a regex pattern (pre-compiled)
  Matches(CompiledPattern),

  /// Custom condition function (not serializable)
  #[serde(skip)]
  Custom(Arc<dyn Fn(&T) -> bool + Send + Sync>),
}

impl<T: ?Sized + ToOwned> Clone for Condition<T>
where
  T::Owned: Clone,
{
  fn clone(&self) -> Self {
    match self {
      Self::IsEmpty => Self::IsEmpty,
      Self::IsNotEmpty => Self::IsNotEmpty,
      Self::Equals(v) => Self::Equals(v.clone()),
      Self::GreaterThan(v) => Self::GreaterThan(v.clone()),
      Self::LessThan(v) => Self::LessThan(v.clone()),
      Self::Matches(cp) => Self::Matches(cp.clone()),
      Self::Custom(f) => Self::Custom(Arc::clone(f)),
    }
  }
}

impl<T: ?Sized + ToOwned> Debug for Condition<T>
where
  T::Owned: Debug,
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::IsEmpty => write!(f, "IsEmpty"),
      Self::IsNotEmpty => write!(f, "IsNotEmpty"),
      Self::Equals(v) => f.debug_tuple("Equals").field(v).finish(),
      Self::GreaterThan(v) => f.debug_tuple("GreaterThan").field(v).finish(),
      Self::LessThan(v) => f.debug_tuple("LessThan").field(v).finish(),
      Self::Matches(cp) => f.debug_tuple("Matches").field(&cp.as_str()).finish(),
      Self::Custom(_) => write!(f, "Custom(<fn>)"),
    }
  }
}

impl<T: ?Sized + ToOwned> PartialEq for Condition<T>
where
  T::Owned: PartialEq,
{
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::IsEmpty, Self::IsEmpty) => true,
      (Self::IsNotEmpty, Self::IsNotEmpty) => true,
      (Self::Equals(a), Self::Equals(b)) => a == b,
      (Self::GreaterThan(a), Self::GreaterThan(b)) => a == b,
      (Self::LessThan(a), Self::LessThan(b)) => a == b,
      (Self::Matches(a), Self::Matches(b)) => a == b,
      // Custom conditions are never equal (function pointer comparison is not meaningful)
      (Self::Custom(_), Self::Custom(_)) => false,
      _ => false,
    }
  }
}

// ============================================================================
// Condition Evaluation
// ============================================================================

impl<T: ?Sized + ToOwned + PartialEq + PartialOrd> Condition<T> {
  /// Evaluates the condition against a value.
  ///
  /// Returns `true` if the condition is satisfied.
  pub fn evaluate(&self, value: &T) -> bool
  where
    T: IsEmpty,
  {
    match self {
      Condition::IsEmpty => value.is_empty(),
      Condition::IsNotEmpty => !value.is_empty(),
      Condition::Equals(expected) => value == expected.borrow(),
      Condition::GreaterThan(threshold) => value > threshold.borrow(),
      Condition::LessThan(threshold) => value < threshold.borrow(),
      Condition::Matches(_cp) => {
        // For Matches, we need string conversion - handled in specialized impl
        false
      }
      Condition::Custom(f) => f(value),
    }
  }
}

impl Condition<str> {
  /// Evaluates the condition against a string value, with regex support for `Matches`.
  pub fn evaluate_str(&self, value: &str) -> bool {
    match self {
      Condition::IsEmpty => value.trim().is_empty(),
      Condition::IsNotEmpty => !value.trim().is_empty(),
      Condition::Equals(expected) => value == expected,
      Condition::GreaterThan(threshold) => value > threshold.as_str(),
      Condition::LessThan(threshold) => value < threshold.as_str(),
      Condition::Matches(cp) => cp.0.is_match(value),
      Condition::Custom(f) => f(value),
    }
  }
}

// ============================================================================
// Rule Enum
// ============================================================================

/// A composable validation rule.
///
/// `Rule<T>` represents validation logic as data, enabling:
/// - Serialization to/from JSON/YAML for config-driven validation
/// - Tree-based composition with `All`, `Any`, `Not`, `When`
/// - Custom validation via closures
///
/// # Type Parameter
///
/// - `T`: The borrowed form of the value being validated: `str` for strings,
///   or the type itself for `Clone` types such as `i32`. Operands (`Min`,
///   `Equals`, ...) are stored in the owned form, `T::Owned` (`String` for
///   `str`), while custom functions and message providers receive `&T`.
///
/// # Serialization
///
/// Most variants are serializable. The `Custom` and `Ref` variants are skipped
/// during serialization as they contain non-serializable data (closures or
/// runtime-resolved references).
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "lowercase")]
#[serde(bound(
  serialize = "T::Owned: Serialize",
  deserialize = "T::Owned: Deserialize<'de>"
))]
pub enum Rule<T: ?Sized + ToOwned> {
  // ---- Presence ----
  /// Value must be present (non-empty)
  Required,

  // ---- Length Rules ----
  /// Minimum length constraint
  MinLength(usize),

  /// Maximum length constraint
  MaxLength(usize),

  /// Exact length constraint
  ExactLength(usize),

  // ---- String Rules ----
  /// Regex pattern match (pre-compiled at construction time)
  Pattern(CompiledPattern),

  /// Email format validation with configurable options.
  Email(EmailOptions),

  /// URL format validation with configurable options.
  Url(UrlOptions),

  /// URI format validation with configurable options.
  Uri(UriOptions),

  /// IP address validation with configurable options.
  Ip(IpOptions),

  /// Hostname validation with configurable options.
  Hostname(HostnameOptions),

  // ---- Date Rules ----
  /// Date format validation (validates that a string is a parseable date).
  Date(DateOptions),

  /// Date range validation (validates that a date falls within a range).
  DateRange(DateRangeOptions),

  // ---- Numeric Rules ----
  /// Minimum value constraint
  Min(T::Owned),

  /// Maximum value constraint
  Max(T::Owned),

  /// Range constraint (inclusive)
  Range {
    /// Minimum value (inclusive)
    min: T::Owned,
    /// Maximum value (inclusive)
    max: T::Owned,
  },

  /// Step constraint (value must be divisible by step)
  Step(T::Owned),

  // ---- Comparison ----
  /// Value must equal the specified value
  Equals(T::Owned),

  /// Value must be one of the specified values
  OneOf(Vec<T::Owned>),

  // ---- Composite Rules (Tree Structure) ----
  /// All rules must pass (AND logic)
  All(Vec<Rule<T>>),

  /// At least one rule must pass (OR logic)
  Any(Vec<Rule<T>>),

  /// Negation - rule must NOT pass
  Not(Box<Rule<T>>),

  /// Conditional validation
  When {
    /// Condition to evaluate
    condition: Condition<T>,
    /// Rule to apply if condition is true
    then_rule: Box<Rule<T>>,
    /// Rule to apply if condition is false (optional)
    else_rule: Option<Box<Rule<T>>>,
  },

  // ---- Custom ----
  /// Custom validation function (not serializable)
  #[serde(skip)]
  Custom(Arc<dyn Fn(&T) -> RuleResult + Send + Sync>),

  /// Async custom validation function (not serializable).
  ///
  /// The closure returns a pinned, boxed future for type-erased async validation.
  /// Use `Rule::custom_async()` to construct this variant.
  #[cfg(feature = "async")]
  #[serde(skip)]
  CustomAsync(CustomAsyncFn<T>),

  /// Reference to a named rule (left to userland code)
  #[serde(skip)]
  Ref(String),

  /// Wraps another rule with a custom error message and optional locale.
  ///
  /// When the inner rule fails, the custom message is used instead of
  /// the default message. The optional locale is passed to the message
  /// provider for internationalization support.
  #[serde(skip)]
  WithMessage {
    /// The wrapped rule
    rule: Box<Rule<T>>,
    /// The custom message to use on failure (None = pass through inner message)
    message: Option<Message<T>>,
    /// Optional locale for i18n support (e.g., "es", "en-US", "fr", etc.)
    locale: Option<String>,
  },
}

impl<T: ?Sized + ToOwned> Clone for Rule<T>
where
  T::Owned: Clone,
{
  fn clone(&self) -> Self {
    match self {
      Self::Required => Self::Required,
      Self::MinLength(n) => Self::MinLength(*n),
      Self::MaxLength(n) => Self::MaxLength(*n),
      Self::ExactLength(n) => Self::ExactLength(*n),
      Self::Pattern(cp) => Self::Pattern(cp.clone()),
      Self::Email(opts) => Self::Email(opts.clone()),
      Self::Url(opts) => Self::Url(opts.clone()),
      Self::Uri(opts) => Self::Uri(opts.clone()),
      Self::Ip(opts) => Self::Ip(opts.clone()),
      Self::Hostname(opts) => Self::Hostname(opts.clone()),
      Self::Date(opts) => Self::Date(opts.clone()),
      Self::DateRange(opts) => Self::DateRange(opts.clone()),
      Self::Min(v) => Self::Min(v.clone()),
      Self::Max(v) => Self::Max(v.clone()),
      Self::Range { min, max } => Self::Range {
        min: min.clone(),
        max: max.clone(),
      },
      Self::Step(v) => Self::Step(v.clone()),
      Self::Equals(v) => Self::Equals(v.clone()),
      Self::OneOf(vs) => Self::OneOf(vs.clone()),
      Self::All(rules) => Self::All(rules.clone()),
      Self::Any(rules) => Self::Any(rules.clone()),
      Self::Not(rule) => Self::Not(rule.clone()),
      Self::When {
        condition,
        then_rule,
        else_rule,
      } => Self::When {
        condition: condition.clone(),
        then_rule: then_rule.clone(),
        else_rule: else_rule.clone(),
      },
      Self::Custom(f) => Self::Custom(Arc::clone(f)),
      #[cfg(feature = "async")]
      Self::CustomAsync(f) => Self::CustomAsync(Arc::clone(f)),
      Self::Ref(name) => Self::Ref(name.clone()),
      Self::WithMessage {
        rule,
        message,
        locale,
      } => Self::WithMessage {
        rule: rule.clone(),
        message: message.clone(),
        locale: locale.clone(),
      },
    }
  }
}

impl<T: ?Sized + ToOwned> Debug for Rule<T>
where
  T::Owned: Debug,
{
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Required => write!(f, "Required"),
      Self::MinLength(n) => f.debug_tuple("MinLength").field(n).finish(),
      Self::MaxLength(n) => f.debug_tuple("MaxLength").field(n).finish(),
      Self::ExactLength(n) => f.debug_tuple("ExactLength").field(n).finish(),
      Self::Pattern(cp) => f.debug_tuple("Pattern").field(&cp.as_str()).finish(),
      Self::Email(opts) => f.debug_tuple("Email").field(opts).finish(),
      Self::Url(opts) => f.debug_tuple("Url").field(opts).finish(),
      Self::Uri(opts) => f.debug_tuple("Uri").field(opts).finish(),
      Self::Ip(opts) => f.debug_tuple("Ip").field(opts).finish(),
      Self::Hostname(opts) => f.debug_tuple("Hostname").field(opts).finish(),
      Self::Date(opts) => f.debug_tuple("Date").field(opts).finish(),
      Self::DateRange(opts) => f.debug_tuple("DateRange").field(opts).finish(),
      Self::Min(v) => f.debug_tuple("Min").field(v).finish(),
      Self::Max(v) => f.debug_tuple("Max").field(v).finish(),
      Self::Range { min, max } => f
        .debug_struct("Range")
        .field("min", min)
        .field("max", max)
        .finish(),
      Self::Step(v) => f.debug_tuple("Step").field(v).finish(),
      Self::Equals(v) => f.debug_tuple("Equals").field(v).finish(),
      Self::OneOf(vs) => f.debug_tuple("OneOf").field(vs).finish(),
      Self::All(rules) => f.debug_tuple("All").field(rules).finish(),
      Self::Any(rules) => f.debug_tuple("Any").field(rules).finish(),
      Self::Not(rule) => f.debug_tuple("Not").field(rule).finish(),
      Self::When {
        condition,
        then_rule,
        else_rule,
      } => f
        .debug_struct("When")
        .field("condition", condition)
        .field("then_rule", then_rule)
        .field("else_rule", else_rule)
        .finish(),
      Self::Custom(_) => write!(f, "Custom(<fn>)"),
      #[cfg(feature = "async")]
      Self::CustomAsync(_) => write!(f, "CustomAsync(<async fn>)"),
      Self::Ref(name) => f.debug_tuple("Ref").field(name).finish(),
      Self::WithMessage {
        rule,
        message,
        locale,
      } => f
        .debug_struct("WithMessage")
        .field("rule", rule)
        .field("message", message)
        .field("locale", locale)
        .finish(),
    }
  }
}

impl<T: ?Sized + ToOwned> PartialEq for Rule<T>
where
  T::Owned: PartialEq,
{
  fn eq(&self, other: &Self) -> bool {
    match (self, other) {
      (Self::Required, Self::Required) => true,
      (Self::MinLength(a), Self::MinLength(b)) => a == b,
      (Self::MaxLength(a), Self::MaxLength(b)) => a == b,
      (Self::ExactLength(a), Self::ExactLength(b)) => a == b,
      (Self::Pattern(a), Self::Pattern(b)) => a == b,
      (Self::Email(a), Self::Email(b)) => a == b,
      (Self::Url(a), Self::Url(b)) => a == b,
      (Self::Uri(a), Self::Uri(b)) => a == b,
      (Self::Ip(a), Self::Ip(b)) => a == b,
      (Self::Hostname(a), Self::Hostname(b)) => a == b,
      (Self::Date(a), Self::Date(b)) => a == b,
      (Self::DateRange(a), Self::DateRange(b)) => a == b,
      (Self::Min(a), Self::Min(b)) => a == b,
      (Self::Max(a), Self::Max(b)) => a == b,
      (Self::Range { min: a1, max: a2 }, Self::Range { min: b1, max: b2 }) => a1 == b1 && a2 == b2,
      (Self::Step(a), Self::Step(b)) => a == b,
      (Self::Equals(a), Self::Equals(b)) => a == b,
      (Self::OneOf(a), Self::OneOf(b)) => a == b,
      (Self::All(a), Self::All(b)) => a == b,
      (Self::Any(a), Self::Any(b)) => a == b,
      (Self::Not(a), Self::Not(b)) => a == b,
      (
        Self::When {
          condition: c1,
          then_rule: t1,
          else_rule: e1,
        },
        Self::When {
          condition: c2,
          then_rule: t2,
          else_rule: e2,
        },
      ) => c1 == c2 && t1 == t2 && e1 == e2,
      (Self::Ref(a), Self::Ref(b)) => a == b,
      (
        Self::WithMessage {
          rule: r1,
          message: m1,
          locale: l1,
        },
        Self::WithMessage {
          rule: r2,
          message: m2,
          locale: l2,
        },
      ) => r1 == r2 && m1 == m2 && l1 == l2,
      // Custom rules are never equal
      (Self::Custom(_), Self::Custom(_)) => false,
      // Async custom rules are never equal
      #[cfg(feature = "async")]
      (Self::CustomAsync(_), Self::CustomAsync(_)) => false,
      _ => false,
    }
  }
}

// ============================================================================
// Rule Combinators
// ============================================================================

impl<T: ?Sized + ToOwned> Rule<T> {
  /// Returns `true` if this rule requires a value to be present.
  ///
  /// This is used by `validate_option*` methods to determine if `None` should fail.
  /// Returns `true` for `Required` rules, or `All` rules containing `Required`.
  pub fn requires_value(&self) -> bool {
    match self {
      Rule::Required => true,
      Rule::All(rules) => rules.iter().any(|r| r.requires_value()),
      Rule::WithMessage { rule, .. } => rule.requires_value(),
      _ => false,
    }
  }

  /// Combines this rule with another using AND logic.
  ///
  /// Both rules must pass for the combined rule to pass.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::MinLength(3).and(Rule::MaxLength(10));
  /// ```
  pub fn and(self, other: Rule<T>) -> Rule<T> {
    match self {
      Rule::All(mut rules) => {
        rules.push(other);
        Rule::All(rules)
      }
      _ => Rule::All(vec![self, other]),
    }
  }

  /// Combines this rule with another using OR logic.
  ///
  /// At least one rule must pass for the combined rule to pass.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::Email(Default::default()).or(Rule::Url(Default::default()));
  /// ```
  pub fn or(self, other: Rule<T>) -> Rule<T> {
    match self {
      Rule::Any(mut rules) => {
        rules.push(other);
        Rule::Any(rules)
      }
      _ => Rule::Any(vec![self, other]),
    }
  }

  /// Negates this rule.
  ///
  /// The negated rule passes when the original rule fails.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let not_empty = Rule::<str>::MinLength(1);
  /// let is_empty = not_empty.not();
  /// ```
  #[allow(clippy::should_implement_trait)]
  pub fn not(self) -> Rule<T> {
    Rule::Not(Box::new(self))
  }

  /// Creates a conditional rule.
  ///
  /// The rule is only applied when the condition is true.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::{Rule, Condition};
  ///
  /// let rule = Rule::<str>::MinLength(8)
  ///     .when(Condition::IsNotEmpty);
  /// ```
  pub fn when(self, condition: Condition<T>) -> Rule<T> {
    Rule::When {
      condition,
      then_rule: Box::new(self),
      else_rule: None,
    }
  }

  /// Creates a conditional rule with else branch.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::{Rule, Condition};
  ///
  /// let rule = Rule::<i32>::Min(0)
  ///     .when_else(
  ///         Condition::GreaterThan(0),
  ///         Rule::Max(100),  // else rule
  ///     );
  /// ```
  pub fn when_else(self, condition: Condition<T>, else_rule: Rule<T>) -> Rule<T> {
    Rule::When {
      condition,
      then_rule: Box::new(self),
      else_rule: Some(Box::new(else_rule)),
    }
  }

  /// Creates a custom rule from a closure.
  ///
  /// # Example
  ///
  /// ```rust
  /// use std::sync::Arc;
  /// use walrs_validation::rule::Rule;
  /// use walrs_validation::{Violation, ViolationType};
  ///
  /// let is_even = Rule::<i32>::custom(Arc::new(|value: &i32| {
  ///     if value % 2 == 0 {
  ///         Ok(())
  ///     } else {
  ///         Err(Violation::new(ViolationType::CustomError, "Value must be even."))
  ///     }
  /// }));
  /// ```
  pub fn custom(f: Arc<dyn Fn(&T) -> RuleResult + Send + Sync>) -> Rule<T> {
    Rule::Custom(f)
  }

  /// Creates an async custom rule from a closure that returns a future.
  ///
  /// # Example
  ///
  /// ```rust,ignore
  /// use std::sync::Arc;
  /// use walrs_validation::rule::Rule;
  /// use walrs_validation::{Violation, ViolationType};
  ///
  /// let check_unique = Rule::<str>::custom_async(Arc::new(|value: &str| {
  ///     let value = value.clone();
  ///     Box::pin(async move {
  ///         // Simulate an async database lookup
  ///         if value == "taken" {
  ///             Err(Violation::new(ViolationType::CustomError, "Username already taken."))
  ///         } else {
  ///             Ok(())
  ///         }
  ///     })
  /// }));
  /// ```
  #[cfg(feature = "async")]
  pub fn custom_async(f: CustomAsyncFn<T>) -> Rule<T> {
    Rule::CustomAsync(f)
  }

  /// Creates a reference to a named rule.
  ///
  /// Named rules are resolved at runtime from a rule registry.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::rule_ref("password_strength");
  /// ```
  pub fn rule_ref(name: impl Into<String>) -> Rule<T> {
    Rule::Ref(name.into())
  }

  /// Attaches a static custom error message to this rule.
  ///
  /// When validation fails, the custom message is used instead of
  /// the default message generated by the rule.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::MinLength(8)
  ///     .with_message("Password must be at least 8 characters.");
  /// ```
  pub fn with_message(self, msg: impl Into<String>) -> Rule<T> {
    Rule::WithMessage {
      rule: Box::new(self),
      message: Some(Message::Static(msg.into())),
      locale: None,
    }
  }

  /// Attaches a dynamic message provider to this rule.
  ///
  /// The closure receives a `MessageContext` containing the value being validated
  /// and rule parameters, enabling rich interpolated error messages.
  /// An optional `locale` can be provided for internationalization support.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<i32>::Min(0)
  ///     .with_message_provider(|ctx| format!("Value {} must be non-negative.", ctx.value), None);
  ///
  /// let rule_es = Rule::<str>::MinLength(3)
  ///     .with_message_provider(|ctx| {
  ///         match ctx.locale {
  ///             Some("es") => format!("Mínimo 3 caracteres"),
  ///             _ => format!("Minimum 3 characters"),
  ///         }
  ///     }, Some("es"));
  /// ```
  pub fn with_message_provider<F>(self, f: F, locale: Option<&str>) -> Rule<T>
  where
    F: Fn(&MessageContext<T>) -> String + Send + Sync + 'static,
  {
    Rule::WithMessage {
      rule: Box::new(self),
      message: Some(Message::Provider(Arc::new(f))),
      locale: locale.map(String::from),
    }
  }

  /// Attaches a locale to this rule for internationalized error messages.
  ///
  /// If this rule is already a `WithMessage` variant, updates its locale.
  /// Otherwise wraps the rule in a `WithMessage` with `None` message
  /// (which will pass through the inner rule's violation message) and the given locale.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::MinLength(3)
  ///     .with_message_provider(|ctx| {
  ///         match ctx.locale {
  ///             Some("es") => format!("Mínimo 3 caracteres"),
  ///             _ => format!("Minimum 3 characters"),
  ///         }
  ///     }, None)
  ///     .with_locale("es");
  /// ```
  pub fn with_locale(self, locale: impl Into<String>) -> Rule<T> {
    let locale_str = locale.into();
    match self {
      Rule::WithMessage { rule, message, .. } => Rule::WithMessage {
        rule,
        message,
        locale: Some(locale_str),
      },
      other => Rule::WithMessage {
        rule: Box::new(other),
        message: None,
        locale: Some(locale_str),
      },
    }
  }

  /// Borrows this rule together with a default locale for its messages.
  ///
  /// The returned [`LocalizedRule`] validates like the rule itself, with
  /// `locale` reaching every message provider that has no locale of its own
  /// (one set through [`with_locale`](Self::with_locale) or
  /// [`with_message_provider`](Self::with_message_provider) still wins).
  /// Unlike `with_locale`, nothing is cloned or rebuilt, so the locale can be
  /// chosen per call.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::{Rule, ValidateRef};
  ///
  /// let rule = Rule::<str>::MinLength(3).with_message_provider(
  ///     |ctx| match ctx.locale {
  ///         Some("es") => "Mínimo 3 caracteres".to_string(),
  ///         _ => "Minimum 3 characters".to_string(),
  ///     },
  ///     None,
  /// );
  ///
  /// let err = rule.localized(Some("es")).validate_ref("ab").unwrap_err();
  /// assert_eq!(err.message(), "Mínimo 3 caracteres");
  ///
  /// let err = rule.localized(None).validate_ref("ab").unwrap_err();
  /// assert_eq!(err.message(), "Minimum 3 characters");
  /// ```
  pub fn localized<'a>(&'a self, locale: Option<&'a str>) -> LocalizedRule<'a, T> {
    LocalizedRule { rule: self, locale }
  }
}

/// A [`Rule`] borrowed together with a default locale for its messages.
///
/// Created by [`Rule::localized`]. Implements the same `ValidateRef*` traits
/// as the rule it borrows.
pub struct LocalizedRule<'a, T: ?Sized + ToOwned> {
  pub(crate) rule: &'a Rule<T>,
  pub(crate) locale: Option<&'a str>,
}

// ============================================================================
// Rule Constructors (Convenience Methods)
// ============================================================================

impl<T: ?Sized + ToOwned> Rule<T> {
  /// Creates a `Required` rule.
  pub fn required() -> Rule<T> {
    Rule::Required
  }

  /// Creates a `MinLength` rule.
  pub fn min_length(len: usize) -> Rule<T> {
    Rule::MinLength(len)
  }

  /// Creates a `MaxLength` rule.
  pub fn max_length(len: usize) -> Rule<T> {
    Rule::MaxLength(len)
  }

  /// Creates an `ExactLength` rule.
  pub fn exact_length(len: usize) -> Rule<T> {
    Rule::ExactLength(len)
  }

  /// Creates a `Pattern` rule by compiling the given regex pattern.
  ///
  /// Returns `Err(regex::Error)` if the pattern is invalid.
  ///
  /// # Example
  ///
  /// ```rust
  /// use walrs_validation::rule::Rule;
  ///
  /// let rule = Rule::<str>::pattern(r"^\d+$").unwrap();
  /// ```
  pub fn pattern(pattern: impl AsRef<str>) -> Result<Rule<T>, regex::Error> {
    CompiledPattern::try_from(pattern.as_ref()).map(Rule::Pattern)
  }

  /// Creates an `Email` rule with the given options.
  pub fn email(options: EmailOptions) -> Rule<T> {
    Rule::Email(options)
  }

  /// Creates a `Url` rule with the given options.
  pub fn url(options: UrlOptions) -> Rule<T> {
    Rule::Url(options)
  }

  /// Creates a `Uri` rule with the given options.
  pub fn uri(options: UriOptions) -> Rule<T> {
    Rule::Uri(options)
  }

  /// Creates an `Ip` rule with the given options.
  pub fn ip(options: IpOptions) -> Rule<T> {
    Rule::Ip(options)
  }

  /// Creates a `Hostname` rule with the given options.
  pub fn hostname(options: HostnameOptions) -> Rule<T> {
    Rule::Hostname(options)
  }

  /// Creates a `Date` rule with the given options.
  pub fn date(options: DateOptions) -> Rule<T> {
    Rule::Date(options)
  }

  /// Creates a `DateRange` rule with the given options.
  pub fn date_range(options: DateRangeOptions) -> Rule<T> {
    Rule::DateRange(options)
  }

  /// Creates a `Min` rule.
  pub fn min(value: T::Owned) -> Rule<T> {
    Rule::Min(value)
  }

  /// Creates a `Max` rule.
  pub fn max(value: T::Owned) -> Rule<T> {
    Rule::Max(value)
  }

  /// Creates a `Range` rule.
  pub fn range(min: T::Owned, max: T::Owned) -> Rule<T> {
    Rule::Range { min, max }
  }

  /// Creates a `Step` rule.
  pub fn step(value: T::Owned) -> Rule<T> {
    Rule::Step(value)
  }

  /// Creates an `Equals` rule.
  pub fn equals(value: T::Owned) -> Rule<T> {
    Rule::Equals(value)
  }

  /// Creates a `OneOf` rule.
  pub fn one_of(values: Vec<T::Owned>) -> Rule<T> {
    Rule::OneOf(values)
  }

  /// Creates an `All` rule (AND composition).
  pub fn all(rules: Vec<Rule<T>>) -> Rule<T> {
    Rule::All(rules)
  }

  /// Creates an `Any` rule (OR composition).
  pub fn any(rules: Vec<Rule<T>>) -> Rule<T> {
    Rule::Any(rules)
  }
}

// Rule<str> implementation moved to rule_impls/string.rs

// Rule<Numeric> implementation moved to rule_impls/steppable.rs

// Trait implementations moved to rule_impls modules

// ToAttributesList implementation moved to rule_impls/attributes.rs

// Rule<WithLength> implementation moved to rule_impls/length.rs

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn test_compiled_pattern_from_str() {
    let cp: CompiledPattern = r"^\d+$".parse().unwrap();
    assert!(cp.0.is_match("123"));
    assert!("(".parse::<CompiledPattern>().is_err());
  }
  use crate::traits::{Validate, ValidateRef};

  #[test]
  fn test_rule_and_combinator() {
    let rule1 = Rule::<str>::MinLength(3);
    let rule2 = Rule::<str>::MaxLength(10);
    let combined = rule1.and(rule2);

    match combined {
      Rule::All(rules) => {
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0], Rule::MinLength(3));
        assert_eq!(rules[1], Rule::MaxLength(10));
      }
      _ => panic!("Expected Rule::All"),
    }
  }

  #[test]
  fn test_rule_and_combinator_flattens() {
    let rule1 = Rule::<str>::MinLength(3);
    let rule2 = Rule::<str>::MaxLength(10);
    let rule3 = Rule::<str>::pattern(r"^\w+$").unwrap();

    let combined = rule1.and(rule2).and(rule3);

    match combined {
      Rule::All(rules) => {
        assert_eq!(rules.len(), 3);
      }
      _ => panic!("Expected Rule::All"),
    }
  }

  #[test]
  fn test_rule_or_combinator() {
    let rule1 = Rule::<str>::Email(Default::default());
    let rule2 = Rule::<str>::Url(Default::default());
    let combined = rule1.or(rule2);

    match combined {
      Rule::Any(rules) => {
        assert_eq!(rules.len(), 2);
      }
      _ => panic!("Expected Rule::Any"),
    }
  }

  #[test]
  fn test_rule_not_combinator() {
    let rule = Rule::<str>::MinLength(1);
    let negated = rule.not();

    match negated {
      Rule::Not(inner) => {
        assert_eq!(*inner, Rule::MinLength(1));
      }
      _ => panic!("Expected Rule::Not"),
    }
  }

  #[test]
  fn test_rule_when_combinator() {
    let rule = Rule::<str>::MinLength(8).when(Condition::IsNotEmpty);

    match rule {
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => {
        assert_eq!(condition, Condition::IsNotEmpty);
        assert_eq!(*then_rule, Rule::MinLength(8));
        assert!(else_rule.is_none());
      }
      _ => panic!("Expected Rule::When"),
    }
  }

  #[test]
  fn test_rule_equality() {
    assert_eq!(Rule::<str>::Required, Rule::Required);
    assert_eq!(Rule::<str>::MinLength(5), Rule::MinLength(5));
    assert_ne!(Rule::<str>::MinLength(5), Rule::MinLength(10));
    assert_eq!(Rule::<i32>::Min(0), Rule::Min(0));
    assert_eq!(
      Rule::<i32>::Range { min: 0, max: 100 },
      Rule::Range { min: 0, max: 100 }
    );
  }

  #[test]
  fn test_rule_debug() {
    let rule = Rule::<str>::MinLength(5);
    let debug_str = format!("{:?}", rule);
    assert!(debug_str.contains("MinLength"));
    assert!(debug_str.contains("5"));
  }

  #[test]
  fn test_condition_equality() {
    assert_eq!(Condition::<str>::IsEmpty, Condition::IsEmpty);
    assert_eq!(Condition::<i32>::Equals(5), Condition::Equals(5));
    assert_ne!(Condition::<i32>::Equals(5), Condition::Equals(10));
  }

  #[test]
  #[cfg(feature = "serde_json_bridge")]
  fn test_rule_serialization() {
    let rule = Rule::<i32>::Range { min: 0, max: 100 };
    let json = serde_json::to_string(&rule).unwrap();
    assert!(json.contains("range")); // lowercase due to rename_all
    assert!(json.contains("0"));
    assert!(json.contains("100"));

    let deserialized: Rule<i32> = serde_json::from_str(&json).unwrap();
    assert_eq!(rule, deserialized);
  }

  #[test]
  #[cfg(feature = "serde_json_bridge")]
  fn test_complex_rule_serialization() {
    let rule = Rule::<str>::All(vec![
      Rule::Required,
      Rule::MinLength(3),
      Rule::MaxLength(50),
    ]);

    let json = serde_json::to_string(&rule).unwrap();
    let deserialized: Rule<str> = serde_json::from_str(&json).unwrap();
    assert_eq!(rule, deserialized);
  }

  #[test]
  fn test_convenience_constructors() {
    assert_eq!(Rule::<str>::required(), Rule::Required);
    assert_eq!(Rule::<str>::min_length(5), Rule::MinLength(5));
    assert_eq!(Rule::<str>::max_length(10), Rule::MaxLength(10));
    assert_eq!(Rule::<i32>::min(0), Rule::Min(0));
    assert_eq!(Rule::<i32>::max(100), Rule::Max(100));
    assert_eq!(Rule::<i32>::range(0, 100), Rule::Range { min: 0, max: 100 });
  }

  // ========================================================================
  // WithMessage Tests
  // ========================================================================

  #[test]
  fn test_rule_with_message_static() {
    let rule = Rule::<str>::MinLength(8).with_message("Password too short.");

    match rule {
      Rule::WithMessage {
        rule: inner,
        message,
        locale,
      } => {
        assert_eq!(*inner, Rule::MinLength(8));
        assert_eq!(message, Some(Message::from("Password too short.")));
        assert_eq!(locale, None);
      }
      _ => panic!("Expected Rule::WithMessage"),
    }
  }

  #[test]
  fn test_rule_with_message_provider() {
    let rule = Rule::<i32>::Min(0)
      .with_message_provider(|ctx| format!("Got {}, expected >= 0.", ctx.value), None);

    match rule {
      Rule::WithMessage {
        rule: inner,
        message,
        locale,
      } => {
        assert_eq!(*inner, Rule::Min(0));
        assert!(message.as_ref().unwrap().is_provider());
        assert_eq!(
          message.as_ref().unwrap().resolve(&-5, None),
          "Got -5, expected >= 0."
        );
        assert_eq!(locale, None);
      }
      _ => panic!("Expected Rule::WithMessage"),
    }
  }

  #[test]
  fn test_rule_with_message_equality() {
    let a = Rule::<str>::MinLength(5).with_message("error.");
    let b = Rule::<str>::MinLength(5).with_message("error.");
    let c = Rule::<str>::MinLength(5).with_message("different.");

    assert_eq!(a, b);
    assert_ne!(a, c);
  }

  #[test]
  fn test_rule_with_message_debug() {
    let rule = Rule::<str>::Required.with_message("Field is required.");
    let debug_str = format!("{:?}", rule);

    assert!(debug_str.contains("WithMessage"));
    assert!(debug_str.contains("Required"));
    assert!(debug_str.contains("Field is required."));
  }

  #[test]
  fn test_rule_with_message_chained() {
    // You can chain with_message after combinators
    let rule = Rule::<str>::MinLength(3)
      .and(Rule::MaxLength(10))
      .with_message("Length must be between 3 and 10.");

    match rule {
      Rule::WithMessage {
        rule: inner,
        message,
        locale,
      } => {
        match *inner {
          Rule::All(rules) => assert_eq!(rules.len(), 2),
          _ => panic!("Expected Rule::All inside WithMessage"),
        }
        assert_eq!(
          message.as_ref().unwrap().resolve("", None),
          "Length must be between 3 and 10."
        );
        assert_eq!(locale, None);
      }
      _ => panic!("Expected Rule::WithMessage"),
    }
  }

  // ========================================================================
  // String Validation Tests  →  see rule_impls/string.rs
  // Numeric Validation Tests →  see rule_impls/steppable.rs
  // Collection Length Tests  →  see rule_impls/length.rs
  // ToAttributesList Tests   →  see rule_impls/attributes.rs
  // ========================================================================

  // ==========================================================================
  // e2e
  // ==========================================================================
  #[test]
  fn test_e2e_only_rule_and_validators() {
    let slug = Rule::<str>::pattern(r"(?i)^[\w\-]{1,108}$").unwrap();
    let screen_name = Rule::<str>::pattern(r"(?i)^[a-z][\w\-]{7,55}$").unwrap();
    let numeric_id = Rule::<usize>::Range {
      min: 1,
      max: usize::MAX,
    };

    assert!(slug.validate_ref("hello-world").is_ok());
    assert!(slug.validate_ref("").is_err());

    assert!(screen_name.validate_ref("alice_dev").is_ok());
    assert!(screen_name.validate_ref("ab").is_err());

    assert!(numeric_id.validate(42).is_ok());
    assert!(numeric_id.validate(0).is_err());
  }
}
