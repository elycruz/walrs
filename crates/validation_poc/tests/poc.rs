//! Pins the behaviours the redesign is meant to guarantee. Each section names
//! the finding (from the 2026-12-30 review) or design point it covers.

use serde_json::json;
use std::sync::LazyLock;
use walrs_validation_poc::*;

/// The code of the first violation, from a rule (one violation) or from
/// rules (a list).
fn code<E: Into<Violations>>(result: Result<(), E>) -> Option<ViolationCode> {
  let violations: Violations = result.err()?.into();
  violations.first().map(Violation::code)
}

fn codes(result: Result<(), Violations>) -> Vec<ViolationCode> {
  result
    .err()
    .map(|violations| violations.iter().map(Violation::code).collect())
    .unwrap_or_default()
}

/// The one violation a failing value produced.
fn only(result: Result<(), Violations>) -> Violation {
  let mut violations = result.unwrap_err().into_iter();
  let violation = violations.next().unwrap();
  assert!(violations.next().is_none());
  violation
}

// ---------------------------------------------------------------------------
// D1: one walker; composition behaves the same for every leaf kind
// ---------------------------------------------------------------------------

#[test]
fn a_rule_tree_reports_its_first_failure() {
  let rules = Rules::from(StrRule::MinLength(5)).and(StrRule::Email(Default::default()));

  assert_eq!(code(rules.validate("a")), Some(ViolationCode::TooShort));
  assert_eq!(
    code(rules.validate("abcdef")),
    Some(ViolationCode::TypeMismatch)
  );
  assert!(rules.validate("user@example.com").is_ok());
}

/// A tree stops at its first violation, or reports every one once it is
/// told to `report_all`.
#[test]
fn rules_report_first_or_all_violations() {
  let first = Rules::from(StrRule::MinLength(5)).and(StrRule::Email(Default::default()));
  let all = first.clone().report_all();

  assert_eq!(
    codes(all.validate("a")),
    [ViolationCode::TooShort, ViolationCode::TypeMismatch]
  );
  assert_eq!(codes(first.validate("a")), [ViolationCode::TooShort]);
  assert_eq!(codes(all.validate("abcdef")), [ViolationCode::TypeMismatch]);
  assert!(all.validate("user@example.com").is_ok());
  assert!(first.validate("user@example.com").is_ok());

  assert!(all.reports_all() && !first.reports_all());
  assert_eq!(all.clone().report_all(), all);

  // It is a node like any other: one part of a tree can report everything
  // it finds, and the tree around it still stops there.
  let mixed = Rules::from(StrRule::MaxLength(9))
    .and(all)
    .and(StrRule::MaxLength(0));
  assert_eq!(
    codes(mixed.validate("a")),
    [ViolationCode::TooShort, ViolationCode::TypeMismatch]
  );
}

#[test]
fn rules_collect_through_every_combinator() {
  let short = || Rules::from(StrRule::MinLength(5)).and(StrRule::ExactLength(9));

  // `Any`: every alternative's failures, or only the first alternative's.
  let any = short().or(StrRule::Email(Default::default()));
  assert_eq!(
    codes(any.clone().report_all().validate("a")),
    [
      ViolationCode::TooShort,
      ViolationCode::TooShort,
      ViolationCode::TypeMismatch
    ]
  );
  assert_eq!(codes(any.clone().validate("a")), [ViolationCode::TooShort]);
  assert!(any.validate("a@b.co").is_ok());
  assert_eq!(
    codes(Rules::<StrRule>::Any(vec![]).validate("a")),
    [ViolationCode::NoAlternatives]
  );

  // `WithMessage` relabels every violation of its inner tree.
  let err = short()
    .with_message("Bad code.")
    .report_all()
    .validate("a")
    .unwrap_err();
  assert_eq!(err.len(), 2);
  assert_eq!(err.to_string(), "Bad code.; Bad code.");
  assert_eq!(
    err.first().map(Violation::code),
    Some(ViolationCode::TooShort)
  );

  // `When` collects from whichever branch runs; `Not` yields one violation.
  let when = short()
    .when_else(StrRule::MaxLength(3), short())
    .report_all();
  assert_eq!(codes(when.clone().validate("a")).len(), 2);
  assert_eq!(codes(when.validate("abcd")).len(), 2);
  assert_eq!(
    codes(short().not().validate("123456789")),
    [ViolationCode::NegationFailed]
  );
  assert!(short().not().validate("a").is_ok());
}

/// `merge` joins two trees as if their rules had been written in one list.
#[test]
fn rule_trees_merge() {
  let base = Rules::from(StrRule::NotBlank).and(StrRule::MaxLength(5));
  let extra = Rules::from(StrRule::MinLength(3)).and(StrRule::Email(Default::default()));

  // `and` keeps the second tree as one item; `merge` flattens both.
  let merged = base.clone().merge(extra.clone());
  assert_eq!(
    merged,
    Rules::All(vec![
      StrRule::NotBlank.into(),
      StrRule::MaxLength(5).into(),
      StrRule::MinLength(3).into(),
      StrRule::Email(Default::default()).into(),
    ])
  );
  assert!(matches!(base.clone().and(extra.clone()), Rules::All(items) if items.len() == 3));
  assert_eq!(codes(merged.validate("ab")), [ViolationCode::TooShort]);

  // A single rule or a non-`All` tree is one item.
  let any = Rules::from(StrRule::Equals("a".into())).or(StrRule::Equals("b".into()));
  assert_eq!(
    Rules::from(StrRule::NotBlank).merge(any.clone()),
    Rules::All(vec![StrRule::NotBlank.into(), any])
  );
  assert_eq!(
    Rules::from(StrRule::NotBlank).merge(StrRule::MaxLength(5)),
    base
  );

  // If either tree reports all, the merged tree does, over all its rules.
  for merged in [
    base.clone().report_all().merge(extra.clone()),
    base.clone().merge(extra.clone().report_all()),
    base.clone().report_all().merge(extra.report_all()),
  ] {
    assert!(merged.reports_all());
    assert_eq!(
      codes(merged.validate("toolong")),
      [ViolationCode::TooLong, ViolationCode::TypeMismatch]
    );
  }
}

/// `report_all` reaches every depth: through each combinator, into a
/// collection's items, and into the items of a collection inside it.
#[test]
fn report_all_trickles_all_the_way_down() {
  let digits = || Rules::from(NumRule::Min(5)).and(NumRule::Equals(7));
  let rows = Rules::from(CollectionRule::ExactLength(1))
    .and(CollectionRule::Each(digits()))
    .with_message_key("row");
  let grid = Rules::from(CollectionRule::MaxLength(1))
    .and(Rules::from(CollectionRule::Each(rows)).when(CollectionRule::MinLength(1)));
  let value = vec![vec![1, 7], vec![2]];

  let found = |result: Result<(), Violations>| -> Vec<String> {
    result
      .unwrap_err()
      .iter()
      .map(|v| format!("{} {}", v.path(), v.code().as_str()))
      .collect()
  };
  assert_eq!(found(grid.validate(&value)), [" too_long"]);
  assert_eq!(
    found(grid.report_all().validate(&value)),
    [
      " too_long",
      "[0] too_long",
      "[0][0] range_underflow",
      "[0][0] not_equal",
      "[1][0] range_underflow",
      "[1][0] not_equal",
    ]
  );
}

/// The choice is part of the tree, so it is on the wire with it.
#[test]
fn report_all_round_trips() {
  let rules = Rules::from(StrRule::MinLength(3)).report_all();
  let json = serde_json::to_value(&rules).unwrap();
  assert_eq!(
    json,
    json!({"type": "report_all", "config": {"type": "min_length", "config": 3}})
  );
  assert_eq!(
    serde_json::from_value::<Rules<StrRule>>(json).unwrap(),
    rules
  );
  assert_eq!(rules.html_attributes(), attrs(&[("minlength", "3")]));
  assert!(rules.bind(&StrRegistry::new()).unwrap().reports_all());

  let violations = rules.validate("a").unwrap_err();
  assert_eq!(
    serde_json::to_value(violations.rendered(&English, None)).unwrap()[0]["message"],
    "Value length must be at least 3 (got 1)."
  );
  assert_eq!((&violations).into_iter().count(), 1);
}

/// A single rule validates by itself and returns its one violation.
#[test]
fn a_bare_leaf_validates() {
  assert_eq!(
    code(StrRule::MinLength(5).validate("a")),
    Some(ViolationCode::TooShort)
  );
  assert!(NumRule::Max(10).validate(&3).is_ok());
}

#[test]
fn any_not_when_compose() {
  let email_or_host =
    Rules::from(StrRule::Email(Default::default())).or(StrRule::Hostname(Default::default()));
  assert!(email_or_host.validate("example.com").is_ok());
  // The first alternative's failure is the one reported.
  assert_eq!(
    code(email_or_host.validate("!!")),
    Some(ViolationCode::TypeMismatch)
  );

  // B7: an empty `Any` fails instead of passing.
  let empty = Rules::<StrRule>::Any(vec![]);
  assert_eq!(
    code(empty.validate("x")),
    Some(ViolationCode::NoAlternatives)
  );

  let not_admin = Rules::from(StrRule::Equals("admin".into())).not();
  assert!(not_admin.validate("alice").is_ok());
  assert_eq!(
    code(not_admin.validate("admin")),
    Some(ViolationCode::NegationFailed)
  );

  // The condition is itself a rule tree, so there is no separate `Condition` type
  // and no second evaluation path (C11).
  let starts_with_a = StrRule::pattern("^a").unwrap();
  let rules = Rules::from(StrRule::MinLength(5)).when_else(starts_with_a, StrRule::MaxLength(2));
  assert!(rules.validate("apple").is_ok());
  assert_eq!(code(rules.validate("ab")), Some(ViolationCode::TooShort));
  assert!(rules.validate("zz").is_ok());
  assert_eq!(code(rules.validate("zzz")), Some(ViolationCode::TooLong));
}

#[test]
fn numeric_rules_use_the_same_tree() {
  let rules =
    Rules::from(NumRule::Range { min: 0, max: 100 }).and(NumRule::Step { base: 0, step: 5 });
  assert!(rules.validate(&50).is_ok());
  assert_eq!(
    code(rules.validate(&-5)),
    Some(ViolationCode::RangeUnderflow)
  );
  assert_eq!(code(rules.validate(&7)), Some(ViolationCode::StepMismatch));
  assert_eq!(
    code(rules.validate(&105)),
    Some(ViolationCode::RangeOverflow)
  );
}

/// D1 / #344: a user type only needs a `Validate` impl for its own leaf.
#[test]
fn userland_value_type_and_leaf() {
  struct UserId(u64);
  enum IdCheck {
    NonZero,
    Below(u64),
  }
  impl Validate<UserId> for IdCheck {
    fn validate(&self, value: &UserId) -> Result<(), Violation> {
      let ok = match self {
        IdCheck::NonZero => value.0 != 0,
        IdCheck::Below(n) => value.0 < *n,
      };
      if ok {
        Ok(())
      } else {
        Err(Violation::new(ViolationCode::Custom("user_id")))
      }
    }
  }

  let rules = Rules::from(IdCheck::NonZero).and(IdCheck::Below(1000));
  assert!(rules.validate(&UserId(7)).is_ok());
  assert_eq!(
    code(rules.validate(&UserId(0))),
    Some(ViolationCode::Custom("user_id"))
  );
}

// ---------------------------------------------------------------------------
// Leaf fixes carried into the port
// ---------------------------------------------------------------------------

/// C1, C2. A step is alignment to a base, with no bound of its own.
#[test]
fn step_aligns_to_its_base_and_never_panics() {
  let odd = Rules::from(NumRule::Step { base: 1, step: 2 });
  assert!(odd.validate(&1).is_ok());
  assert!(odd.validate(&7).is_ok());
  assert_eq!(code(odd.validate(&4)), Some(ViolationCode::StepMismatch));
  assert!(odd.validate(&-1).is_ok());
  let err = only(odd.validate(&4));
  assert_eq!(err.param("base"), Some(&Param::Int(1)));
  assert_eq!(err.to_string(), "Value must be 1 plus a multiple of 2.");

  // No overflow at the extremes, and no panic on a step `bind` would reject.
  let wide = Rules::from(NumRule::Step {
    base: i32::MIN,
    step: 2,
  });
  assert!(wide.validate(&(i32::MAX - 1)).is_ok());
  assert!(wide.validate(&i32::MAX).is_err());
  for step in [-1, 0] {
    let rules = Rules::from(NumRule::Step {
      base: i32::MIN,
      step,
    });
    let _ = rules.validate(&i32::MIN);
    let _ = rules.validate(&i32::MAX);
  }

  for (value, base, step, expected) in [
    (0.3, 0.0, 0.1, true),
    (0.7, 0.0, 0.1, true),
    (1e9, 0.0, 0.1, true),
    (2.5, 0.0, 0.5, true),
    (0.75, 0.25, 0.1, true),
    (0.35, 0.0, 0.1, false),
    (1_000_000_000.35, 0.0, 0.1, false),
    (1_000_000_000.31, 0.0, 0.1, false),
    (1_000_000_000_000_000.5, 0.0, 1.0, false),
    (f64::NAN, 0.0, 0.1, false),
    (f64::INFINITY, 0.0, 0.1, false),
    (f64::MAX, 0.0, f64::MIN_POSITIVE, false),
  ] {
    let ok = Rules::from(NumRule::Step { base, step })
      .validate(&value)
      .is_ok();
    assert_eq!(ok, expected, "{value} from {base} step {step}");
  }

  for (value, base, step, expected) in [
    (0.3_f32, 0.0, 0.1, true),
    (0.7, 0.0, 0.1, true),
    (1_000_000.0, 0.0, 0.1, true),
    (0.35, 0.0, 0.1, false),
    (1_000_000.25, 0.0, 1.0, false),
    (5_000_000.5, 0.0, 1.0, false),
    (f32::NAN, 0.0, 0.1, false),
    (f32::INFINITY, 0.0, 0.1, false),
    (f32::MAX, 0.0, f32::MIN_POSITIVE, false),
  ] {
    let ok = Rules::from(NumRule::Step { base, step })
      .validate(&value)
      .is_ok();
    assert_eq!(ok, expected, "{value} from {base} step {step}");
  }
}

/// C8
#[test]
fn exact_length_reports_the_right_direction() {
  let rules = Rules::from(StrRule::ExactLength(5));
  assert_eq!(code(rules.validate("hi")), Some(ViolationCode::TooShort));
  assert_eq!(
    code(rules.validate("hello!!")),
    Some(ViolationCode::TooLong)
  );
  assert!(rules.validate("héllo").is_ok());
}

/// A pattern searches the value; the HTML `pattern` attribute matches all of
/// it, so the attribute gets a converted form.
#[test]
fn patterns_search_and_convert_for_html() {
  let pattern = Pattern::new("^[a-z]+").unwrap();
  assert!(pattern.is_match("abc1"));
  assert!(!pattern.is_match("1abc"));
  assert_eq!(pattern.as_str(), "^[a-z]+");
  assert_eq!(pattern.to_html_pattern(), r"[\s\S]*(?:^[a-z]+)[\s\S]*");
}

/// C9, C10
#[test]
fn hostname_accepts_punycode_and_checks_ipv6_ranges() {
  let host = Rules::from(StrRule::Hostname(Default::default()));
  assert!(host.validate("example.xn--p1ai").is_ok());
  assert!(host.validate("EXAMPLE.COM.").is_ok());
  assert!(host.validate("1.2.3").is_err());
  assert!(host.validate("exa_mple.com").is_err());
  assert!(host.validate("localhost").is_err());

  let email = Rules::from(StrRule::Email(Default::default()));
  assert!(email.validate("a@example.xn--p1ai").is_ok());
  assert!(email.validate("a..b@example.com").is_err());

  let public = Rules::from(StrRule::Hostname(HostnameOptions {
    require_public_ip: true,
    ..Default::default()
  }));
  for reserved in [
    "127.0.0.1",
    "::1",
    "::ffff:127.0.0.1",
    "fe80::1",
    "fc00::1",
    "::",
  ] {
    assert!(public.validate(reserved).is_err(), "{reserved}");
  }
  for ok in ["8.8.8.8", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
    assert!(public.validate(ok).is_ok(), "{ok}");
  }
}

// ---------------------------------------------------------------------------
// D2: rules are their own wire format
// ---------------------------------------------------------------------------

/// C3, C4, C4b, A9
#[test]
fn every_rule_tree_round_trips() {
  let rules = Rules::from(StrRule::NotBlank)
    .and(Rules::from(StrRule::MinLength(3)).with_message("Too short."))
    .and(Rules::from(StrRule::MaxLength(20)).with_message_key("signup-name-too-long"))
    .and(Rules::from(StrRule::Email(Default::default())).when(StrRule::pattern("@").unwrap()))
    .and(Rules::from(StrRule::custom("not_banned", |_| Ok(()))).not());

  let value = serde_json::to_value(&rules).unwrap();
  assert_eq!(
    value,
    json!({"type": "all", "config": [
      {"type": "not_blank"},
      {"type": "with_message", "config": {
        "rules": {"type": "min_length", "config": 3},
        "message": {"text": "Too short."}
      }},
      {"type": "with_message", "config": {
        "rules": {"type": "max_length", "config": 20},
        "message": {"key": "signup-name-too-long"}
      }},
      {"type": "when", "config": {
        "condition": {"type": "pattern", "config": "@"},
        "then": {"type": "email", "config": {
          "allow_dns": true, "allow_local": false, "max_local_part_length": 64
        }}
      }},
      {"type": "not", "config": {"type": "named", "config": "not_banned"}}
    ]})
  );
  assert_eq!(
    serde_json::from_value::<Rules<StrRule>>(value).unwrap(),
    rules
  );
}

#[test]
fn option_fields_are_defaulted() {
  let rules: Rules<StrRule> =
    serde_json::from_value(json!({"type": "email", "config": {"allow_local": true}})).unwrap();
  assert_eq!(
    rules,
    Rules::Rule(StrRule::Email(EmailOptions {
      allow_local: true,
      ..Default::default()
    }))
  );
}

#[test]
fn numeric_rules_round_trip() {
  let rules = Rules::from(NumRule::Step { base: 0, step: 5 }).or(NumRule::Equals(99));
  let text = serde_json::to_string(&rules).unwrap();
  assert_eq!(
    text,
    r#"{"type":"any","config":[{"type":"step","config":{"base":0,"step":5}},{"type":"equals","config":99}]}"#
  );
  assert_eq!(
    serde_json::from_str::<Rules<NumRule<i32>>>(&text).unwrap(),
    rules
  );
  // A step has no default base.
  assert!(
    serde_json::from_value::<Rules<NumRule<i32>>>(json!({"type": "step", "config": {"step": 5}}))
      .is_err()
  );
}

/// B4, B8: configuration mistakes are reported before any value is checked.
#[test]
fn config_errors_surface_at_parse_or_bind() {
  // A bad regex cannot be constructed or deserialized.
  assert!(matches!(
    StrRule::pattern("("),
    Err(ConfigError::InvalidPattern { .. })
  ));
  let err = serde_json::from_value::<StrRule>(json!({"type": "pattern", "config": "("}))
    .unwrap_err()
    .to_string();
  assert!(err.starts_with("invalid pattern `(`"), "{err}");

  assert_eq!(
    Rules::from(StrRule::named("nope"))
      .bind(&StrRegistry::new())
      .unwrap_err(),
    ConfigError::UnknownRule("nope".into())
  );

  assert!(matches!(
    Rules::from(NumRule::Range { min: 10, max: 0 }).bind(),
    Err(ConfigError::InvertedRange { .. })
  ));
  for step in [0.0, -0.5] {
    assert_eq!(
      Rules::from(NumRule::Step { base: 0.0, step })
        .bind()
        .unwrap_err(),
      ConfigError::NonPositiveStep
    );
  }
  assert!(Rules::from(NumRule::Min(f64::NAN)).bind().is_err());
  assert!(Rules::from(NumRule::Min(1)).bind().is_ok());
}

fn reserved_names() -> StrRegistry {
  let mut registry = StrRegistry::new();
  registry.register("not_banned", |value: &str| {
    if value == "root" {
      Err(
        Violation::new(ViolationCode::Custom("reserved_name"))
          .with_message("That name is reserved."),
      )
    } else {
      Ok(())
    }
  });
  registry
}

#[test]
fn named_checks_bind_from_the_registry() {
  let parsed: Rules<StrRule> = serde_json::from_value(json!({"type": "all", "config": [
    {"type": "min_length", "config": 2},
    {"type": "named", "config": "not_banned"}
  ]}))
  .unwrap();
  let rules = parsed.bind(&reserved_names()).unwrap();

  assert!(rules.validate("alice").is_ok());
  let err = only(rules.validate("root"));
  assert_eq!(err.to_string(), "That name is reserved.");
  assert_eq!(err.code().as_str(), "reserved_name");
}

/// A named rule that was never bound fails, and neither `Not` nor a `When`
/// condition can turn that failure into a pass.
#[test]
fn unbound_named_checks_never_pass() {
  let unbound = || Rules::from(StrRule::named("not_banned"));
  let fault = Some(ViolationCode::UnboundRule);

  assert_eq!(code(unbound().validate("alice")), fault);
  assert_eq!(code(unbound().not().validate("alice")), fault);
  assert_eq!(
    code(
      Rules::from(StrRule::MinLength(1))
        .when(unbound())
        .validate("alice")
    ),
    fault
  );
  assert!(!unbound().not().passes("alice"));
  assert!(
    unbound()
      .not()
      .bind(&reserved_names())
      .unwrap()
      .passes("root")
  );
}

// ---------------------------------------------------------------------------
// D6: violations carry data; messages render late
// ---------------------------------------------------------------------------

/// C5
#[test]
fn violations_carry_parameters() {
  // A validator by itself returns its one violation.
  let err = StrRule::MinLength(3).validate("a").unwrap_err();
  let v = &err;
  assert_eq!(v.code(), ViolationCode::TooShort);
  assert_eq!(v.param("min"), Some(&Param::Int(3)));
  assert_eq!(v.param("actual"), Some(&Param::Int(1)));
  assert_eq!(v.to_string(), "Value length must be at least 3 (got 1).");
  assert_eq!(
    serde_json::to_value(v).unwrap(),
    json!({"code": "too_short", "params": {"min": 3, "actual": 1}})
  );
}

/// An app's locale file, in the shape rust-i18n loads: dotted keys per
/// locale, `%{name}` placeholders. No `Messages` impl is written for it.
fn locale_file(key: &str, locale: Option<&str>) -> Option<String> {
  let text = match (locale?, key) {
    ("es", "validation.too_short.message") => "Mínimo %{min} caracteres (hay %{actual}).",
    ("es", "validation.signup-password-short.message") => "La contraseña es demasiado corta.",
    _ => return None,
  };
  Some(text.to_owned())
}

fn catalogue() -> impl Messages {
  Templates(|id: &str, locale: Option<&str>| {
    locale_file(&format!("validation.{id}.message"), locale)
  })
}

#[test]
fn messages_come_from_the_apps_catalogue() {
  // A validator by itself returns its one violation.
  let err = StrRule::MinLength(3).validate("a").unwrap_err();
  let v = &err;
  assert_eq!(
    catalogue().render(v, Some("es")),
    "Mínimo 3 caracteres (hay 1)."
  );
  assert_eq!(
    catalogue().render(v, None),
    "Value length must be at least 3 (got 1)."
  );

  // Rendered text is added only when a catalogue is supplied.
  assert_eq!(
    serde_json::to_value(err.rendered(&catalogue(), Some("es"))).unwrap(),
    json!({
      "code": "too_short",
      "params": {"min": 3, "actual": 1},
      "message": "Mínimo 3 caracteres (hay 1)."
    })
  );
}

#[test]
fn message_keys_make_overrides_translatable() {
  let rules = Rules::from(StrRule::MinLength(8)).with_message_key("signup-password-short");
  let err = only(rules.validate("abc"));
  let v = &err;

  assert_eq!(v.message_key(), Some("signup-password-short"));
  assert_eq!(
    catalogue().render(v, Some("es")),
    "La contraseña es demasiado corta."
  );
  // The built-in catalogue does not know the key and uses its own text.
  assert_eq!(v.to_string(), "Value length must be at least 8 (got 3).");
  assert_eq!(
    serde_json::to_value(v).unwrap(),
    json!({
      "code": "too_short",
      "params": {"min": 8, "actual": 3},
      "message_key": "signup-password-short"
    })
  );
}

#[test]
fn with_message_overrides_text_but_keeps_code_and_params() {
  let rules = Rules::from(StrRule::MinLength(8)).with_message("Password too short.");
  let err = only(rules.validate("abc"));
  let v = &err;
  assert_eq!(v.to_string(), "Password too short.");
  assert_eq!(v.code(), ViolationCode::TooShort);
  assert_eq!(v.param("min"), Some(&Param::Int(8)));
}

// ---------------------------------------------------------------------------
// "Each item": one tree mixes rules on a list with rules on its items
// ---------------------------------------------------------------------------

fn tag_rules() -> Rules<CollectionRule<StrRule>> {
  Rules::from(CollectionRule::MinLength(1))
    .and(CollectionRule::MaxLength(3))
    .and(CollectionRule::Each(
      Rules::from(StrRule::MinLength(2)).and(StrRule::pattern("^[a-z]+$").unwrap()),
    ))
}

#[test]
fn each_item_reports_the_items_index() {
  let tags = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
  let all = tag_rules().report_all();
  let first = tag_rules();

  assert!(all.validate(&tags(&["rust", "web"])).is_ok());
  assert_eq!(codes(all.validate(&tags(&[]))), [ViolationCode::TooShort]);

  let err = all.validate(&tags(&["ok", "X", "fine", "9"])).unwrap_err();
  let found: Vec<_> = err
    .iter()
    .map(|v| (v.path().to_string(), v.code()))
    .collect();
  assert_eq!(
    found,
    [
      (String::new(), ViolationCode::TooLong),
      ("[1]".into(), ViolationCode::TooShort),
      ("[1]".into(), ViolationCode::PatternMismatch),
      ("[3]".into(), ViolationCode::TooShort),
      ("[3]".into(), ViolationCode::PatternMismatch),
    ]
  );
  assert_eq!(err.first().unwrap().param("actual"), Some(&Param::Int(4)));
  assert_eq!(
    serde_json::to_value(&err).unwrap()[1],
    json!({"path": "[1]", "code": "too_short", "params": {"min": 2, "actual": 1}})
  );

  // Stop-on-first reaches into the items; a bare tree does the same.
  assert_eq!(
    codes(first.validate(&tags(&["X", "Y"]))),
    [ViolationCode::TooShort]
  );
  let each = CollectionRule::Each(Rules::from(StrRule::MinLength(2)));
  let violation = each.validate(&tags(&["ok", "X"])).unwrap_err();
  assert_eq!(violation.path(), &Path::root().index(1));
  assert!(each.validate(tags(&["ok"]).as_slice()).is_ok());

  // It composes like any other leaf.
  let none_blank = Rules::from(CollectionRule::Each(Rules::from(StrRule::NotBlank)));
  assert!(none_blank.clone().not().validate(&tags(&[" "])).is_ok());
  assert!(none_blank.not().validate(&tags(&["a"])).is_err());
}

#[test]
fn each_item_round_trips_and_lands_on_field_paths() {
  let json = serde_json::to_value(tag_rules()).unwrap();
  assert_eq!(
    json["config"][2],
    json!({"type": "each", "config": {"type": "all", "config": [
      {"type": "min_length", "config": 2},
      {"type": "pattern", "config": "^[a-z]+$"}
    ]}})
  );
  assert_eq!(
    serde_json::from_value::<Rules<CollectionRule<StrRule>>>(json).unwrap(),
    tag_rules()
  );

  // A field prefixes its name: `[1]` under `tags` is `tags[1]`.
  let field =
    Field::<[String], CollectionRule<StrRule>>::new("tags").rules(tag_rules().report_all());
  let mut out = FieldViolations::new();
  out.record(
    Path::field(field.name),
    field.validate(&["ok".to_owned(), "X".to_owned()]),
  );
  assert_eq!(out.at(&Path::field("tags").index(1)).count(), 2);
  assert_eq!(
    out.to_string(),
    "tags[1]: Value length must be at least 2 (got 1).; \
     tags[1]: Value does not match pattern ^[a-z]+$."
  );
}

// ---------------------------------------------------------------------------
// D3, D5: presence on the field; async rules as a separate type
// ---------------------------------------------------------------------------

#[test]
fn presence_is_decided_by_the_field() {
  let required = Field::<str, StrRule>::new("name").rules(StrRule::MinLength(2));
  let optional = Field::<str, StrRule>::new("nickname")
    .optional()
    .rules(StrRule::MinLength(2));

  assert_eq!(
    codes(required.validate_option(None)),
    [ViolationCode::ValueMissing]
  );
  assert!(optional.validate_option(None).is_ok());
  assert_eq!(
    codes(optional.validate_option(Some("a"))),
    [ViolationCode::TooShort]
  );
}

struct NameIsFree;

impl AsyncValidate<str> for NameIsFree {
  fn validate_async<'a>(&'a self, value: &'a str) -> BoxFuture<'a, Result<(), Violation>> {
    Box::pin(async move {
      if value == "taken" {
        Err(
          Violation::new(ViolationCode::Custom("name_taken"))
            .with_message("Username already taken."),
        )
      } else {
        Ok(())
      }
    })
  }
}

/// C6: a sync call cannot pretend the async rule ran.
#[tokio::test(flavor = "current_thread")]
async fn async_rules_run_after_sync_rules() {
  let field = Field::<str, StrRule>::new("username")
    .rules(StrRule::MinLength(3))
    .async_rule(NameIsFree);

  assert!(field.has_async_rules());
  assert!(field.validate_async("alice").await.is_ok());
  assert_eq!(
    field.validate_async("taken").await.unwrap_err().to_string(),
    "Username already taken."
  );
  // The sync rules fail first; the lookup is not attempted.
  assert_eq!(
    codes(field.validate_async("ab").await),
    [ViolationCode::TooShort]
  );
}

struct NeverFree;

impl AsyncValidate<str> for NeverFree {
  fn validate_async<'a>(&'a self, _value: &'a str) -> BoxFuture<'a, Result<(), Violation>> {
    Box::pin(async { Err(Violation::new(ViolationCode::Custom("never_free"))) })
  }
}

/// The async rules stop at their first failure unless the rules report all.
#[tokio::test(flavor = "current_thread")]
async fn async_rules_follow_the_rules_option() {
  let field = |report_all| {
    let rules = Rules::from(StrRule::MinLength(3));
    Field::<str, StrRule>::new("username")
      .rules(if report_all {
        rules.report_all()
      } else {
        rules
      })
      .async_rule(NameIsFree)
      .async_rule(NeverFree)
  };

  assert_eq!(
    codes(field(true).validate_async("taken").await),
    [
      ViolationCode::Custom("name_taken"),
      ViolationCode::Custom("never_free")
    ]
  );
  assert_eq!(
    codes(field(false).validate_async("taken").await),
    [ViolationCode::Custom("name_taken")]
  );

  // A field with no sync rules stops at the first, like any other.
  let bare = Field::<str, StrRule>::new("username")
    .async_rule(NameIsFree)
    .async_rule(NeverFree);
  assert_eq!(codes(bare.validate_async("taken").await).len(), 1);
}

// ---------------------------------------------------------------------------
// D7: filters and parsing
// ---------------------------------------------------------------------------

#[test]
fn filters_borrow_when_nothing_changes() {
  use std::borrow::Cow;
  assert!(matches!(
    StrFilter::Trim.apply(Cow::Borrowed(" a ")),
    Cow::Borrowed("a")
  ));
  assert!(matches!(
    StrFilter::Lowercase.apply(Cow::Borrowed("abc")),
    Cow::Borrowed(_)
  ));
  assert!(matches!(
    StrFilter::Uppercase.apply(Cow::Borrowed("ABC")),
    Cow::Borrowed(_)
  ));
  assert_eq!(
    StrFilter::apply_all(
      &[
        StrFilter::Trim,
        StrFilter::Lowercase,
        StrFilter::CollapseWhitespace
      ],
      "  Hello   World ".into()
    ),
    "hello world"
  );
}

#[test]
fn filters_apply_unicode_case_mappings() {
  use std::borrow::Cow;
  for (filter, input, expected) in [
    (StrFilter::Lowercase, "ǅ", "ǆ"),
    (StrFilter::Uppercase, "ǅ", "Ǆ"),
    (StrFilter::Lowercase, "İ", "i\u{307}"),
    (StrFilter::Uppercase, "ß", "SS"),
  ] {
    assert_eq!(filter.apply(Cow::Borrowed(input)), expected);
    assert_eq!(filter.apply(Cow::Owned(input.to_owned())), expected);
  }
}

#[test]
fn parsing_changes_type_then_numeric_rules_apply() {
  let age_rule = Rules::from(NumRule::Range { min: 0u8, max: 130 });

  let age: u8 = FromStrParse::new().parse(" 42 ").unwrap();
  assert!(age_rule.validate(&age).is_ok());

  let err = FromStrParse::<u8>::new().parse("forty").unwrap_err();
  assert_eq!(err.code(), ViolationCode::BadInput);
}

// ---------------------------------------------------------------------------
// D8: a fieldset written by hand, the way a derive would generate it
// ---------------------------------------------------------------------------

type StrField = Field<str, StrRule>;

// Rules are built once, not on every `validate()` call.
static EMAIL: LazyLock<StrField> = LazyLock::new(|| {
  StrField::new("email")
    .rules(Rules::from(StrRule::NotBlank).and(StrRule::Email(Default::default())))
});
static PASSWORD: LazyLock<StrField> =
  LazyLock::new(|| StrField::new("password").rules(StrRule::MinLength(8)));
static NICKNAME: LazyLock<StrField> = LazyLock::new(|| {
  StrField::new("nickname")
    .optional()
    .rules(Rules::from(StrRule::MinLength(2)).and(StrRule::MaxLength(20)))
});
static TAG: LazyLock<StrField> =
  LazyLock::new(|| StrField::new("tags").rules(StrRule::pattern("^[a-z]+$").unwrap()));
static CITY: LazyLock<StrField> = LazyLock::new(|| StrField::new("city").rules(StrRule::NotBlank));

#[derive(Debug, Clone, PartialEq)]
struct Address {
  city: String,
}

impl Fieldset for Address {
  fn validate(&self) -> Result<(), FieldViolations> {
    let mut out = FieldViolations::new();
    out.record(Path::field(CITY.name), CITY.validate(&self.city));
    out.into_result()
  }
}

#[derive(Debug, Clone, PartialEq)]
struct Signup {
  email: String,
  password: String,
  password_confirm: String,
  nickname: Option<String>,
  tags: Vec<String>,
  address: Address,
}

impl Fieldset for Signup {
  fn filter(mut self) -> Self {
    self.email = StrFilter::apply_all(&[StrFilter::Trim, StrFilter::Lowercase], self.email);
    self.nickname = self
      .nickname
      .map(|n| StrFilter::apply_all(&[StrFilter::Trim], n));
    self
  }

  fn validate(&self) -> Result<(), FieldViolations> {
    let mut out = FieldViolations::new();
    out.record(Path::field(EMAIL.name), EMAIL.validate(&self.email));
    out.record(
      Path::field(PASSWORD.name),
      PASSWORD.validate(&self.password),
    );
    out.record(
      Path::field(NICKNAME.name),
      NICKNAME.validate_option(self.nickname.as_deref()),
    );
    for (i, tag) in self.tags.iter().enumerate() {
      out.record(Path::field(TAG.name).index(i), TAG.validate(tag));
    }
    if let Err(nested) = self.address.validate() {
      out.nest(&Path::field("address"), nested);
    }
    if self.password != self.password_confirm {
      out.push(
        Path::root(),
        Violation::new(ViolationCode::NotEqual).with_message("Passwords must match."),
      );
    }
    out.into_result()
  }
}

fn valid_signup() -> Signup {
  Signup {
    email: "  Alice@Example.COM ".into(),
    password: "correct horse".into(),
    password_confirm: "correct horse".into(),
    nickname: None,
    tags: vec!["rust".into()],
    address: Address {
      city: "Lisbon".into(),
    },
  }
}

/// A handler can require validated input in its signature.
fn create_account(form: Validated<Signup>) -> String {
  form.email.clone()
}

#[test]
fn fieldset_sanitize_returns_validated() {
  let validated = valid_signup().sanitize().unwrap();
  assert_eq!(create_account(validated), "alice@example.com");
}

#[test]
fn fieldset_reports_structured_paths() {
  let form = Signup {
    email: "nope".into(),
    password: "short".into(),
    password_confirm: "different".into(),
    nickname: Some("x".into()),
    tags: vec!["ok".into(), "Not OK".into()],
    address: Address { city: " ".into() },
  };
  let err = form.sanitize().unwrap_err();

  assert_eq!(
    err.to_string(),
    "email: Invalid email address.; \
     password: Value length must be at least 8 (got 5).; \
     nickname: Value length must be at least 2 (got 1).; \
     tags[1]: Value does not match pattern ^[a-z]+$.; \
     address.city: Value is required.; \
     (form): Passwords must match."
  );
  assert_eq!(err.at(&Path::field("tags").index(1)).count(), 1);
  assert_eq!(err.at(&Path::root()).count(), 1);

  let json = serde_json::to_value(&err).unwrap();
  assert_eq!(
    json[3],
    json!({"path": "tags[1]", "code": "pattern_mismatch", "params": {"pattern": "^[a-z]+$"}})
  );
  assert_eq!(
    json[5],
    json!({"path": "", "code": "not_equal", "params": {}, "message": "Passwords must match."})
  );

  let rendered = serde_json::to_value(err.rendered(&English, None)).unwrap();
  assert_eq!(rendered[3]["path"], "tags[1]");
  assert_eq!(
    rendered[3]["message"],
    "Value does not match pattern ^[a-z]+$."
  );
}

// ---------------------------------------------------------------------------
// Browser side: HTML attributes without JavaScript, the JSON rules with it
// ---------------------------------------------------------------------------

fn attrs(pairs: &[(&'static str, &str)]) -> Vec<Attribute> {
  pairs.iter().map(|(k, v)| (*k, (*v).to_owned())).collect()
}

#[test]
fn string_rules_emit_html_attributes() {
  let username = StrField::new("username").rules(
    Rules::from(StrRule::MinLength(3))
      .and(StrRule::MaxLength(20))
      .and(Rules::from(StrRule::pattern("^[a-z0-9_]+$").unwrap()).with_message("Lowercase only.")),
  );
  assert_eq!(
    username.html_attributes(),
    attrs(&[
      ("required", ""),
      ("minlength", "3"),
      ("maxlength", "20"),
      ("pattern", r"[\s\S]*(?:^[a-z0-9_]+$)[\s\S]*"),
    ])
  );

  assert_eq!(
    Rules::from(StrRule::ExactLength(6)).html_attributes(),
    attrs(&[("minlength", "6"), ("maxlength", "6")])
  );

  let email = StrField::new("email")
    .optional()
    .rules(StrRule::Email(Default::default()));
  assert_eq!(email.html_attributes(), attrs(&[("type", "email")]));
}

/// `required` accepts whitespace-only input, so `NotBlank` is a pattern; a
/// second pattern is folded into the same attribute with a lookahead.
#[test]
fn not_blank_is_a_pattern_attribute() {
  assert_eq!(
    CITY.html_attributes(),
    attrs(&[("required", ""), ("pattern", r"[\s\S]*\S[\s\S]*")])
  );

  let both = Rules::from(StrRule::NotBlank).and(StrRule::pattern("^[a-z ]+$").unwrap());
  assert_eq!(
    both.html_attributes(),
    attrs(&[(
      "pattern",
      r"(?=(?:[\s\S]*\S[\s\S]*)$)(?:[\s\S]*(?:^[a-z ]+$)[\s\S]*)"
    )])
  );
}

#[test]
fn numeric_rules_emit_html_attributes() {
  let quantity =
    Rules::from(NumRule::Range { min: 1, max: 99 }).and(NumRule::Step { base: 1, step: 2 });
  assert_eq!(
    quantity.html_attributes(),
    attrs(&[("min", "1"), ("max", "99"), ("step", "2")])
  );

  // The browser counts from `min`, or from zero without one. `step` is
  // emitted only when that lands on the same values as the rule's base.
  let step = |base, step| Rules::from(NumRule::Step { base, step });
  assert_eq!(
    Rules::from(NumRule::Min(10))
      .and(step(0, 5))
      .html_attributes(),
    attrs(&[("min", "10"), ("step", "5")])
  );
  assert_eq!(step(0, 5).html_attributes(), attrs(&[("step", "5")]));
  assert_eq!(step(10, 5).html_attributes(), attrs(&[("step", "5")]));
  assert_eq!(step(1, 2).html_attributes(), attrs(&[]));
  assert_eq!(
    Rules::from(NumRule::Min(5))
      .and(step(0, 2))
      .html_attributes(),
    attrs(&[("min", "5")])
  );
  // Two different steps cannot both be `step`.
  assert_eq!(step(0, 2).and(step(0, 3)).html_attributes(), attrs(&[]));
  assert_eq!(
    Rules::from(NumRule::Step {
      base: 0.5,
      step: 0.25
    })
    .html_attributes(),
    attrs(&[("step", "0.25")])
  );
}

/// HTML has no `Any`, `Not` or `When`. They emit no attributes, and reach
/// JavaScript as part of the field's JSON.
#[test]
fn conditional_rules_go_to_javascript_as_json() {
  let contact = StrField::new("contact").optional().rules(
    Rules::from(StrRule::MaxLength(254))
      .and(
        Rules::from(StrRule::Email(Default::default())).or(StrRule::Hostname(Default::default())),
      )
      .and(Rules::from(StrRule::Equals("admin".into())).not())
      .and(Rules::from(StrRule::MinLength(6)).when(StrRule::pattern("@").unwrap())),
  );

  assert_eq!(contact.html_attributes(), attrs(&[("maxlength", "254")]));

  let json = serde_json::to_value(&contact).unwrap();
  assert_eq!(json["name"], "contact");
  assert_eq!(json["required"], false);
  let parts = &json["rules"]["config"];
  assert_eq!(parts[0], json!({"type": "max_length", "config": 254}));
  assert_eq!(parts[1]["type"], "any");
  assert_eq!(parts[1]["config"][1]["type"], "hostname");
  assert_eq!(
    parts[2],
    json!({"type": "not", "config": {"type": "equals", "config": "admin"}})
  );
  assert_eq!(
    parts[3],
    json!({"type": "when", "config": {
      "condition": {"type": "pattern", "config": "@"},
      "then": {"type": "min_length", "config": 6}
    }})
  );

  assert_eq!(
    serde_json::to_value(&*PASSWORD).unwrap(),
    json!({
      "name": "password",
      "required": true,
      "rules": {"type": "min_length", "config": 8}
    })
  );
}

/// Known cost of the untagged leaf: a typo in a leaf name gets serde's
/// generic untagged error rather than "unknown variant".
#[test]
fn unknown_leaf_type_has_a_generic_error() {
  let err = serde_json::from_value::<Rules<StrRule>>(json!({"type": "min_lenght", "config": 3}))
    .unwrap_err();
  assert_eq!(
    err.to_string(),
    "data did not match any variant of untagged enum Rules"
  );
}
