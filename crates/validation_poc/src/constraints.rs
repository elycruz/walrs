//! The combinator tree, generic over a leaf type (D1), and the single
//! validation trait (D4).

use crate::violation::{MessageOverride, Violation, ViolationCode};
use serde::{Deserialize, Serialize};

/// Validates a value of type `T`, stopping at the first violation.
///
/// This is the only validation trait. A leaf type (`StrConstraint`,
/// `NumConstraint`, or a user's own) implements it for one constraint;
/// [`Constraints`] implements it for a tree of them, and that composition
/// logic is written once.
pub trait Constraint<T: ?Sized> {
  fn validate(&self, value: &T) -> Result<(), Violation>;
}

/// A tree of constraints.
///
/// `L` is the leaf type: the individual constraint. A leaf that does not
/// apply to a value type cannot be put in that value's constraints, because `Constraints<L>: Constraint<T>` needs `L: Constraint<T>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub enum Constraints<L> {
  /// Every item must pass; the first failure is reported.
  All(Vec<Constraints<L>>),
  /// At least one item must pass; otherwise the first alternative's
  /// failure is reported. An empty list fails.
  Any(Vec<Constraints<L>>),
  /// The inner tree must fail.
  Not(Box<Constraints<L>>),
  /// Applies `then` when `condition` passes, otherwise `otherwise` (`else`
  /// on the wire).
  When {
    condition: Box<Constraints<L>>,
    then: Box<Constraints<L>>,
    #[serde(default, rename = "else", skip_serializing_if = "Option::is_none")]
    otherwise: Option<Box<Constraints<L>>>,
  },
  /// Replaces the message of the inner tree's violation.
  WithMessage {
    constraints: Box<Constraints<L>>,
    message: MessageOverride,
  },
  /// A single constraint.
  #[serde(untagged)]
  Leaf(L),
}

impl<L> From<L> for Constraints<L> {
  fn from(leaf: L) -> Self {
    Constraints::Leaf(leaf)
  }
}

impl<L> Constraints<L> {
  pub fn and(self, other: impl Into<Constraints<L>>) -> Self {
    match self {
      Constraints::All(mut items) => {
        items.push(other.into());
        Constraints::All(items)
      }
      first => Constraints::All(vec![first, other.into()]),
    }
  }

  pub fn or(self, other: impl Into<Constraints<L>>) -> Self {
    match self {
      Constraints::Any(mut items) => {
        items.push(other.into());
        Constraints::Any(items)
      }
      first => Constraints::Any(vec![first, other.into()]),
    }
  }

  #[allow(clippy::should_implement_trait)]
  pub fn not(self) -> Self {
    Constraints::Not(Box::new(self))
  }

  /// Applies these constraints only when `condition` passes.
  pub fn when(self, condition: impl Into<Constraints<L>>) -> Self {
    Constraints::When {
      condition: Box::new(condition.into()),
      then: Box::new(self),
      otherwise: None,
    }
  }

  pub fn when_else(
    self,
    condition: impl Into<Constraints<L>>,
    otherwise: impl Into<Constraints<L>>,
  ) -> Self {
    Constraints::When {
      condition: Box::new(condition.into()),
      then: Box::new(self),
      otherwise: Some(Box::new(otherwise.into())),
    }
  }

  /// Replaces the text of these constraints' violation.
  pub fn with_message(self, text: impl Into<String>) -> Self {
    Constraints::WithMessage {
      constraints: Box::new(self),
      message: MessageOverride::Text(text.into()),
    }
  }

  /// Points these constraints' violation at an entry in the app's own
  /// catalogue.
  pub fn with_message_key(self, key: impl Into<String>) -> Self {
    Constraints::WithMessage {
      constraints: Box::new(self),
      message: MessageOverride::Key(key.into()),
    }
  }

  /// Converts every leaf, keeping the tree shape; the first leaf error
  /// aborts. `bind` is built on this.
  pub fn try_map<M, E>(&self, f: &mut impl FnMut(&L) -> Result<M, E>) -> Result<Constraints<M>, E> {
    fn boxed<L, M, E>(
      constraints: &Constraints<L>,
      f: &mut impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Box<Constraints<M>>, E> {
      constraints.try_map(f).map(Box::new)
    }

    Ok(match self {
      Constraints::Leaf(leaf) => Constraints::Leaf(f(leaf)?),
      Constraints::All(items) => Constraints::All(
        items
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Constraints::Any(items) => Constraints::Any(
        items
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Constraints::Not(constraints) => Constraints::Not(boxed(constraints, f)?),
      Constraints::When {
        condition,
        then,
        otherwise,
      } => Constraints::When {
        condition: boxed(condition, f)?,
        then: boxed(then, f)?,
        otherwise: match otherwise {
          Some(constraints) => Some(boxed(constraints, f)?),
          None => None,
        },
      },
      Constraints::WithMessage {
        constraints,
        message,
      } => Constraints::WithMessage {
        constraints: boxed(constraints, f)?,
        message: message.clone(),
      },
    })
  }

  /// `true` if the value satisfies the constraints.
  pub fn passes<T: ?Sized>(&self, value: &T) -> bool
  where
    L: Constraint<T>,
  {
    self.run(value).is_ok()
  }

  /// The one traversal. Returns the first violation.
  fn run<T: ?Sized>(&self, value: &T) -> Result<(), Violation>
  where
    L: Constraint<T>,
  {
    // A constraint that could not run (an unbound named one) is not a
    // "no": `Not` and `When` pass it on instead of acting on it.
    let faulted = |v: &Violation| v.code() == ViolationCode::UnboundConstraint;

    match self {
      Constraints::Leaf(leaf) => leaf.validate(value),
      Constraints::All(items) => items.iter().try_for_each(|item| item.run(value)),
      Constraints::Any(items) => {
        let mut first = None;
        for item in items {
          match item.run(value) {
            Ok(()) => return Ok(()),
            Err(violation) => first = first.or(Some(violation)),
          }
        }
        Err(first.unwrap_or_else(|| Violation::new(ViolationCode::NoAlternatives)))
      }
      Constraints::Not(constraints) => match constraints.run(value) {
        Ok(()) => Err(Violation::new(ViolationCode::NegationFailed)),
        Err(violation) if faulted(&violation) => Err(violation),
        Err(_) => Ok(()),
      },
      Constraints::When {
        condition,
        then,
        otherwise,
      } => match (condition.run(value), otherwise) {
        (Ok(()), _) => then.run(value),
        (Err(violation), _) if faulted(&violation) => Err(violation),
        (Err(_), Some(constraints)) => constraints.run(value),
        (Err(_), None) => Ok(()),
      },
      Constraints::WithMessage {
        constraints,
        message,
      } => constraints.run(value).map_err(|mut violation| {
        violation.set_message(message);
        violation
      }),
    }
  }
}

impl<T: ?Sized, L: Constraint<T>> Constraint<T> for Constraints<L> {
  fn validate(&self, value: &T) -> Result<(), Violation> {
    self.run(value)
  }
}
