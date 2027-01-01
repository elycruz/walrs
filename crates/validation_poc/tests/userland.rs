//! What an application can add without touching this crate: each test
//! plugs a type of its own into one of the crate's traits.

use serde::Serialize;
use std::fmt;
use walrs_validation_poc::*;

fn paths_and_codes(result: Result<(), Violations>) -> Vec<String> {
  result
    .err()
    .map(|violations| {
      violations
        .iter()
        .map(|v| format!("{}{}", v.path(), v.code().as_str()))
        .collect()
    })
    .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// `Validate`: a value type and a rule of one's own
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
struct Sku(u32);

#[derive(Debug, Clone, PartialEq, Serialize)]
enum SkuRule {
  Even,
  Below(u32),
}

impl Validate<Sku> for SkuRule {
  fn validate(&self, sku: &Sku) -> Result<(), Violation> {
    match self {
      SkuRule::Even if sku.0 % 2 != 0 => Err(Violation::new(ViolationCode::Custom("sku_odd"))),
      SkuRule::Below(max) if sku.0 >= *max => {
        Err(Violation::new(ViolationCode::Custom("sku_too_big")).with("max", *max as usize))
      }
      _ => Ok(()),
    }
  }
}

impl Validatable for Sku {
  type Rule = SkuRule;
}

impl ToHtmlAttributes for SkuRule {
  fn html_attributes(&self, out: &mut Vec<Attribute>) {
    if let SkuRule::Below(max) = self {
      out.push(("max", (max - 1).to_string()));
    }
  }
}

fn sku_rules() -> Rules<SkuRule> {
  Rules::from(SkuRule::Even).and(SkuRule::Below(100))
}

#[test]
fn own_rule_type_gets_the_whole_tree() {
  assert!(sku_rules().validate(&Sku(42)).is_ok());
  assert_eq!(
    paths_and_codes(sku_rules().validate(&Sku(101))),
    ["sku_odd"]
  );
  assert_eq!(
    paths_and_codes(sku_rules().report_all().validate(&Sku(101))),
    ["sku_odd", "sku_too_big"]
  );
  assert!(sku_rules().not().passes(&Sku(101)));

  // Serialization and HTML attributes come with the traits it implements.
  assert_eq!(
    serde_json::to_value(sku_rules()).unwrap(),
    serde_json::json!({"type": "all", "config": ["Even", {"Below": 100}]})
  );
  assert_eq!(sku_rules().html_attributes(), [("max", "99".to_owned())]);
}

// ---------------------------------------------------------------------------
// `Validate::collect`: a rule that reports several violations
// ---------------------------------------------------------------------------

struct Pair {
  low: u32,
  high: u32,
}

/// Checks both halves; reports one violation per bad half.
struct BothBelow(u32);

impl Validate<Pair> for BothBelow {
  fn validate(&self, pair: &Pair) -> Result<(), Violation> {
    first_violation(self, pair)
  }

  fn collect(&self, pair: &Pair, report_all: bool, out: &mut Violations) {
    for (i, half) in [pair.low, pair.high].into_iter().enumerate() {
      if half >= self.0 {
        out.push(Violation::new(ViolationCode::RangeOverflow).at_index(i));
        if !report_all {
          return;
        }
      }
    }
  }
}

#[test]
fn own_rule_can_report_several_violations() {
  let pair = Pair { low: 9, high: 9 };
  let rules = Rules::from(BothBelow(5));

  assert_eq!(
    BothBelow(5).validate(&pair).unwrap_err().path().to_string(),
    "[0]"
  );
  assert_eq!(
    paths_and_codes(rules.validate(&pair)),
    ["[0]range_overflow"]
  );
  // `report_all` reaches the rule through the tree, whatever wraps it.
  let wrapped = Rules::from(BothBelow(5))
    .with_message_key("pair-too-big")
    .when(BothBelow(100))
    .report_all();
  assert_eq!(
    paths_and_codes(wrapped.validate(&pair)),
    ["[0]range_overflow", "[1]range_overflow"]
  );
}

// ---------------------------------------------------------------------------
// `Collection`: a collection type of one's own
// ---------------------------------------------------------------------------

struct Basket(Vec<Sku>);

impl Collection for Basket {
  type Item = Sku;

  fn len(&self) -> usize {
    self.0.len()
  }

  fn items(&self) -> impl Iterator<Item = &Sku> {
    self.0.iter()
  }
}

#[test]
fn own_collection_takes_collection_rules() {
  let rules = Rules::from(CollectionRule::MaxLength(2)).and(CollectionRule::Each(sku_rules()));
  let basket = Basket(vec![Sku(2), Sku(101), Sku(7)]);

  assert!(!basket.is_empty());
  assert_eq!(paths_and_codes(rules.validate(&basket)), ["too_long"]);
  assert_eq!(
    paths_and_codes(rules.report_all().validate(&basket)),
    ["too_long", "[1]sku_odd", "[1]sku_too_big", "[2]sku_odd"]
  );
}

// ---------------------------------------------------------------------------
// `Number`: a numeric type of one's own
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
struct Cents(i64);

impl fmt::Display for Cents {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "{}.{:02}", self.0 / 100, self.0 % 100)
  }
}

impl Number for Cents {
  fn to_param(self) -> Param {
    Param::Str(self.to_string())
  }
  fn is_finite_number(self) -> bool {
    true
  }
  fn is_positive(self) -> bool {
    self.0 > 0
  }
  fn is_on_step(self, base: Self, step: Self) -> bool {
    self.0.is_on_step(base.0, step.0)
  }
}

#[test]
fn own_number_type_takes_numeric_rules() {
  let price = Rules::from(NumRule::Min(Cents(100)))
    .and(NumRule::Step {
      base: Cents(0),
      step: Cents(25),
    })
    .report_all();
  assert!(price.bind().is_ok());
  assert!(price.validate(&Cents(150)).is_ok());

  let err = price.validate(&Cents(60)).unwrap_err();
  assert_eq!(
    err.to_string(),
    "Value must be at least 1.00.; Value must be 0.00 plus a multiple of 0.25."
  );
  assert_eq!(
    price.html_attributes(),
    [("min", "1.00".to_owned()), ("step", "0.25".to_owned())]
  );
}

// ---------------------------------------------------------------------------
// `Messages`, `Parse`: a catalogue and a parser of one's own
// ---------------------------------------------------------------------------

struct Shouting;

impl Messages for Shouting {
  fn render(&self, v: &Violation, locale: Option<&str>) -> String {
    English.render(v, locale).to_uppercase()
  }
}

struct SkuParse;

impl Parse<str> for SkuParse {
  type Out = Sku;

  fn parse(&self, raw: &str) -> Result<Sku, Violation> {
    raw
      .strip_prefix("SKU-")
      .and_then(|digits| digits.parse().ok())
      .map(Sku)
      .ok_or_else(|| Violation::new(ViolationCode::BadInput))
  }
}

#[test]
fn own_catalogue_and_parser() {
  assert_eq!(SkuParse.parse("SKU-42"), Ok(Sku(42)));
  let err = SkuParse.parse("42").unwrap_err();
  assert_eq!(Shouting.render(&err, None), "VALUE COULD NOT BE READ.");
}

// ---------------------------------------------------------------------------
// `Validatable`: the derive builds fields for one's own value types
// ---------------------------------------------------------------------------

#[derive(Fieldset)]
#[fieldset(report_all = true)]
struct Order {
  #[field(rules = sku_rules())]
  sku: Sku,
  #[field(rules = SkuRule::Even)]
  gift: Option<Sku>,
  #[field(rules = Rules::from(CollectionRule::MinLength(1)).and(CollectionRule::Each(sku_rules())))]
  extras: Vec<Sku>,
  #[field(rules = NumRule::Min(Cents(1)))]
  total: Cents,
}

#[test]
fn derive_builds_fields_for_own_value_types() {
  let order = Order {
    sku: Sku(101),
    gift: None,
    extras: vec![Sku(4), Sku(3)],
    total: Cents(0),
  };
  assert_eq!(
    order.validate().unwrap_err().to_string(),
    "sku: Value is invalid.; sku: Value is invalid.; \
     extras[1]: Value is invalid.; total: Value must be at least 0.01."
  );
  assert_eq!(Order::gift_field().presence, Presence::Optional);
  assert_eq!(
    Order::sku_field().html_attributes()[1],
    ("max", "99".to_owned())
  );
}
