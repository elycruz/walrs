//! `ValidateRefAll` / `ValidateRefAllAsync`: fail-slow validation that reports
//! every violation, across the string, numeric and bool/char rule families.

use walrs_validation::{Condition, Rule, ValidateRef, ValidateRefAll};

#[test]
fn str_collects_every_violation() {
  let rule = Rule::<str>::MinLength(5).and(Rule::Email(Default::default()));

  assert!(rule.validate_ref("a").is_err());
  assert_eq!(rule.validate_ref_all("a").unwrap_err().len(), 2);
  assert!(rule.validate_ref_all("user@example.com").is_ok());
}

#[test]
fn numeric_collects_every_violation() {
  let rule = Rule::<i32>::Min(10).and(Rule::Step(4)).and(Rule::Max(100));

  assert_eq!(rule.validate_ref_all(&3).unwrap_err().len(), 2);
  assert!(rule.validate_ref_all(&12).is_ok());
  assert_eq!(
    Rule::<f64>::Min(1.0)
      .validate_ref_all(&0.5)
      .unwrap_err()
      .len(),
    1
  );
}

#[test]
fn bool_and_char_collect_every_violation() {
  let lower = Rule::<char>::Min('a').and(Rule::Max('f'));
  assert_eq!(lower.validate_ref_all(&'A').unwrap_err().len(), 1);
  assert!(lower.validate_ref_all(&'c').is_ok());

  let must_be_true = Rule::<bool>::Equals(true).and(Rule::Equals(true));
  assert_eq!(must_be_true.validate_ref_all(&false).unwrap_err().len(), 2);
  assert!(must_be_true.validate_ref_all(&true).is_ok());
}

#[cfg(feature = "async")]
mod async_all {
  use super::*;
  use std::sync::Arc;
  use walrs_validation::{ValidateRefAllAsync, Violation, ViolationType};

  fn banned(word: &'static str) -> Rule<str> {
    Rule::custom_async(Arc::new(move |value: &str| {
      Box::pin(async move {
        if value == word {
          Err(Violation::new(ViolationType::CustomError, "banned value"))
        } else {
          Ok(())
        }
      })
    }))
  }

  fn not_equal<T: PartialEq + Copy + Send + Sync + 'static>(unwanted: T) -> Rule<T> {
    Rule::custom_async(Arc::new(move |value: &T| {
      let value = *value;
      Box::pin(async move {
        if value == unwanted {
          Err(Violation::new(ViolationType::CustomError, "unwanted value"))
        } else {
          Ok(())
        }
      })
    }))
  }

  #[tokio::test]
  async fn str_all_reports_sync_and_async_violations() {
    let rule = Rule::<str>::MinLength(5).and(banned("bad"));

    let violations = rule.validate_ref_all_async("bad").await.unwrap_err();
    assert_eq!(violations.len(), 2);
    assert!(rule.validate_ref_all_async("goodness").await.is_ok());
  }

  #[tokio::test]
  async fn str_any_reports_only_when_every_branch_fails() {
    let rule = Rule::<str>::Any(vec![Rule::MinLength(5), banned("bad")]);

    assert!(rule.validate_ref_all_async("ok").await.is_ok());
    assert_eq!(
      rule.validate_ref_all_async("bad").await.unwrap_err().len(),
      2
    );
    assert!(
      Rule::<str>::Any(vec![])
        .validate_ref_all_async("x")
        .await
        .is_ok()
    );
  }

  #[tokio::test]
  async fn str_when_picks_branch() {
    let rule = Rule::<str>::When {
      condition: Condition::IsNotEmpty,
      then_rule: Box::new(Rule::MinLength(3).and(banned("no"))),
      else_rule: Some(Box::new(Rule::Required)),
    };

    assert_eq!(
      rule.validate_ref_all_async("no").await.unwrap_err().len(),
      2
    );
    assert_eq!(rule.validate_ref_all_async("").await.unwrap_err().len(), 1);

    let no_else = Rule::<str>::MinLength(3).when(Condition::IsNotEmpty);
    assert!(no_else.validate_ref_all_async("").await.is_ok());
  }

  #[tokio::test]
  async fn str_with_message_wraps_every_inner_violation() {
    let rule = Rule::<str>::MinLength(5)
      .and(banned("bad"))
      .with_message("nope");

    let violations = rule.validate_ref_all_async("bad").await.unwrap_err();
    assert_eq!(violations.len(), 2);
    assert!(violations.iter().all(|v| v.message() == "nope"));

    let localized = Rule::<str>::MinLength(5)
      .and(banned("bad"))
      .with_locale("es");
    assert_eq!(
      localized
        .validate_ref_all_async("bad")
        .await
        .unwrap_err()
        .len(),
      2
    );
  }

  #[tokio::test]
  async fn numeric_all_reports_sync_and_async_violations() {
    let rule = Rule::<i64>::Min(10).and(not_equal(7)).and(Rule::Max(5));

    assert_eq!(rule.validate_ref_all_async(&7).await.unwrap_err().len(), 3);
    assert!(
      Rule::<i64>::Min(1)
        .and(not_equal(7))
        .validate_ref_all_async(&8)
        .await
        .is_ok()
    );
  }

  #[tokio::test]
  async fn bool_and_char_all_report_sync_and_async_violations() {
    let rule = Rule::<char>::Min('m').and(not_equal('a'));
    assert_eq!(
      rule.validate_ref_all_async(&'a').await.unwrap_err().len(),
      2
    );
    assert!(rule.validate_ref_all_async(&'z').await.is_ok());

    let rule = Rule::<bool>::Equals(true).and(not_equal(false));
    assert_eq!(
      rule.validate_ref_all_async(&false).await.unwrap_err().len(),
      2
    );
    assert!(rule.validate_ref_all_async(&true).await.is_ok());
  }
}
