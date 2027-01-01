//! HTML constraint attributes for the part of a rule tree a browser can enforce.
//!
//! The attributes are for pages without JavaScript. They never make the
//! browser stricter than the server: what HTML cannot express exactly is
//! left out. Where JavaScript runs, send it the whole tree instead: `Rules`
//! and `Field` serialize to JSON, `Any`, `Not` and `When` included.

use crate::field::{Field, Presence};
use crate::number::{NumRule, Number};
use crate::rules::Rules;
use crate::string::StrRule;

/// An attribute name and value. A boolean attribute has an empty value.
pub type Attribute = (&'static str, String);

/// A leaf that may have HTML constraint attributes.
pub trait ToHtmlAttributes {
  /// Pushes this rule's attributes, if HTML has an exact equivalent.
  fn html_attributes(&self, out: &mut Vec<Attribute>);
}

/// Not an attribute: carries a step's base to `merge`, which decides whether
/// the browser would count from an equivalent one.
const STEP_BASE: &str = "\0step-base";

/// Matches any value with at least one non-whitespace character.
const NOT_BLANK_PATTERN: &str = r"[\s\S]*\S[\s\S]*";

impl ToHtmlAttributes for StrRule {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      // `required` alone accepts whitespace-only input, so blankness is a
      // pattern. Browsers skip `pattern` on an empty value; whether empty
      // is allowed is the field's presence.
      StrRule::NotBlank => out.push(("pattern", NOT_BLANK_PATTERN.to_owned())),
      StrRule::MinLength(n) => out.push(("minlength", n.to_string())),
      StrRule::MaxLength(n) => out.push(("maxlength", n.to_string())),
      StrRule::ExactLength(n) => {
        out.push(("minlength", n.to_string()));
        out.push(("maxlength", n.to_string()));
      }
      StrRule::Pattern(pattern) => out.push(("pattern", pattern.to_html_pattern())),
      StrRule::Email(_) => out.push(("type", "email".to_owned())),
      StrRule::Equals(_) | StrRule::OneOf(_) | StrRule::Hostname(_) | StrRule::Named(_) => {}
    }
  }
}

impl<N: Number> ToHtmlAttributes for NumRule<N> {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      NumRule::Min(n) => out.push(("min", n.to_string())),
      NumRule::Max(n) => out.push(("max", n.to_string())),
      NumRule::Range { min, max } => {
        out.push(("min", min.to_string()));
        out.push(("max", max.to_string()));
      }
      NumRule::Step { base, step } => {
        out.push(("step", step.to_string()));
        out.push((STEP_BASE, base.to_string()));
      }
      NumRule::Equals(_) | NumRule::OneOf(_) => {}
    }
  }
}

impl<L: ToHtmlAttributes> Rules<L> {
  /// The attributes for the rules that always apply: leaves reached
  /// through `All`, `ReportAll` and `WithMessage`. `Any`, `Not` and `When` emit nothing.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut raw = Vec::new();
    self.collect_attributes(&mut raw);
    merge(raw)
  }

  fn collect_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      Rules::Rule(leaf) => leaf.html_attributes(out),
      Rules::All(rules) => rules.iter().for_each(|rules| rules.collect_attributes(out)),
      Rules::WithMessage { rules, .. } => rules.collect_attributes(out),
      Rules::ReportAll(rules) => rules.collect_attributes(out),
      Rules::Any(_) | Rules::Not(_) | Rules::When { .. } => {}
    }
  }
}

/// An element takes each attribute once. Several patterns become one that
/// requires all of them; any other attribute given two different values is
/// left out. The browser counts steps from `min`, or from zero without one,
/// so `step` is kept only when that base is on the rule's own.
fn merge(raw: Vec<Attribute>) -> Vec<Attribute> {
  let mut out: Vec<Attribute> = Vec::new();
  let mut dropped: Vec<&'static str> = Vec::new();
  for (name, value) in raw {
    if dropped.contains(&name) {
      continue;
    }
    match out.iter().position(|(n, _)| *n == name) {
      None => out.push((name, value)),
      Some(i) if out[i].1 == value => {}
      Some(i) if name == "pattern" => {
        out[i].1 = format!("(?=(?:{})$)(?:{value})", out[i].1);
      }
      Some(i) => {
        out.remove(i);
        dropped.push(name);
      }
    }
  }
  let mut take = |name| {
    let i = out.iter().position(|(n, _)| *n == name)?;
    Some(out.remove(i).1)
  };
  let base = take(STEP_BASE);
  if let Some(step) = take("step") {
    let min = out.iter().find(|(n, _)| *n == "min").map(|(_, v)| &**v);
    if base.is_some_and(|base| same_steps(&base, min.unwrap_or("0"), &step)) {
      out.push(("step", step));
    }
  }
  out
}

/// Whether counting by `step` from `a` and from `b` lands on the same values.
fn same_steps(a: &str, b: &str, step: &str) -> bool {
  if a == b {
    return true;
  }
  match (a.parse::<f64>(), b.parse::<f64>(), step.parse::<f64>()) {
    (Ok(a), Ok(b), Ok(step)) => a.is_on_step(b, step),
    _ => false,
  }
}

impl<T: ?Sized, L: ToHtmlAttributes> Field<T, L> {
  /// `required` when the field is, then the rules' attributes.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut out = Vec::new();
    if self.presence == Presence::Required {
      out.push(("required", String::new()));
    }
    if let Some(rules) = &self.rules {
      out.extend(rules.html_attributes());
    }
    out
  }
}
