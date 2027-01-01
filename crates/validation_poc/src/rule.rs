//! The combinator tree, generic over a leaf type (D1), and the single
//! validation trait (D4).

use crate::violation::{MessageOverride, Violation, ViolationCode};
use serde::{Deserialize, Serialize};

/// A single constraint on a value of type `T`.
///
/// This is the only trait a value kind, or a user type, implements. The
/// composition logic lives in [`Rule`] and is written once.
pub trait Check<T: ?Sized> {
  fn check(&self, value: &T) -> Result<(), Violation>;
}

/// Validates a value, stopping at the first violation.
pub trait Validate<T: ?Sized> {
  fn validate(&self, value: &T) -> Result<(), Violation>;
}

/// A tree of checks.
///
/// `L` is the leaf type. A leaf that does not apply to a value type cannot be put in that
/// value's rule, because `Rule<L>: Validate<T>` needs `L: Check<T>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub enum Rule<L> {
  /// Every rule must pass; the first failure is reported.
  All(Vec<Rule<L>>),
  /// At least one rule must pass; otherwise the first alternative's
  /// failure is reported. An empty list fails.
  Any(Vec<Rule<L>>),
  /// The inner rule must fail.
  Not(Box<Rule<L>>),
  /// Applies `then_rule` when `condition` passes, otherwise `else_rule`.
  When {
    condition: Box<Rule<L>>,
    then_rule: Box<Rule<L>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    else_rule: Option<Box<Rule<L>>>,
  },
  /// Replaces the message of the inner rule's violation.
  WithMessage {
    rule: Box<Rule<L>>,
    message: MessageOverride,
  },
  /// A single check.
  #[serde(untagged)]
  Leaf(L),
}

impl<L> From<L> for Rule<L> {
  fn from(leaf: L) -> Self {
    Rule::Leaf(leaf)
  }
}

impl<L> Rule<L> {
  pub fn and(self, other: impl Into<Rule<L>>) -> Self {
    match self {
      Rule::All(mut rules) => {
        rules.push(other.into());
        Rule::All(rules)
      }
      first => Rule::All(vec![first, other.into()]),
    }
  }

  pub fn or(self, other: impl Into<Rule<L>>) -> Self {
    match self {
      Rule::Any(mut rules) => {
        rules.push(other.into());
        Rule::Any(rules)
      }
      first => Rule::Any(vec![first, other.into()]),
    }
  }

  #[allow(clippy::should_implement_trait)]
  pub fn not(self) -> Self {
    Rule::Not(Box::new(self))
  }

  /// Applies this rule only when `condition` passes.
  pub fn when(self, condition: impl Into<Rule<L>>) -> Self {
    Rule::When {
      condition: Box::new(condition.into()),
      then_rule: Box::new(self),
      else_rule: None,
    }
  }

  pub fn when_else(self, condition: impl Into<Rule<L>>, else_rule: impl Into<Rule<L>>) -> Self {
    Rule::When {
      condition: Box::new(condition.into()),
      then_rule: Box::new(self),
      else_rule: Some(Box::new(else_rule.into())),
    }
  }

  /// Replaces the text of this rule's violations.
  pub fn with_message(self, text: impl Into<String>) -> Self {
    Rule::WithMessage {
      rule: Box::new(self),
      message: MessageOverride::Text(text.into()),
    }
  }

  /// Points this rule's violations at an entry in the app's own catalogue.
  pub fn with_message_key(self, key: impl Into<String>) -> Self {
    Rule::WithMessage {
      rule: Box::new(self),
      message: MessageOverride::Key(key.into()),
    }
  }

  /// Converts every leaf, keeping the tree shape; the first leaf error
  /// aborts. `bind` is built on this.
  pub fn try_map<M, E>(&self, f: &mut impl FnMut(&L) -> Result<M, E>) -> Result<Rule<M>, E> {
    fn boxed<L, M, E>(
      rule: &Rule<L>,
      f: &mut impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Box<Rule<M>>, E> {
      rule.try_map(f).map(Box::new)
    }

    Ok(match self {
      Rule::Leaf(leaf) => Rule::Leaf(f(leaf)?),
      Rule::All(rules) => Rule::All(
        rules
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Rule::Any(rules) => Rule::Any(
        rules
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Rule::Not(rule) => Rule::Not(boxed(rule, f)?),
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => Rule::When {
        condition: boxed(condition, f)?,
        then_rule: boxed(then_rule, f)?,
        else_rule: match else_rule {
          Some(rule) => Some(boxed(rule, f)?),
          None => None,
        },
      },
      Rule::WithMessage { rule, message } => Rule::WithMessage {
        rule: boxed(rule, f)?,
        message: message.clone(),
      },
    })
  }

  /// `true` if the rule passes.
  pub fn passes<T: ?Sized>(&self, value: &T) -> bool
  where
    L: Check<T>,
  {
    self.run(value).is_ok()
  }

  /// The one traversal. Returns the first violation.
  fn run<T: ?Sized>(&self, value: &T) -> Result<(), Violation>
  where
    L: Check<T>,
  {
    // A check that could not run (an unbound named check) is not a "no":
    // `Not` and `When` pass it on instead of acting on it.
    let faulted = |v: &Violation| v.code() == ViolationCode::UnboundCheck;

    match self {
      Rule::Leaf(leaf) => leaf.check(value),
      Rule::All(rules) => rules.iter().try_for_each(|rule| rule.run(value)),
      Rule::Any(rules) => {
        let mut first = None;
        for rule in rules {
          match rule.run(value) {
            Ok(()) => return Ok(()),
            Err(violation) => first = first.or(Some(violation)),
          }
        }
        Err(first.unwrap_or_else(|| Violation::new(ViolationCode::NoAlternatives)))
      }
      Rule::Not(rule) => match rule.run(value) {
        Ok(()) => Err(Violation::new(ViolationCode::NegationFailed)),
        Err(violation) if faulted(&violation) => Err(violation),
        Err(_) => Ok(()),
      },
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => match (condition.run(value), else_rule) {
        (Ok(()), _) => then_rule.run(value),
        (Err(violation), _) if faulted(&violation) => Err(violation),
        (Err(_), Some(rule)) => rule.run(value),
        (Err(_), None) => Ok(()),
      },
      Rule::WithMessage { rule, message } => rule.run(value).map_err(|mut violation| {
        violation.set_message(message);
        violation
      }),
    }
  }
}

impl<T: ?Sized, L: Check<T>> Validate<T> for Rule<L> {
  fn validate(&self, value: &T) -> Result<(), Violation> {
    self.run(value)
  }
}
