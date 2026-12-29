//! `Rule::localized`: validating with a default locale chosen per call,
//! across the string, numeric and bool/char rule families.

use walrs_validation::{Rule, ValidateRef, ValidateRefAll};

/// A rule whose message names the locale it was resolved with.
fn locale_echo<T: ?Sized + ToOwned>(rule: Rule<T>) -> Rule<T> {
  rule.with_message_provider(
    |ctx| format!("locale={}", ctx.locale.unwrap_or("none")),
    None,
  )
}

#[test]
fn str_rule_uses_the_given_locale() {
  let rule = locale_echo(Rule::<str>::MinLength(3));

  let err = rule.localized(Some("es")).validate_ref("ab").unwrap_err();
  assert_eq!(err.message(), "locale=es");
  let err = rule.localized(None).validate_ref("ab").unwrap_err();
  assert_eq!(err.message(), "locale=none");
  assert!(rule.localized(Some("es")).validate_ref("abc").is_ok());
}

#[test]
fn str_rule_collects_every_violation_with_the_locale() {
  let rule =
    locale_echo(Rule::<str>::MinLength(5)).and(locale_echo(Rule::Email(Default::default())));

  let violations = rule
    .localized(Some("fr"))
    .validate_ref_all("a")
    .unwrap_err();
  assert_eq!(violations.len(), 2);
  assert!(violations.iter().all(|v| v.message() == "locale=fr"));
  assert!(
    rule
      .localized(Some("fr"))
      .validate_ref_all("user@example.com")
      .is_ok()
  );
}

#[test]
fn numeric_rule_uses_the_given_locale() {
  let rule = locale_echo(Rule::<i64>::Min(3)).and(locale_echo(Rule::Step(2)));

  let err = rule.localized(Some("es")).validate_ref(&1).unwrap_err();
  assert_eq!(err.message(), "locale=es");
  let violations = rule.localized(Some("es")).validate_ref_all(&1).unwrap_err();
  assert_eq!(violations.len(), 2);
  assert!(violations.iter().all(|v| v.message() == "locale=es"));
  assert!(rule.localized(Some("es")).validate_ref_all(&4).is_ok());
}

#[test]
fn bool_and_char_rules_use_the_given_locale() {
  let flag = locale_echo(Rule::<bool>::Equals(true));
  let err = flag.localized(Some("de")).validate_ref(&false).unwrap_err();
  assert_eq!(err.message(), "locale=de");
  assert!(flag.localized(Some("de")).validate_ref_all(&true).is_ok());

  let letter = locale_echo(Rule::<char>::Equals('a'));
  let violations = letter
    .localized(Some("de"))
    .validate_ref_all(&'b')
    .unwrap_err();
  assert_eq!(violations.iter().next().unwrap().message(), "locale=de");
  assert!(letter.localized(Some("de")).validate_ref(&'a').is_ok());
}

#[test]
fn a_locale_set_on_the_rule_wins() {
  let rule = locale_echo(Rule::<str>::MinLength(3)).with_locale("de");

  let err = rule.localized(Some("es")).validate_ref("ab").unwrap_err();
  assert_eq!(err.message(), "locale=de");
}

#[cfg(feature = "async")]
mod async_tests {
  use super::locale_echo;
  use walrs_validation::{Rule, ValidateRefAllAsync, ValidateRefAsync};

  #[tokio::test]
  async fn str_rule_uses_the_given_locale() {
    let rule = locale_echo(Rule::<str>::MinLength(3));

    let err = rule
      .localized(Some("es"))
      .validate_ref_async("ab")
      .await
      .unwrap_err();
    assert_eq!(err.message(), "locale=es");
    let violations = rule
      .localized(Some("es"))
      .validate_ref_all_async("ab")
      .await
      .unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");
    assert!(
      rule
        .localized(None)
        .validate_ref_all_async("abc")
        .await
        .is_ok()
    );
  }

  #[tokio::test]
  async fn numeric_rule_uses_the_given_locale() {
    let rule = locale_echo(Rule::<u8>::Max(3));

    let err = rule
      .localized(Some("es"))
      .validate_ref_async(&4)
      .await
      .unwrap_err();
    assert_eq!(err.message(), "locale=es");
    let violations = rule
      .localized(Some("es"))
      .validate_ref_all_async(&4)
      .await
      .unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");
    assert!(
      rule
        .localized(None)
        .validate_ref_all_async(&3)
        .await
        .is_ok()
    );
  }

  #[tokio::test]
  async fn bool_and_char_rules_use_the_given_locale() {
    let flag = locale_echo(Rule::<bool>::Equals(true));
    let err = flag
      .localized(Some("es"))
      .validate_ref_async(&false)
      .await
      .unwrap_err();
    assert_eq!(err.message(), "locale=es");

    let letter = locale_echo(Rule::<char>::Equals('a'));
    let violations = letter
      .localized(Some("es"))
      .validate_ref_all_async(&'b')
      .await
      .unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");
    assert!(
      letter
        .localized(None)
        .validate_ref_all_async(&'a')
        .await
        .is_ok()
    );
  }
}
