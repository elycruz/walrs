//! The derive against the hand-written fieldset in `poc.rs`: the same form,
//! the same output, and what the generated code looks like to a caller.

use serde_json::json;
use walrs_validation_poc::*;

#[derive(Debug, Clone, PartialEq, Fieldset)]
struct Address {
  #[field(rules(not_blank))]
  city: String,
}

#[derive(Debug, Clone, PartialEq, Fieldset)]
#[fieldset(check = passwords_match)]
struct Signup {
  #[field(filter(trim, lowercase), rules(email))]
  email: String,
  #[field(rules(min_length = 8))]
  password: String,
  password_confirm: String,
  #[field(filter(trim), rules(min_length = 2, max_length = 20))]
  nickname: Option<String>,
  #[field(rules(each(pattern = "^[a-z]+$")))]
  tags: Vec<String>,
  #[field(nested)]
  address: Address,
}

fn passwords_match(form: &Signup) -> Result<(), Violation> {
  if form.password == form.password_confirm {
    Ok(())
  } else {
    Err(Violation::new(ViolationCode::NotEqual).with_message("Passwords must match."))
  }
}

fn create_account(form: Validated<Signup>) -> String {
  form.email.clone()
}

#[test]
fn derived_fieldset_matches_the_hand_written_one() {
  let valid = Signup {
    email: "  Alice@Example.COM ".into(),
    password: "correct horse".into(),
    password_confirm: "correct horse".into(),
    nickname: Some(" al ".into()),
    tags: vec!["rust".into()],
    address: Address {
      city: "Lisbon".into(),
    },
  };
  let validated = valid.sanitize().unwrap();
  assert_eq!(validated.nickname.as_deref(), Some("al"));
  assert_eq!(create_account(validated), "alice@example.com");

  let err = Signup {
    email: "nope".into(),
    password: "short".into(),
    password_confirm: "different".into(),
    nickname: Some("x".into()),
    tags: vec!["ok".into(), "Not OK".into()],
    address: Address { city: " ".into() },
  }
  .sanitize()
  .unwrap_err();

  // Word for word what `fieldset_reports_structured_paths` expects.
  assert_eq!(
    err.to_string(),
    "email: Invalid email address.; \
     password: Value length must be at least 8 (got 5).; \
     nickname: Value length must be at least 2 (got 1).; \
     tags[1]: Value does not match pattern ^[a-z]+$.; \
     address.city: Value is required.; \
     (form): Passwords must match."
  );
}

/// The fields are statics behind accessors, so the browser side reads the
/// same definitions the server validates with.
#[test]
fn derived_fields_are_built_once_and_reusable() {
  assert!(std::ptr::eq(Signup::email_field(), Signup::email_field()));
  assert_eq!(Signup::nickname_field().presence, Presence::Optional);
  assert_eq!(
    Signup::nickname_field().html_attributes(),
    [
      ("minlength", "2".to_owned()),
      ("maxlength", "20".to_owned())
    ]
  );
  assert_eq!(
    serde_json::to_value(Signup::tags_field()).unwrap(),
    json!({
      "name": "tags",
      "required": true,
      "rules": {"type": "each", "config": {"type": "pattern", "config": "^[a-z]+$"}}
    })
  );
}

fn even_or_zero() -> Rules<NumRule<i32>> {
  Rules::from(NumRule::Step { base: 0, step: 2 }).or(NumRule::Equals(7))
}

#[derive(Fieldset)]
#[fieldset(report_all = true)]
struct Order {
  #[field(report_all = false, rules(min = 1, max = 99, step(base = 1, step = 2)))]
  quantity: u32,
  #[field(rules(min = 0.5), required)]
  weight: Option<f64>,
  #[field(rules(max = 10))]
  priority: Option<u8>,
  #[field(rules = even_or_zero())]
  lucky: i32,
  #[field(
    filter(trim, uppercase, collapse_whitespace),
    rules(exact_length = 3, equals = "ABC")
  )]
  code: String,
  #[field(rules(
    min_length = 1,
    max_length = 2,
    each(min_length = 1, each(min = 1, equals = 3))
  ))]
  grid: Vec<Vec<u8>>,
  #[field(filter(trim))]
  notes: Vec<String>,
  #[field]
  r#type: String,
  #[field(report_all = false, rules(each(not_blank, hostname)))]
  labels: Option<Vec<String>>,
}

#[test]
fn derive_covers_numbers_lists_options_and_overrides() {
  let order = |quantity, lucky, code: &str| Order {
    quantity,
    weight: Some(1.0),
    priority: None,
    lucky,
    code: code.into(),
    grid: vec![vec![3]],
    notes: vec![" a ".into()],
    r#type: "x".into(),
    labels: None,
  };

  let ok = order(3, 7, " abc ").sanitize().unwrap();
  assert_eq!(ok.code, "ABC");
  assert_eq!(ok.notes, ["a"]);
  assert_eq!(Order::type_field().name, "type");

  // A field can turn the fieldset's `report_all` off again.
  let err = order(200, 3, "ABC").validate().unwrap_err();
  assert_eq!(
    err.to_string(),
    "quantity: Value must be at most 99.; \
     lucky: Value must be 0 plus a multiple of 2.; \
     lucky: Value must equal 7."
  );
  assert!(
    !Order::quantity_field()
      .rules
      .as_ref()
      .unwrap()
      .reports_all()
  );
  assert!(Order::code_field().rules.as_ref().unwrap().reports_all());
  assert_eq!(
    Order::quantity_field().html_attributes(),
    [
      ("required", String::new()),
      ("min", "1".to_owned()),
      ("max", "99".to_owned()),
      ("step", "2".to_owned())
    ]
  );

  // The others report everything, and a missing required `Option` is reported.
  let mut bad = order(3, 0, "toolong");
  bad.weight = None;
  bad.priority = Some(11);
  bad.grid = vec![vec![], vec![0, 3], vec![3]];
  bad.labels = Some(vec!["a.io".into(), " ".into()]);
  let found: Vec<_> = bad
    .validate()
    .unwrap_err()
    .iter()
    .map(|fv| format!("{} {}", fv.path, fv.violation.code().as_str()))
    .collect();
  assert_eq!(
    found,
    [
      "weight value_missing",
      "priority range_overflow",
      "code too_long",
      "code not_equal",
      "grid too_long",
      "grid[0] too_short",
      "grid[1][0] range_underflow",
      "grid[1][0] not_equal",
      "labels[1] value_missing",
    ]
  );
}
