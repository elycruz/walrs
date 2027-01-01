//! The validation trait (D4) and the combinator tree, generic over a leaf
//! type (D1).

use crate::violation::{MessageOverride, Violation, ViolationCode, Violations};
use serde::{Deserialize, Serialize};

/// A rule on a value of type `T`.
///
/// This is the trait a value kind's rules and a user's own rules implement
/// (`StrRule`, `NumRule`, ...), and what a [`Rules`] tree asks of its leaves.
///
/// Most rules check one thing: implement [`validate`](Validate::validate)
/// and nothing else. A rule over the parts of a value (each item of a
/// collection, each field of a struct) can report several violations: it
/// also overrides [`collect`](Validate::collect), and writes `validate` as
/// `first_violation(self, value)`.
pub trait Validate<T: ?Sized> {
  /// Checks `value`, reporting one violation.
  fn validate(&self, value: &T) -> Result<(), Violation>;

  /// Pushes this rule's violations for `value` into `out`. A tree calls
  /// this, not `validate`.
  ///
  /// With `report_all`, every violation is wanted, at every depth: pass the
  /// flag on to any rules this one holds. Without it, stop after the first
  /// failing part.
  fn collect(&self, value: &T, report_all: bool, out: &mut Violations) {
    let _ = report_all;
    if let Err(violation) = self.validate(value) {
      out.push(violation);
    }
  }
}

/// The first violation `rule` collects for `value`: the body of `validate`
/// for a rule that overrides [`Validate::collect`].
pub fn first_violation<T: ?Sized>(
  rule: &(impl Validate<T> + ?Sized),
  value: &T,
) -> Result<(), Violation> {
  let mut out = Violations::new();
  rule.collect(value, false, &mut out);
  out.into_iter().next().map_or(Ok(()), Err)
}

/// A value type that names the rule type its fields take, so that
/// `#[derive(Fieldset)]` can build a `Field` for it. Implemented for
/// `String`, the number types and the standard collections; implement it
/// for a value type of your own.
#[diagnostic::on_unimplemented(
  message = "`{Self}` does not say which rules it takes",
  note = "implement `Validatable` for it, or use `#[field(nested)]` if it derives `Fieldset`"
)]
pub trait Validatable {
  type Rule: Validate<Self>;
}

/// A tree of rules.
///
/// `L` is the leaf type: the individual rule. A leaf that does not
/// apply to a value type cannot be put in that value's rules, because `Rules::validate` needs
/// `L: Validate<T>`.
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
  /// Reports every violation of the inner tree. Without it, a tree stops at
  /// its first.
  ReportAll(Box<Rules<L>>),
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

  /// Merges two trees into one that requires both, as if their rules had
  /// been written in one list: `All` is flattened on both sides, where `and`
  /// keeps `other` as one item. The result reports all violations if either
  /// tree did.
  pub fn merge(self, other: impl Into<Rules<L>>) -> Self {
    fn parts<L>(rules: Rules<L>, items: &mut Vec<Rules<L>>) -> bool {
      match rules {
        Rules::ReportAll(inner) => {
          parts(*inner, items);
          true
        }
        Rules::All(mut inner) => {
          items.append(&mut inner);
          false
        }
        rules => {
          items.push(rules);
          false
        }
      }
    }

    let mut items = Vec::new();
    let first = parts(self, &mut items);
    let second = parts(other.into(), &mut items);
    let merged = Rules::All(items);
    if first || second {
      merged.report_all()
    } else {
      merged
    }
  }

  /// Makes these rules report every violation instead of stopping at the
  /// first. The choice is part of the tree, so it is made where the rules
  /// are defined and is on the wire with them.
  pub fn report_all(self) -> Self {
    match self {
      Rules::ReportAll(_) => self,
      rules => Rules::ReportAll(Box::new(rules)),
    }
  }

  /// `true` if the tree as a whole reports every violation.
  pub fn reports_all(&self) -> bool {
    matches!(self, Rules::ReportAll(_))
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
      Rules::ReportAll(rules) => Rules::ReportAll(boxed(rules, f)?),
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

  /// Validates `value`. Reports the first violation and stops there, or
  /// every violation where the tree says [`report_all`](Rules::report_all).
  pub fn validate<T: ?Sized>(&self, value: &T) -> Result<(), Violations>
  where
    L: Validate<T>,
  {
    let mut out = Violations::new();
    self.run(value, false, &mut out);
    out.into_result()
  }

  /// Whether the rules pass, for `Not` and `When`. If a rule could not run
  /// (an unbound named one), that violation goes to `out` and the answer is
  /// `None`, so a negation or a condition cannot turn it into a pass.
  fn probe<T: ?Sized>(&self, value: &T, out: &mut Violations) -> Option<bool>
  where
    L: Validate<T>,
  {
    let mut attempt = Violations::new();
    self.run(value, false, &mut attempt);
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

  /// The one traversal. Pushes violations into `out`, stopping after the
  /// first failing rule unless `report_all` is set.
  pub(crate) fn run<T: ?Sized>(&self, value: &T, report_all: bool, out: &mut Violations)
  where
    L: Validate<T>,
  {
    match self {
      Rules::Rule(rule) => rule.collect(value, report_all, out),
      Rules::All(items) => {
        let before = out.len();
        for item in items {
          item.run(value, report_all, out);
          if !report_all && out.len() > before {
            return;
          }
        }
      }
      Rules::Any(items) => {
        let mut failures = Violations::new();
        for item in items {
          let mut attempt = Violations::new();
          item.run(value, report_all, &mut attempt);
          if attempt.is_empty() {
            return;
          }
          if failures.is_empty() || report_all {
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
        (Some(true), _) => then.run(value, report_all, out),
        (Some(false), Some(rules)) => rules.run(value, report_all, out),
        _ => {}
      },
      Rules::ReportAll(rules) => rules.run(value, true, out),
      Rules::WithMessage { rules, message } => {
        let mut inner = Violations::new();
        rules.run(value, report_all, &mut inner);
        for violation in inner.iter_mut() {
          violation.set_message(message);
        }
        out.append(&mut inner);
      }
    }
  }
}
