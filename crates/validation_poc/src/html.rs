//! HTML constraint attributes for the part of a constraint tree a browser can enforce.
//!
//! The attributes are for pages without JavaScript. They never make the
//! browser stricter than the server: what HTML cannot express exactly is
//! left out. Where JavaScript runs, send it the whole tree instead: `Constraints`
//! and `Field` serialize to JSON, `Any`, `Not` and `When` included.

use crate::constraints::Constraints;
use crate::field::{Field, Presence};
use crate::number::{NumConstraint, Number};
use crate::string::StrConstraint;

/// An attribute name and value. A boolean attribute has an empty value.
pub type Attribute = (&'static str, String);

/// A leaf that may have HTML constraint attributes.
pub trait ToHtmlAttributes {
  /// Pushes this constraint's attributes, if HTML has an exact equivalent.
  fn html_attributes(&self, out: &mut Vec<Attribute>);
}

/// Matches any value with at least one non-whitespace character.
const NOT_BLANK_PATTERN: &str = r"[\s\S]*\S[\s\S]*";

impl ToHtmlAttributes for StrConstraint {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      // `required` alone accepts whitespace-only input, so blankness is a
      // pattern. Browsers skip `pattern` on an empty value; whether empty
      // is allowed is the field's presence.
      StrConstraint::NotBlank => out.push(("pattern", NOT_BLANK_PATTERN.to_owned())),
      StrConstraint::MinLength(n) => out.push(("minlength", n.to_string())),
      StrConstraint::MaxLength(n) => out.push(("maxlength", n.to_string())),
      StrConstraint::ExactLength(n) => {
        out.push(("minlength", n.to_string()));
        out.push(("maxlength", n.to_string()));
      }
      StrConstraint::Pattern(pattern) => out.push(("pattern", pattern.to_html_pattern())),
      StrConstraint::Email(_) => out.push(("type", "email".to_owned())),
      StrConstraint::Equals(_)
      | StrConstraint::OneOf(_)
      | StrConstraint::Hostname(_)
      | StrConstraint::Named(_) => {}
    }
  }
}

impl<N: Number> ToHtmlAttributes for NumConstraint<N> {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      NumConstraint::Min(n) => out.push(("min", n.to_string())),
      NumConstraint::Max(n) => out.push(("max", n.to_string())),
      NumConstraint::Range { min, max } => {
        out.push(("min", min.to_string()));
        out.push(("max", max.to_string()));
      }
      NumConstraint::Step { min, step } => {
        out.push(("min", min.to_string()));
        out.push(("step", step.to_string()));
      }
      NumConstraint::Equals(_) | NumConstraint::OneOf(_) => {}
    }
  }
}

impl<L: ToHtmlAttributes> Constraints<L> {
  /// The attributes for the constraints that always apply: leaves reached
  /// through `All` and `WithMessage`. `Any`, `Not` and `When` emit nothing.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut raw = Vec::new();
    self.collect_attributes(&mut raw);
    merge(raw)
  }

  fn collect_attributes(&self, out: &mut Vec<Attribute>) {
    match self {
      Constraints::Leaf(leaf) => leaf.html_attributes(out),
      Constraints::All(constraints) => constraints
        .iter()
        .for_each(|constraints| constraints.collect_attributes(out)),
      Constraints::WithMessage { constraints, .. } => constraints.collect_attributes(out),
      Constraints::Any(_) | Constraints::Not(_) | Constraints::When { .. } => {}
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

impl<T: ?Sized, L: ToHtmlAttributes> Field<T, L> {
  /// `required` when the field is, then the constraints' attributes.
  pub fn html_attributes(&self) -> Vec<Attribute> {
    let mut out = Vec::new();
    if self.presence == Presence::Required {
      out.push(("required", String::new()));
    }
    if let Some(constraints) = &self.constraints {
      out.extend(constraints.html_attributes());
    }
    out
  }
}
