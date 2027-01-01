//! Numeric leaves (D1). Plain data; `bind` verifies the configuration.

use crate::constraints::{Constraint, Constraints};
use crate::string::ConfigError;
use crate::violation::{Param, Violation, ViolationCode};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt::Display;

/// A number that numeric constraints can work with.
pub trait Number: Copy + PartialOrd + Display {
  fn to_param(self) -> Param;
  /// `false` for NaN and infinities; always `true` for integers.
  fn is_finite_number(self) -> bool;
  /// Greater than zero.
  fn is_positive(self) -> bool;
  /// Whether `self` is `base` plus a whole multiple of `step`. Never panics.
  fn is_on_step(self, base: Self, step: Self) -> bool;
}

macro_rules! impl_number_int {
  ($($t:ty),*) => {$(
    impl Number for $t {
      fn to_param(self) -> Param {
        i128::try_from(self).map(Param::Int).unwrap_or_else(|_| Param::Str(self.to_string()))
      }
      fn is_finite_number(self) -> bool { true }
      #[allow(unused_comparisons)]
      fn is_positive(self) -> bool { self > 0 }
      fn is_on_step(self, base: Self, step: Self) -> bool {
        // Comparing remainders avoids `self - base`, which can overflow.
        // `checked_rem_euclid` is `None` for a zero step and for `MIN % -1`;
        // every integer is on a step of -1.
        match (self.checked_rem_euclid(step), base.checked_rem_euclid(step)) {
          (Some(a), Some(b)) => a == b,
          _ => step != 0,
        }
      }
    }
  )*};
}

impl_number_int!(
  i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

macro_rules! impl_number_float {
  ($($t:ty),*) => {$(
    impl Number for $t {
      fn to_param(self) -> Param { Param::Float(self as f64) }
      fn is_finite_number(self) -> bool { self.is_finite() }
      fn is_positive(self) -> bool { self > 0.0 }
      fn is_on_step(self, base: Self, step: Self) -> bool {
        // Allow binary rounding (e.g. 0.3 / 0.1), but never half a step.
        let q = (self - base) / step;
        let tolerance = (2.0 * <$t>::EPSILON * q.abs().max(1.0)).min(0.25);
        q.is_finite() && step != 0.0 && (q - q.round()).abs() <= tolerance
      }
    }
  )*};
}

impl_number_float!(f32, f64);

/// A numeric constraint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
pub enum NumConstraint<N> {
  Min(N),
  Max(N),
  Range {
    min: N,
    max: N,
  },
  /// The value must be `min`, `min + step`, `min + 2 * step`, ... This is
  /// how HTML's `step` works: it counts from `min`, so a step cannot be
  /// given without one, and it also enforces the lower bound.
  Step {
    min: N,
    step: N,
  },
  Equals(N),
  OneOf(Vec<N>),
}

impl<N: Number> NumConstraint<N> {
  fn verify_config(&self) -> Result<(), ConfigError> {
    let finite = |n: N, what| {
      if n.is_finite_number() {
        Ok(())
      } else {
        Err(ConfigError::InvalidNumber(what))
      }
    };
    match self {
      Self::Min(n) => finite(*n, "min"),
      Self::Max(n) => finite(*n, "max"),
      Self::Equals(n) => finite(*n, "expected value"),
      Self::OneOf(items) => items.iter().try_for_each(|n| finite(*n, "allowed value")),
      Self::Range { min, max } => {
        finite(*min, "min")?;
        finite(*max, "max")?;
        if min > max {
          return Err(ConfigError::InvertedRange {
            min: min.to_string(),
            max: max.to_string(),
          });
        }
        Ok(())
      }
      Self::Step { min, step } => {
        finite(*min, "min")?;
        finite(*step, "step")?;
        if step.is_positive() {
          Ok(())
        } else {
          Err(ConfigError::NonPositiveStep)
        }
      }
    }
  }
}

impl<N: Number> Constraints<NumConstraint<N>> {
  /// Verifies every leaf's configuration: finite operands, `min <= max`,
  /// positive steps.
  /// The numeric counterpart of `Constraints::<StrConstraint>::bind`.
  pub fn bind(&self) -> Result<Self, ConfigError> {
    self.try_map(&mut |leaf| leaf.verify_config().map(|()| leaf.clone()))
  }
}

impl<N: Number> Constraint<N> for NumConstraint<N> {
  fn validate(&self, value: &N) -> Result<(), Violation> {
    let value = *value;
    let nan = || Violation::new(ViolationCode::NotANumber);
    let at_least = |min: N| match value.partial_cmp(&min) {
      Some(Ordering::Less) => {
        Err(Violation::new(ViolationCode::RangeUnderflow).with("min", min.to_param()))
      }
      Some(_) => Ok(()),
      None => Err(nan()),
    };

    let at_most = |max: N| match value.partial_cmp(&max) {
      Some(Ordering::Greater) => {
        Err(Violation::new(ViolationCode::RangeOverflow).with("max", max.to_param()))
      }
      Some(_) => Ok(()),
      None => Err(nan()),
    };

    match self {
      Self::Min(min) => at_least(*min),
      Self::Max(max) => at_most(*max),
      Self::Range { min, max } => at_least(*min).and_then(|()| at_most(*max)),
      Self::Step { min, step } => {
        at_least(*min)?;
        if value.is_on_step(*min, *step) {
          Ok(())
        } else {
          Err(
            Violation::new(ViolationCode::StepMismatch)
              .with("min", min.to_param())
              .with("step", step.to_param()),
          )
        }
      }
      Self::Equals(expected) => {
        if value == *expected {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::NotEqual).with("expected", expected.to_param()))
        }
      }
      Self::OneOf(allowed) => {
        if allowed.contains(&value) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::NotOneOf).with(
            "allowed",
            Param::List(allowed.iter().map(ToString::to_string).collect()),
          ))
        }
      }
    }
  }
}
