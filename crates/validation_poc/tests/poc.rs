//! Pins the behaviours the redesign is meant to guarantee. Each section names
//! the finding (from the 2026-12-30 review) or design point it covers.

use serde_json::json;
use std::sync::LazyLock;
use walrs_validation_poc::*;

fn cx() -> Context<'static> {
  Context::new()
}

fn codes(result: Result<(), Violations>) -> Vec<ViolationCode> {
  result
    .err()
    .map(|vs| vs.iter().map(Violation::code).collect())
    .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// D1: one walker; composition behaves the same for every leaf kind
// ---------------------------------------------------------------------------

#[test]
fn all_collects_every_violation_or_stops_at_first() {
  let rule = Rule::from(StrCheck::MinLength(5)).and(StrCheck::Email(Default::default()));

  assert_eq!(
    codes(rule.validate("a", &cx())),
    [ViolationCode::TooShort, ViolationCode::InvalidEmail]
  );
  assert_eq!(
    codes(rule.validate("a", &Context::fail_fast())),
    [ViolationCode::TooShort]
  );
  assert!(rule.validate("user@example.com", &cx()).is_ok());
}

#[test]
fn any_not_when_compose() {
  let email_or_host =
    Rule::from(StrCheck::Email(Default::default())).or(StrCheck::Hostname(Default::default()));
  assert!(email_or_host.validate("example.com", &cx()).is_ok());
  assert_eq!(email_or_host.validate("!!", &cx()).unwrap_err().len(), 2);

  // B7: an empty `Any` fails instead of passing.
  let empty = Rule::<StrCheck>::Any(vec![]);
  assert_eq!(
    codes(empty.validate("x", &cx())),
    [ViolationCode::NoAlternatives]
  );

  let not_admin = Rule::from(StrCheck::Equals("admin".into())).not();
  assert!(not_admin.validate("alice", &cx()).is_ok());
  assert_eq!(
    codes(not_admin.validate("admin", &cx())),
    [ViolationCode::NegationFailed]
  );

  // The condition is itself a rule, so there is no separate `Condition` type
  // and no second evaluation path (C11).
  let starts_with_a = StrCheck::pattern("^a").unwrap();
  let rule = Rule::from(StrCheck::MinLength(5)).when_else(starts_with_a, StrCheck::MaxLength(2));
  assert!(rule.validate("apple", &cx()).is_ok());
  assert_eq!(codes(rule.validate("ab", &cx())), [ViolationCode::TooShort]);
  assert!(rule.validate("zz", &cx()).is_ok());
  assert_eq!(codes(rule.validate("zzz", &cx())), [ViolationCode::TooLong]);
}

#[test]
fn numeric_rules_use_the_same_tree() {
  let rule = Rule::from(NumCheck::Min(0))
    .and(NumCheck::Max(100))
    .and(NumCheck::Step(5));
  assert!(rule.validate(&50, &cx()).is_ok());
  assert_eq!(
    codes(rule.validate(&-3, &cx())),
    [ViolationCode::RangeUnderflow, ViolationCode::StepMismatch]
  );
}

/// D1 / #344: a user type only needs a `Check` impl for its own leaf.
#[test]
fn userland_value_type_and_leaf() {
  struct UserId(u64);
  enum IdCheck {
    NonZero,
    Below(u64),
  }
  impl Check<UserId> for IdCheck {
    fn check(&self, value: &UserId, _cx: &Context<'_>) -> Result<(), Violation> {
      let ok = match self {
        IdCheck::NonZero => value.0 != 0,
        IdCheck::Below(n) => value.0 < *n,
      };
      if ok {
        Ok(())
      } else {
        Err(Violation::new(ViolationCode::Custom))
      }
    }
  }

  let rule = Rule::from(IdCheck::NonZero).and(IdCheck::Below(1000));
  assert!(rule.validate(&UserId(7), &cx()).is_ok());
  assert_eq!(rule.validate(&UserId(0), &cx()).unwrap_err().len(), 1);
}

// ---------------------------------------------------------------------------
// Leaf fixes carried into the port
// ---------------------------------------------------------------------------

/// C1, C2
#[test]
fn step_never_panics_and_handles_decimal_floats() {
  assert!(
    Rule::from(NumCheck::Step(-1))
      .validate(&i32::MIN, &cx())
      .is_ok()
  );
  assert!(Rule::from(NumCheck::Step(3)).validate(&10, &cx()).is_err());

  for (value, step, expected) in [
    (0.3, 0.1, true),
    (0.7, 0.1, true),
    (1.0, 0.1, true),
    (1e9, 0.1, true),
    (2.5, 0.5, true),
    (0.35, 0.1, false),
    (1_000_000_000.35, 0.1, false),
    (-1_000_000_000.35, 0.1, false),
    (1_000_000_000.31, 0.1, false),
    (1_000_000_000_000_000.5, 1.0, false),
    (f64::NAN, 0.1, false),
    (f64::INFINITY, 0.1, false),
    (f64::MAX, f64::MIN_POSITIVE, false),
  ] {
    let ok = Rule::from(NumCheck::Step(step))
      .validate(&value, &cx())
      .is_ok();
    assert_eq!(ok, expected, "{value} step {step}");
  }

  for (value, step, expected) in [
    (0.3_f32, 0.1, true),
    (0.7, 0.1, true),
    (1_000_000.0, 0.1, true),
    (0.35, 0.1, false),
    (1_000_000.25, 1.0, false),
    (5_000_000.5, 1.0, false),
    (-5_000_000.5, 1.0, false),
    (f32::NAN, 0.1, false),
    (f32::INFINITY, 0.1, false),
    (f32::MAX, f32::MIN_POSITIVE, false),
  ] {
    let ok = Rule::from(NumCheck::Step(step))
      .validate(&value, &cx())
      .is_ok();
    assert_eq!(ok, expected, "{value} step {step}");
  }
}

/// C8
#[test]
fn exact_length_reports_the_right_direction() {
  let rule = Rule::from(StrCheck::ExactLength(5));
  assert_eq!(codes(rule.validate("hi", &cx())), [ViolationCode::TooShort]);
  assert_eq!(
    codes(rule.validate("hello!!", &cx())),
    [ViolationCode::TooLong]
  );
  assert!(rule.validate("héllo", &cx()).is_ok());
}

/// C9, C10
#[test]
fn hostname_accepts_punycode_and_checks_ipv6_ranges() {
  let host = Rule::from(StrCheck::Hostname(Default::default()));
  assert!(host.validate("example.xn--p1ai", &cx()).is_ok());
  assert!(host.validate("EXAMPLE.COM.", &cx()).is_ok());
  assert!(host.validate("1.2.3", &cx()).is_err());
  assert!(host.validate("exa_mple.com", &cx()).is_err());
  assert!(host.validate("localhost", &cx()).is_err());

  let email = Rule::from(StrCheck::Email(Default::default()));
  assert!(email.validate("a@example.xn--p1ai", &cx()).is_ok());
  assert!(email.validate("a..b@example.com", &cx()).is_err());

  let public = Rule::from(StrCheck::Hostname(HostnameOptions {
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
    assert!(public.validate(reserved, &cx()).is_err(), "{reserved}");
  }
  for ok in ["8.8.8.8", "2606:4700:4700::1111", "::ffff:8.8.8.8"] {
    assert!(public.validate(ok, &cx()).is_ok(), "{ok}");
  }
}

// ---------------------------------------------------------------------------
// D2: plain-data spec, compiled once
// ---------------------------------------------------------------------------

/// C3, C4, C4b, A9
#[test]
fn every_spec_tree_round_trips() {
  let spec = Rule::from(StrCheckSpec::NotBlank)
    .and(Rule::from(StrCheckSpec::MinLength(3)).with_message("Too short."))
    .and(
      Rule::from(StrCheckSpec::Email(Default::default())).when(StrCheckSpec::Pattern("@".into())),
    )
    .and(Rule::from(StrCheckSpec::Named("not_banned".into())).not());

  let value = serde_json::to_value(&spec).unwrap();
  assert_eq!(
    value,
    json!({"type": "all", "config": [
      {"type": "not_blank"},
      {"type": "with_message", "config": {
        "rule": {"type": "min_length", "config": 3},
        "message": "Too short."
      }},
      {"type": "when", "config": {
        "condition": {"type": "pattern", "config": "@"},
        "then_rule": {"type": "email", "config": {
          "allow_dns": true, "allow_local": false, "max_local_part_length": 64
        }}
      }},
      {"type": "not", "config": {"type": "named", "config": "not_banned"}}
    ]})
  );
  assert_eq!(
    serde_json::from_value::<Rule<StrCheckSpec>>(value).unwrap(),
    spec
  );
}

#[test]
fn option_fields_are_defaulted() {
  let spec: Rule<StrCheckSpec> =
    serde_json::from_value(json!({"type": "email", "config": {"allow_local": true}})).unwrap();
  assert_eq!(
    spec,
    Rule::Leaf(StrCheckSpec::Email(EmailOptions {
      allow_local: true,
      ..Default::default()
    }))
  );
}

#[test]
fn numeric_specs_round_trip() {
  let spec = Rule::from(NumCheck::Range { min: 0, max: 10 }).or(NumCheck::Equals(99));
  let text = serde_json::to_string(&spec).unwrap();
  assert_eq!(
    text,
    r#"{"type":"any","config":[{"type":"range","config":{"min":0,"max":10}},{"type":"equals","config":99}]}"#
  );
  assert_eq!(
    serde_json::from_str::<Rule<NumCheck<i32>>>(&text).unwrap(),
    spec
  );
}

/// B4, B8: configuration mistakes are compile errors, not user violations.
#[test]
fn config_errors_surface_at_compile() {
  let registry = StrRegistry::new();

  let bad_regex = Rule::from(StrCheckSpec::MinLength(1)).and(StrCheckSpec::Pattern("(".into()));
  assert!(matches!(
    bad_regex.compile(&registry),
    Err(ConfigError::InvalidPattern { .. })
  ));

  let unknown = Rule::from(StrCheckSpec::Named("nope".into()));
  assert_eq!(
    unknown.compile(&registry).unwrap_err(),
    ConfigError::UnknownCheck("nope".into())
  );

  assert!(matches!(
    Rule::from(NumCheck::Range { min: 10, max: 0 }).compile(),
    Err(ConfigError::InvertedRange { .. })
  ));
  assert_eq!(
    Rule::from(NumCheck::Step(0.0)).compile().unwrap_err(),
    ConfigError::ZeroStep
  );
  assert!(Rule::from(NumCheck::Min(f64::NAN)).compile().is_err());
}

#[test]
fn named_checks_resolve_from_the_registry() {
  let mut registry = StrRegistry::new();
  registry.register("not_banned", |value: &str| {
    if value == "root" {
      Err(Violation::new(ViolationCode::Custom).with_message("That name is reserved."))
    } else {
      Ok(())
    }
  });

  let spec: Rule<StrCheckSpec> = serde_json::from_value(json!({"type": "all", "config": [
    {"type": "min_length", "config": 2},
    {"type": "named", "config": "not_banned"}
  ]}))
  .unwrap();
  let rule = spec.compile(&registry).unwrap();

  assert!(rule.validate("alice", &cx()).is_ok());
  assert_eq!(
    rule.validate("root", &cx()).unwrap_err().to_string(),
    "That name is reserved."
  );
}

// ---------------------------------------------------------------------------
// D6: violations carry data; messages render late
// ---------------------------------------------------------------------------

/// C5
#[test]
fn violations_carry_parameters() {
  let err = Rule::from(StrCheck::MinLength(3))
    .validate("a", &cx())
    .unwrap_err();
  let v = err.first().unwrap();
  assert_eq!(v.code(), ViolationCode::TooShort);
  assert_eq!(v.param("min"), Some(&Param::Int(3)));
  assert_eq!(v.param("actual"), Some(&Param::Int(1)));
  assert_eq!(v.to_string(), "Value length must be at least 3 (got 1).");
  assert_eq!(
    serde_json::to_value(v).unwrap(),
    json!({
      "code": "too_short",
      "params": {"min": 3, "actual": 1},
      "message": "Value length must be at least 3 (got 1)."
    })
  );
}

#[test]
fn built_in_messages_can_be_localized() {
  struct Catalogue;
  impl Messages for Catalogue {
    fn render(&self, v: &Violation, locale: Option<&str>) -> String {
      match (locale, v.code()) {
        (Some("es"), ViolationCode::TooShort) => {
          format!("Mínimo {} caracteres.", v.param("min").unwrap())
        }
        _ => English.render(v, locale),
      }
    }
  }

  let err = Rule::from(StrCheck::MinLength(3))
    .validate("a", &cx())
    .unwrap_err();
  let v = err.first().unwrap();
  assert_eq!(Catalogue.render(v, Some("es")), "Mínimo 3 caracteres.");
  assert_eq!(
    Catalogue.render(v, None),
    "Value length must be at least 3 (got 1)."
  );
}

#[test]
fn with_message_overrides_text_but_keeps_code_and_params() {
  let rule = Rule::from(StrCheck::MinLength(8)).with_message("Password too short.");
  let err = rule.validate("abc", &cx()).unwrap_err();
  let v = err.first().unwrap();
  assert_eq!(v.to_string(), "Password too short.");
  assert_eq!(v.code(), ViolationCode::TooShort);
  assert_eq!(v.param("min"), Some(&Param::Int(8)));
}

// ---------------------------------------------------------------------------
// D3, D5: presence on the field; async checks as a separate type
// ---------------------------------------------------------------------------

#[test]
fn presence_is_decided_by_the_field() {
  let required = Field::<str, StrCheck>::new("name").rule(StrCheck::MinLength(2));
  let optional = Field::<str, StrCheck>::new("nickname")
    .optional()
    .rule(StrCheck::MinLength(2));

  assert_eq!(
    codes(required.validate_option(None, &cx())),
    [ViolationCode::ValueMissing]
  );
  assert!(optional.validate_option(None, &cx()).is_ok());
  assert_eq!(
    codes(optional.validate_option(Some("a"), &cx())),
    [ViolationCode::TooShort]
  );
}

struct NameIsFree;

impl AsyncCheck<str> for NameIsFree {
  fn check<'a>(
    &'a self,
    value: &'a str,
    _cx: &'a Context<'a>,
  ) -> BoxFuture<'a, Result<(), Violation>> {
    Box::pin(async move {
      if value == "taken" {
        Err(Violation::new(ViolationCode::Custom).with_message("Username already taken."))
      } else {
        Ok(())
      }
    })
  }
}

/// C6: a sync call cannot pretend the async check ran.
#[tokio::test(flavor = "current_thread")]
async fn async_checks_run_after_sync_rules() {
  let field = Field::<str, StrCheck>::new("username")
    .rule(StrCheck::MinLength(3))
    .async_check(NameIsFree);

  assert!(field.has_async_checks());
  assert!(field.validate_async("alice", &cx()).await.is_ok());
  assert_eq!(
    field
      .validate_async("taken", &cx())
      .await
      .unwrap_err()
      .to_string(),
    "Username already taken."
  );
  // The sync rule fails first; the lookup is not attempted.
  assert_eq!(
    codes(field.validate_async("ab", &cx()).await),
    [ViolationCode::TooShort]
  );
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
  let age_rule = Rule::from(NumCheck::Range { min: 0u8, max: 130 });

  let age: u8 = FromStrParse::new().parse(" 42 ").unwrap();
  assert!(age_rule.validate(&age, &cx()).is_ok());

  let err = FromStrParse::<u8>::new().parse("forty").unwrap_err();
  assert_eq!(err.code(), ViolationCode::NotANumber);
}

// ---------------------------------------------------------------------------
// D8: a fieldset written by hand, the way a derive would generate it
// ---------------------------------------------------------------------------

type StrField = Field<str, StrCheck>;

// Rules are built once, not on every `validate()` call.
static EMAIL: LazyLock<StrField> = LazyLock::new(|| {
  StrField::new("email")
    .rule(Rule::from(StrCheck::NotBlank).and(StrCheck::Email(Default::default())))
});
static PASSWORD: LazyLock<StrField> =
  LazyLock::new(|| StrField::new("password").rule(StrCheck::MinLength(8)));
static NICKNAME: LazyLock<StrField> = LazyLock::new(|| {
  StrField::new("nickname")
    .optional()
    .rule(Rule::from(StrCheck::MinLength(2)).and(StrCheck::MaxLength(20)))
});
static TAG: LazyLock<StrField> =
  LazyLock::new(|| StrField::new("tags").rule(StrCheck::pattern("^[a-z]+$").unwrap()));
static CITY: LazyLock<StrField> = LazyLock::new(|| StrField::new("city").rule(StrCheck::NotBlank));

#[derive(Debug, Clone, PartialEq)]
struct Address {
  city: String,
}

impl Fieldset for Address {
  fn validate(&self, cx: &Context<'_>) -> Result<(), FieldViolations> {
    let mut out = FieldViolations::new();
    out.record(Path::field(CITY.name), CITY.validate(&self.city, cx));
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

  fn validate(&self, cx: &Context<'_>) -> Result<(), FieldViolations> {
    let mut out = FieldViolations::new();
    out.record(Path::field(EMAIL.name), EMAIL.validate(&self.email, cx));
    out.record(
      Path::field(PASSWORD.name),
      PASSWORD.validate(&self.password, cx),
    );
    out.record(
      Path::field(NICKNAME.name),
      NICKNAME.validate_option(self.nickname.as_deref(), cx),
    );
    for (i, tag) in self.tags.iter().enumerate() {
      out.record(Path::field(TAG.name).index(i), TAG.validate(tag, cx));
    }
    if let Err(nested) = self.address.validate(cx) {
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
  let validated = valid_signup().sanitize(&cx()).unwrap();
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
  let err = form.sanitize(&cx()).unwrap_err();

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
    json!({
      "path": "tags[1]",
      "code": "pattern_mismatch",
      "params": {"pattern": "^[a-z]+$"},
      "message": "Value does not match pattern ^[a-z]+$."
    })
  );
  assert_eq!(json[5]["path"], "");
}

/// Known cost of the untagged leaf: a typo in a leaf name gets serde's
/// generic untagged error rather than "unknown variant".
#[test]
fn unknown_leaf_type_has_a_generic_error() {
  let err =
    serde_json::from_value::<Rule<StrCheckSpec>>(json!({"type": "min_lenght", "config": 3}))
      .unwrap_err();
  assert_eq!(
    err.to_string(),
    "data did not match any variant of untagged enum Rule"
  );
}
