//! The combinator tree, generic over a leaf type (D1), and the single
//! context-taking validation trait (D4).

use crate::violation::{MessageOverride, Violation, ViolationCode, Violations};
use serde::{Deserialize, Serialize};

/// Per-call settings for a validation run. Locale is not one of them:
/// messages are rendered after validation, by a `Messages` catalogue.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
  /// Stop at the first violation instead of collecting all of them.
  pub stop_on_first: bool,
}

impl Context {
  /// Collects every violation.
  pub fn new() -> Self {
    Self::default()
  }

  pub fn fail_fast() -> Self {
    Self {
      stop_on_first: true,
    }
  }
}

/// A single constraint on a value of type `T`.
///
/// This is the only trait a value kind, or a user type, implements. The
/// composition logic lives in [`Rule`] and is written once.
pub trait Check<T: ?Sized> {
  fn check(&self, value: &T, cx: &Context) -> Result<(), Violation>;
}

/// Validates a value, collecting violations according to the context.
pub trait Validate<T: ?Sized> {
  fn validate(&self, value: &T, cx: &Context) -> Result<(), Violations>;
}

/// A tree of checks.
///
/// `L` is the leaf type. A leaf that does not apply to a value type cannot be put in that
/// value's rule, because `Rule<L>: Validate<T>` needs `L: Check<T>`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "config", rename_all = "snake_case")]
#[serde(bound(serialize = "L: Serialize", deserialize = "L: Deserialize<'de>"))]
pub enum Rule<L> {
  /// Every rule must pass.
  All(Vec<Rule<L>>),
  /// At least one rule must pass. An empty list fails.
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
  /// Replaces the message of every violation the inner rule produces.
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

  /// `true` if the rule passes; stops at the first violation.
  pub fn passes<T: ?Sized>(&self, value: &T) -> bool
  where
    L: Check<T>,
  {
    let mut out = Violations::new();
    self.run(value, &Context::fail_fast(), &mut out);
    out.is_empty()
  }

  /// Whether the rule passes, for `Not` and `When`. If a check could not run
  /// (an unbound named check), that violation goes to `out` and the answer
  /// is `None`, so a negation or a condition cannot turn it into a pass.
  fn probe<T: ?Sized>(&self, value: &T, out: &mut Violations) -> Option<bool>
  where
    L: Check<T>,
  {
    let mut attempt = Violations::new();
    self.run(value, &Context::fail_fast(), &mut attempt);
    let passed = attempt.is_empty();
    let mut faulted = false;
    for violation in attempt {
      if violation.code() == ViolationCode::UnboundCheck {
        out.push(violation);
        faulted = true;
      }
    }
    if faulted { None } else { Some(passed) }
  }

  /// The one traversal. Pushes violations into `out`.
  fn run<T: ?Sized>(&self, value: &T, cx: &Context, out: &mut Violations)
  where
    L: Check<T>,
  {
    match self {
      Rule::Leaf(leaf) => {
        if let Err(violation) = leaf.check(value, cx) {
          out.push(violation);
        }
      }
      Rule::All(rules) => {
        let before = out.len();
        for rule in rules {
          rule.run(value, cx, out);
          if cx.stop_on_first && out.len() > before {
            return;
          }
        }
      }
      Rule::Any(rules) => {
        if rules.is_empty() {
          out.push(Violation::new(ViolationCode::NoAlternatives));
          return;
        }
        let mut failures = Violations::new();
        for rule in rules {
          let mut attempt = Violations::new();
          rule.run(value, cx, &mut attempt);
          if attempt.is_empty() {
            return;
          }
          failures.append(&mut attempt);
        }
        if cx.stop_on_first {
          if let Some(violation) = failures.into_iter().next() {
            out.push(violation);
          }
        } else {
          out.append(&mut failures);
        }
      }
      Rule::Not(rule) => {
        if rule.probe(value, out) == Some(true) {
          out.push(Violation::new(ViolationCode::NegationFailed));
        }
      }
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => match (condition.probe(value, out), else_rule) {
        (Some(true), _) => then_rule.run(value, cx, out),
        (Some(false), Some(rule)) => rule.run(value, cx, out),
        _ => {}
      },
      Rule::WithMessage { rule, message } => {
        let mut inner = Violations::new();
        rule.run(value, cx, &mut inner);
        for violation in inner.iter_mut() {
          violation.set_message(message);
        }
        out.append(&mut inner);
      }
    }
  }
}

impl<T: ?Sized, L: Check<T>> Validate<T> for Rule<L> {
  fn validate(&self, value: &T, cx: &Context) -> Result<(), Violations> {
    let mut out = Violations::new();
    self.run(value, cx, &mut out);
    out.into_result()
  }
}
