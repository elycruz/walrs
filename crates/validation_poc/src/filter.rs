//! Filters on the same pattern as constraints (D7): one enum per value kind, and a
//! separate type-changing parse step.

use crate::violation::{Violation, ViolationCode};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::marker::PhantomData;
use std::str::FromStr;

/// An infallible string transformation. Plain data.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
pub enum StrFilter {
  Trim,
  Lowercase,
  Uppercase,
  /// Collapses runs of whitespace into single spaces.
  CollapseWhitespace,
}

impl StrFilter {
  /// Applies the filter, borrowing when nothing changes.
  pub fn apply<'a>(&self, value: Cow<'a, str>) -> Cow<'a, str> {
    match self {
      Self::Trim => match value {
        Cow::Borrowed(s) => Cow::Borrowed(s.trim()),
        Cow::Owned(s) if s.trim().len() == s.len() => Cow::Owned(s),
        Cow::Owned(s) => Cow::Owned(s.trim().to_owned()),
      },
      Self::Lowercase
        if value
          .chars()
          .any(|c| c.to_lowercase().ne(std::iter::once(c))) =>
      {
        Cow::Owned(value.to_lowercase())
      }
      Self::Uppercase
        if value
          .chars()
          .any(|c| c.to_uppercase().ne(std::iter::once(c))) =>
      {
        Cow::Owned(value.to_uppercase())
      }
      Self::Lowercase | Self::Uppercase => value,
      Self::CollapseWhitespace => {
        let collapsed = value.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed == value {
          value
        } else {
          Cow::Owned(collapsed)
        }
      }
    }
  }

  /// Applies filters in order.
  pub fn apply_all(filters: &[StrFilter], value: String) -> String {
    filters
      .iter()
      .fold(Cow::Owned(value), |v, f| f.apply(v))
      .into_owned()
  }
}

/// A fallible conversion from raw input to a typed value. Unlike a filter,
/// the output type may differ from the input type.
pub trait Parse<In: ?Sized> {
  type Out;

  fn parse(&self, value: &In) -> Result<Self::Out, Violation>;
}

/// Parses a trimmed string with `FromStr` (`"42"` -> `42_i64`).
pub struct FromStrParse<N>(PhantomData<fn() -> N>);

impl<N> FromStrParse<N> {
  pub fn new() -> Self {
    Self(PhantomData)
  }
}

impl<N> Default for FromStrParse<N> {
  fn default() -> Self {
    Self::new()
  }
}

impl<N: FromStr> Parse<str> for FromStrParse<N> {
  type Out = N;

  fn parse(&self, value: &str) -> Result<N, Violation> {
    value
      .trim()
      .parse()
      .map_err(|_| Violation::new(ViolationCode::BadInput).with("input", value))
  }
}
