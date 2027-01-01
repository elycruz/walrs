//! Collection rules: rules about a collection as a whole, and the "each
//! item" rule that applies another leaf kind's rules to its items.

use crate::rules::{Rules, Validatable, Validate, first_violation};
use crate::violation::{Violation, ViolationCode, Violations};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet, VecDeque};

/// A value [`CollectionRule`] can work on. Implemented for slices, `Vec`,
/// `VecDeque`, `BTreeSet` and `HashSet`; implement it for a collection type
/// of your own.
pub trait Collection {
  type Item;

  fn len(&self) -> usize;

  fn is_empty(&self) -> bool {
    self.len() == 0
  }

  /// The items, in the order their index is reported in a violation's path.
  fn items(&self) -> impl Iterator<Item = &Self::Item>;
}

macro_rules! impl_collection {
  ($($ty:ty),*) => {$(
    impl<T> Collection for $ty {
      type Item = T;

      fn len(&self) -> usize {
        <$ty>::len(self)
      }

      fn items(&self) -> impl Iterator<Item = &T> {
        self.iter()
      }
    }
  )*};
}

impl_collection!([T], Vec<T>, VecDeque<T>, BTreeSet<T>);

macro_rules! impl_validatable {
  ($($ty:ty),*) => {$(
    impl<T: Validatable> Validatable for $ty {
      type Rule = CollectionRule<T::Rule>;
    }
  )*};
}

impl_validatable!(Vec<T>, VecDeque<T>, BTreeSet<T>);

impl<T: Validatable, S> Validatable for HashSet<T, S> {
  type Rule = CollectionRule<T::Rule>;
}

impl<T, S> Collection for HashSet<T, S> {
  type Item = T;

  fn len(&self) -> usize {
    HashSet::len(self)
  }

  fn items(&self) -> impl Iterator<Item = &T> {
    self.iter()
  }
}

/// A rule on a collection whose items take rules of leaf type `L`.
///
/// This is how one tree mixes kinds: `Rules<CollectionRule<StrRule>>` holds
/// rules about the collection next to `Each`, which holds an ordinary
/// `Rules<StrRule>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub enum CollectionRule<L> {
  MinLength(usize),
  MaxLength(usize),
  ExactLength(usize),
  /// Every item must satisfy the rules. Each violation carries the item's
  /// index as its path.
  Each(Rules<L>),
}

impl<C: Collection + ?Sized, L: Validate<C::Item>> Validate<C> for CollectionRule<L> {
  fn validate(&self, collection: &C) -> Result<(), Violation> {
    first_violation(self, collection)
  }

  fn collect(&self, collection: &C, report_all: bool, out: &mut Violations) {
    let actual = collection.len();
    let too_short = |min: usize| {
      Violation::new(ViolationCode::TooShort)
        .with("min", min)
        .with("actual", actual)
    };
    let too_long = |max: usize| {
      Violation::new(ViolationCode::TooLong)
        .with("max", max)
        .with("actual", actual)
    };
    match self {
      Self::MinLength(min) if actual < *min => out.push(too_short(*min)),
      Self::MaxLength(max) if actual > *max => out.push(too_long(*max)),
      Self::ExactLength(n) if actual < *n => out.push(too_short(*n)),
      Self::ExactLength(n) if actual > *n => out.push(too_long(*n)),
      Self::MinLength(_) | Self::MaxLength(_) | Self::ExactLength(_) => {}
      Self::Each(rules) => {
        for (i, item) in collection.items().enumerate() {
          let mut failures = Violations::new();
          rules.run(item, report_all, &mut failures);
          let failed = !failures.is_empty();
          for violation in failures {
            out.push(violation.at_index(i));
          }
          if failed && !report_all {
            return;
          }
        }
      }
    }
  }
}
