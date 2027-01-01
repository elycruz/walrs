//! The combinator tree, generic over a leaf type (D1), and the single
//! context-taking validation trait (D4).

use crate::violation::{Violation, ViolationCode, Violations};
use serde::{Deserialize, Serialize};

/// Per-call settings for a validation run.
#[derive(Clone, Copy, Debug, Default)]
pub struct Context<'a> {
  /// Locale for checks and message catalogues that want one.
  pub locale: Option<&'a str>,
  /// Stop at the first violation instead of collecting all of them.
  pub stop_on_first: bool,
}

impl<'a> Context<'a> {
  /// Collects every violation, no locale.
  pub fn new() -> Self {
    Self::default()
  }

  pub fn fail_fast() -> Self {
    Self {
      locale: None,
      stop_on_first: true,
    }
  }

  pub fn with_locale(mut self, locale: &'a str) -> Self {
    self.locale = Some(locale);
    self
  }
}

/// A single constraint on a value of type `T`.
///
/// This is the only trait a value kind, or a user type, implements. The
/// composition logic lives in [`Rule`] and is written once.
pub trait Check<T: ?Sized> {
  fn check(&self, value: &T, cx: &Context<'_>) -> Result<(), Violation>;
}

/// Validates a value, collecting violations according to the context.
pub trait Validate<T: ?Sized> {
  fn validate(&self, value: &T, cx: &Context<'_>) -> Result<(), Violations>;
}

/// A tree of checks.
///
/// `L` is the leaf type: a spec (plain data, serializable) or its compiled
/// form. A leaf that does not apply to a value type cannot be put in that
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
  WithMessage { rule: Box<Rule<L>>, message: String },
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

  pub fn with_message(self, message: impl Into<String>) -> Self {
    Rule::WithMessage {
      rule: Box::new(self),
      message: message.into(),
    }
  }

  /// Converts every leaf, keeping the tree shape. Used to compile a spec
  /// tree into its runtime form (D2); the first leaf error aborts.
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
  pub fn passes<T: ?Sized>(&self, value: &T, cx: &Context<'_>) -> bool
  where
    L: Check<T>,
  {
    let cx = Context {
      stop_on_first: true,
      ..*cx
    };
    let mut out = Violations::new();
    self.run(value, &cx, &mut out);
    out.is_empty()
  }

  /// The one traversal. Pushes violations into `out`.
  fn run<T: ?Sized>(&self, value: &T, cx: &Context<'_>, out: &mut Violations)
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
        if rule.passes(value, cx) {
          out.push(Violation::new(ViolationCode::NegationFailed));
        }
      }
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => {
        if condition.passes(value, cx) {
          then_rule.run(value, cx, out);
        } else if let Some(rule) = else_rule {
          rule.run(value, cx, out);
        }
      }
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
  fn validate(&self, value: &T, cx: &Context<'_>) -> Result<(), Violations> {
    let mut out = Violations::new();
    self.run(value, cx, &mut out);
    out.into_result()
  }
}
