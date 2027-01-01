//! The combinator tree, generic over a leaf type (D1), and the single
//! validation trait (D4).

use crate::violation::{MessageOverride, Violation, ViolationCode, Violations};
use serde::{Deserialize, Serialize};

/// Validates a value of type `T`, reporting one violation.
///
/// This is the only validation trait. A leaf type (`StrRule`,
/// `NumRule`, or a user's own) implements it for one rule;
/// [`Rules`] implements it for a tree of them, and that composition
/// logic is written once.
pub trait Validate<T: ?Sized> {
  fn validate(&self, value: &T) -> Result<(), Violation>;
}

/// A tree of rules.
///
/// `L` is the leaf type: the individual rule. A leaf that does not
/// apply to a value type cannot be put in that value's rules, because `Rules<L>: Validate<T>` needs `L: Validate<T>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub enum Rules<L> {
  /// Every item must pass.
  All(Vec<Rules<L>>),
  /// At least one item must pass. An empty list fails.
  Any(Vec<Rules<L>>),
  /// The inner tree must fail.
  Not(Box<Rules<L>>),
  /// Applies `then` when `condition` passes, otherwise `otherwise` (`else`
  /// on the wire).
  When {
    condition: Box<Rules<L>>,
    then: Box<Rules<L>>,
    #[serde(default, rename = "else", skip_serializing_if = "Option::is_none")]
    otherwise: Option<Box<Rules<L>>>,
  },
  /// Replaces the message of every violation the inner tree produces.
  WithMessage {
    rules: Box<Rules<L>>,
    message: MessageOverride,
  },
  /// A single rule.
  #[serde(untagged)]
  Rule(L),
}

impl<L> From<L> for Rules<L> {
  fn from(leaf: L) -> Self {
    Rules::Rule(leaf)
  }
}

impl<L> Rules<L> {
  pub fn and(self, other: impl Into<Rules<L>>) -> Self {
    match self {
      Rules::All(mut items) => {
        items.push(other.into());
        Rules::All(items)
      }
      first => Rules::All(vec![first, other.into()]),
    }
  }

  pub fn or(self, other: impl Into<Rules<L>>) -> Self {
    match self {
      Rules::Any(mut items) => {
        items.push(other.into());
        Rules::Any(items)
      }
      first => Rules::Any(vec![first, other.into()]),
    }
  }

  #[allow(clippy::should_implement_trait)]
  pub fn not(self) -> Self {
    Rules::Not(Box::new(self))
  }

  /// Applies these rules only when `condition` passes.
  pub fn when(self, condition: impl Into<Rules<L>>) -> Self {
    Rules::When {
      condition: Box::new(condition.into()),
      then: Box::new(self),
      otherwise: None,
    }
  }

  pub fn when_else(self, condition: impl Into<Rules<L>>, otherwise: impl Into<Rules<L>>) -> Self {
    Rules::When {
      condition: Box::new(condition.into()),
      then: Box::new(self),
      otherwise: Some(Box::new(otherwise.into())),
    }
  }

  /// Replaces the text of these rules' violation.
  pub fn with_message(self, text: impl Into<String>) -> Self {
    Rules::WithMessage {
      rules: Box::new(self),
      message: MessageOverride::Text(text.into()),
    }
  }

  /// Points these rules' violation at an entry in the app's own
  /// catalogue.
  pub fn with_message_key(self, key: impl Into<String>) -> Self {
    Rules::WithMessage {
      rules: Box::new(self),
      message: MessageOverride::Key(key.into()),
    }
  }

  /// Converts every leaf, keeping the tree shape; the first leaf error
  /// aborts. `bind` is built on this.
  pub fn try_map<M, E>(&self, f: &mut impl FnMut(&L) -> Result<M, E>) -> Result<Rules<M>, E> {
    fn boxed<L, M, E>(
      rules: &Rules<L>,
      f: &mut impl FnMut(&L) -> Result<M, E>,
    ) -> Result<Box<Rules<M>>, E> {
      rules.try_map(f).map(Box::new)
    }

    Ok(match self {
      Rules::Rule(leaf) => Rules::Rule(f(leaf)?),
      Rules::All(items) => Rules::All(
        items
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Rules::Any(items) => Rules::Any(
        items
          .iter()
          .map(|r| r.try_map(f))
          .collect::<Result<_, _>>()?,
      ),
      Rules::Not(rules) => Rules::Not(boxed(rules, f)?),
      Rules::When {
        condition,
        then,
        otherwise,
      } => Rules::When {
        condition: boxed(condition, f)?,
        then: boxed(then, f)?,
        otherwise: match otherwise {
          Some(rules) => Some(boxed(rules, f)?),
          None => None,
        },
      },
      Rules::WithMessage { rules, message } => Rules::WithMessage {
        rules: boxed(rules, f)?,
        message: message.clone(),
      },
    })
  }

  /// `true` if the value satisfies the rules.
  pub fn passes<T: ?Sized>(&self, value: &T) -> bool
  where
    L: Validate<T>,
  {
    self.validate(value).is_ok()
  }

  /// Whether the rules pass, for `Not` and `When`. If a rule could not run
  /// (an unbound named one), that violation goes to `out` and the answer is
  /// `None`, so a negation or a condition cannot turn it into a pass.
  fn probe<T: ?Sized>(&self, value: &T, out: &mut Violations) -> Option<bool>
  where
    L: Validate<T>,
  {
    let mut attempt = Violations::new();
    self.run(value, true, &mut attempt);
    let passed = attempt.is_empty();
    let mut faulted = false;
    for violation in attempt {
      if violation.code() == ViolationCode::UnboundRule {
        out.push(violation);
        faulted = true;
      }
    }
    if faulted { None } else { Some(passed) }
  }

  /// The one traversal. Pushes violations into `out`: at most one when
  /// `stop_on_first` is set, otherwise every one.
  fn run<T: ?Sized>(&self, value: &T, stop_on_first: bool, out: &mut Violations)
  where
    L: Validate<T>,
  {
    match self {
      Rules::Rule(rule) => {
        if let Err(violation) = rule.validate(value) {
          out.push(violation);
        }
      }
      Rules::All(items) => {
        let before = out.len();
        for item in items {
          item.run(value, stop_on_first, out);
          if stop_on_first && out.len() > before {
            return;
          }
        }
      }
      Rules::Any(items) => {
        let mut failures = Violations::new();
        for item in items {
          let mut attempt = Violations::new();
          item.run(value, stop_on_first, &mut attempt);
          if attempt.is_empty() {
            return;
          }
          if failures.is_empty() || !stop_on_first {
            failures.append(&mut attempt);
          }
        }
        if failures.is_empty() {
          failures.push(Violation::new(ViolationCode::NoAlternatives));
        }
        out.append(&mut failures);
      }
      Rules::Not(rules) => {
        if rules.probe(value, out) == Some(true) {
          out.push(Violation::new(ViolationCode::NegationFailed));
        }
      }
      Rules::When {
        condition,
        then,
        otherwise,
      } => match (condition.probe(value, out), otherwise) {
        (Some(true), _) => then.run(value, stop_on_first, out),
        (Some(false), Some(rules)) => rules.run(value, stop_on_first, out),
        _ => {}
      },
      Rules::WithMessage { rules, message } => {
        let mut inner = Violations::new();
        rules.run(value, stop_on_first, &mut inner);
        for violation in inner.iter_mut() {
          violation.set_message(message);
        }
        out.append(&mut inner);
      }
    }
  }
}

/// A rule tree by itself reports its first violation. Wrap it in a
/// [`Ruleset`] to choose between the first and all of them.
impl<T: ?Sized, L: Validate<T>> Validate<T> for Rules<L> {
  fn validate(&self, value: &T) -> Result<(), Violation> {
    let mut out = Violations::new();
    self.run(value, true, &mut out);
    out.into_iter().next().map_or(Ok(()), Err)
  }
}

/// What a [`Ruleset`] does when nothing says otherwise: report every
/// violation.
pub const DEFAULT_STOP_ON_FIRST: bool = false;

fn default_stop_on_first() -> bool {
  DEFAULT_STOP_ON_FIRST
}

/// A rule tree together with how many violations to report: the first, or
/// all of them. The choice is made once, at construction, and travels with
/// the rules (`{"rules": .., "stop_on_first": ..}` on the wire).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ruleset<L> {
  pub rules: Rules<L>,
  #[serde(default = "default_stop_on_first")]
  pub stop_on_first: bool,
}

impl<L> Ruleset<L> {
  pub fn new(rules: Rules<L>, stop_on_first: bool) -> Self {
    Self {
      rules,
      stop_on_first,
    }
  }

  /// Validates `value`, reporting the first violation or every one,
  /// according to `stop_on_first`.
  pub fn validate<T: ?Sized>(&self, value: &T) -> Result<(), Violations>
  where
    L: Validate<T>,
  {
    let mut out = Violations::new();
    self.rules.run(value, self.stop_on_first, &mut out);
    out.into_result()
  }
}

/// A rule tree with [`DEFAULT_STOP_ON_FIRST`].
impl<L> From<Rules<L>> for Ruleset<L> {
  fn from(rules: Rules<L>) -> Self {
    Self::new(rules, DEFAULT_STOP_ON_FIRST)
  }
}

/// A single rule with [`DEFAULT_STOP_ON_FIRST`].
impl<L> From<L> for Ruleset<L> {
  fn from(rule: L) -> Self {
    Self::new(rule.into(), DEFAULT_STOP_ON_FIRST)
  }
}
