//! Numeric leaves (D1). The spec and the compiled form are the same type;
//! compiling only checks the configuration.

use crate::rule::{Check, Context, Rule};
use crate::string::ConfigError;
use crate::violation::{Param, Violation, ViolationCode};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::fmt::Display;

/// A number that numeric checks can work with.
pub trait Number: Copy + PartialOrd + Display {
  fn to_param(self) -> Param;
  /// `false` for NaN and infinities; always `true` for integers.
  fn is_finite_number(self) -> bool;
  fn is_zero(self) -> bool;
  /// Whether `self` is a whole multiple of `step`. Never panics.
  fn is_multiple_of_step(self, step: Self) -> bool;
}

macro_rules! impl_number_int {
  ($($t:ty),*) => {$(
    impl Number for $t {
      fn to_param(self) -> Param {
        i128::try_from(self).map(Param::Int).unwrap_or_else(|_| Param::Str(self.to_string()))
      }
      fn is_finite_number(self) -> bool { true }
      fn is_zero(self) -> bool { self == 0 }
      fn is_multiple_of_step(self, step: Self) -> bool {
        // `checked_rem` is `None` for a zero step and for `MIN % -1`;
        // every integer is a multiple of -1.
        match self.checked_rem(step) {
          Some(rem) => rem == 0,
          None => step != 0,
        }
      }
    }
  )*};
}

impl_number_int!(
  i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

macro_rules! impl_number_float {
  ($($t:ty => $tol:expr),*) => {$(
    impl Number for $t {
      fn to_param(self) -> Param { Param::Float(self as f64) }
      fn is_finite_number(self) -> bool { self.is_finite() }
      fn is_zero(self) -> bool { self == 0.0 }
      fn is_multiple_of_step(self, step: Self) -> bool {
        if !self.is_finite() || !step.is_finite() || step == 0.0 {
          return false;
        }
        // Compare the quotient with its nearest integer, relative to its size,
        // so 0.3 is a multiple of 0.1 despite binary rounding.
        let q = self / step;
        (q - q.round()).abs() <= $tol * q.abs().max(1.0)
      }
    }
  )*};
}

impl_number_float!(f32 => 1e-5, f64 => 1e-9);

/// A numeric check. Plain data, so it is its own spec.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
pub enum NumCheck<N> {
  Min(N),
  Max(N),
  Range { min: N, max: N },
  Step(N),
  Equals(N),
  OneOf(Vec<N>),
}

impl<N: Number> NumCheck<N> {
  /// Checks the configuration: finite operands, `min <= max`, non-zero step.
  pub fn compile(&self) -> Result<Self, ConfigError>
  where
    N: Clone,
  {
    let finite = |n: N, what| {
      if n.is_finite_number() {
        Ok(())
      } else {
        Err(ConfigError::InvalidNumber(what))
      }
    };
    match self {
      Self::Min(n) => finite(*n, "min")?,
      Self::Max(n) => finite(*n, "max")?,
      Self::Equals(n) => finite(*n, "expected value")?,
      Self::OneOf(items) => {
        for n in items {
          finite(*n, "allowed value")?;
        }
      }
      Self::Range { min, max } => {
        finite(*min, "min")?;
        finite(*max, "max")?;
        if min > max {
          return Err(ConfigError::InvertedRange {
            min: min.to_string(),
            max: max.to_string(),
          });
        }
      }
      Self::Step(step) => {
        finite(*step, "step")?;
        if step.is_zero() {
          return Err(ConfigError::ZeroStep);
        }
      }
    }
    Ok(self.clone())
  }
}

impl<N: Number> Rule<NumCheck<N>> {
  /// Checks every leaf's configuration.
  pub fn compile(&self) -> Result<Self, ConfigError> {
    self.try_map(&mut |leaf| leaf.compile())
  }
}

impl<N: Number> Check<N> for NumCheck<N> {
  fn check(&self, value: &N, _cx: &Context<'_>) -> Result<(), Violation> {
    let value = *value;
    let nan = || Violation::new(ViolationCode::NotANumber);
    let under = |min: N| Violation::new(ViolationCode::RangeUnderflow).with("min", min.to_param());
    let over = |max: N| Violation::new(ViolationCode::RangeOverflow).with("max", max.to_param());

    match self {
      Self::Min(min) => match value.partial_cmp(min) {
        Some(Ordering::Less) => Err(under(*min)),
        Some(_) => Ok(()),
        None => Err(nan()),
      },
      Self::Max(max) => match value.partial_cmp(max) {
        Some(Ordering::Greater) => Err(over(*max)),
        Some(_) => Ok(()),
        None => Err(nan()),
      },
      Self::Range { min, max } => match (value.partial_cmp(min), value.partial_cmp(max)) {
        (None, _) | (_, None) => Err(nan()),
        (Some(Ordering::Less), _) => Err(under(*min)),
        (_, Some(Ordering::Greater)) => Err(over(*max)),
        _ => Ok(()),
      },
      Self::Step(step) => {
        if value.is_multiple_of_step(*step) {
          Ok(())
        } else {
          Err(Violation::new(ViolationCode::StepMismatch).with("step", step.to_param()))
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
