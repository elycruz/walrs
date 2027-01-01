//! HTML constraint attributes for the part of a rule a browser can enforce.
//!
//! The attributes are for pages without JavaScript. They never make the
//! browser stricter than the server: what HTML cannot express exactly is
//! left out. Where JavaScript runs, send it the whole rule instead: `Rule`
//! and `Field` serialize to JSON, `Any`, `Not` and `When` included.

use crate::field::{Field, Presence};
use crate::number::{NumCheck, Number};
use crate::rule::Rule;
use crate::string::StrCheck;

/// An attribute name and value. A boolean attribute has an empty value.
pub type Attribute = (&'static str, String);

/// A leaf that may have HTML constraint attributes.
pub trait HtmlConstraints {
  /// Pushes this check's attributes, if HTML has an exact equivalent.
  fn html_attributes(&self, out: &mut Vec<Attribute>);
}

/// Matches any value with at least one non-whitespace character.
const NOT_BLANK_PATTERN: &str = r"[\s\S]*\S[\s\S]*";

impl HtmlConstraints for StrCheck {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      // `required` alone accepts whitespace-only input, so blankness is a
      // pattern. Browsers skip `pattern` on an empty value; whether empty
      // is allowed is the field's presence.
      StrCheck::NotBlank => out.push(("pattern", NOT_BLANK_PATTERN.to_owned())),
      StrCheck::MinLength(n) => out.push(("minlength", n.to_string())),
      StrCheck::MaxLength(n) => out.push(("maxlength", n.to_string())),
      StrCheck::ExactLength(n) => {
        out.push(("minlength", n.to_string()));
        out.push(("maxlength", n.to_string()));
      }
      StrCheck::Pattern(pattern) => out.push(("pattern", pattern.to_html_pattern())),
      StrCheck::Email(_) => out.push(("type", "email".to_owned())),
      StrCheck::Equals(_) | StrCheck::OneOf(_) | StrCheck::Hostname(_) | StrCheck::Named(_) => {}
    }
  }
}

impl<N: Number> HtmlConstraints for NumCheck<N> {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      NumCheck::Min(n) => out.push(("min", n.to_string())),
      NumCheck::Max(n) => out.push(("max", n.to_string())),
      NumCheck::Range { min, max } => {
        out.push(("min", min.to_string()));
        out.push(("max", max.to_string()));
      }
      NumCheck::Step { min, step } => {
        out.push(("min", min.to_string()));
        out.push(("step", step.to_string()));
      }
      NumCheck::Equals(_) | NumCheck::OneOf(_) => {}
    }
  }
}

impl<L: HtmlConstraints> Rule<L> {
  /// The attributes for the checks that always apply: leaves reached
  /// through `All` and `WithMessage`. `Any`, `Not` and `When` emit nothing.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut raw = Vec::new();
    self.collect_attributes(&mut raw);
    merge(raw)
  }

  fn collect_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      Rule::Leaf(leaf) => leaf.html_attributes(out),
      Rule::All(rules) => rules.iter().for_each(|rule| rule.collect_attributes(out)),
      Rule::WithMessage { rule, .. } => rule.collect_attributes(out),
      Rule::Any(_) | Rule::Not(_) | Rule::When { .. } => {}
    }
  }
}

/// An element takes each attribute once. Several patterns become one that
/// requires all of them; any other attribute given two different values is
/// left out, and `step` goes with its `min`.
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
  if dropped.contains(&"min") {
    out.retain(|(name, _)| *name != "step");
  }
  out
}

impl<T: ?Sized, L: HtmlConstraints> Field<T, L> {
  /// `required` when the field is, then the rule's attributes.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut out = Vec::new();
    if self.presence == Presence::Required {
      out.push(("required", String::new()));
    }
    if let Some(rule) = &self.rule {
      out.extend(rule.html_attributes());
    }
    out
  }
}
