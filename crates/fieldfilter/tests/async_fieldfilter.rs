#![cfg(feature = "async")]

use std::sync::Arc;
use walrs_fieldfilter::Rule;
use walrs_fieldfilter::validation::{
  ValidateAsync, ValidateRefAllAsync, ValidateRefAsync, Violations,
};
use walrs_fieldfilter::{Field, FieldBuilder, FilterOp, ValidatorResult, Violation, ViolationType};

// ---------------------------------------------------------------------------
// Field<String> async tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn string_field_validate_ref_async_passes() {
  let field = FieldBuilder::<String>::default()
    .rule(Rule::Required.and(Rule::MinLength(3)))
    .build()
    .unwrap();
  assert!(field.validate_ref_async("hello").await.is_ok());
}

#[tokio::test]
async fn string_field_validate_ref_async_fails() {
  let field = FieldBuilder::<String>::default()
    .rule(Rule::MinLength(10))
    .build()
    .unwrap();
  assert!(field.validate_ref_async("short").await.is_err());
}

#[tokio::test]
async fn string_field_with_custom_async_rule() {
  let rule = Rule::<str>::custom_async(Arc::new(|value: &str| {
    Box::pin(async move {
      if value == "forbidden" {
        Err(Violation::new(
          ViolationType::CustomError,
          "forbidden value",
        ))
      } else {
        Ok(())
      }
    })
  }));
  let field = FieldBuilder::<String>::default()
    .rule(rule)
    .build()
    .unwrap();

  assert!(field.validate_ref_async("ok").await.is_ok());
  assert!(field.validate_ref_async("forbidden").await.is_err());
}

#[tokio::test]
async fn string_field_sanitize_async() {
  let rule = Rule::<str>::custom_async(Arc::new(|value: &str| {
    Box::pin(async move {
      if value.contains("bad") {
        Err(Violation::new(ViolationType::CustomError, "contains bad"))
      } else {
        Ok(())
      }
    })
  }));
  let field = FieldBuilder::<String>::default()
    .rule(Rule::Required.and(rule))
    .filters(vec![walrs_fieldfilter::FilterOp::Trim])
    .build()
    .unwrap();

  let result = field.sanitize_async("  good  ".to_string()).await;
  assert_eq!(result.unwrap(), "good");

  let result = field.sanitize_async("  bad  ".to_string()).await;
  assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// Scalar Field async tests
// ---------------------------------------------------------------------------

#[tokio::test]
async fn integer_field_async_validate_and_sanitize() {
  let rule = Rule::<i64>::custom_async(Arc::new(|value: &i64| {
    let value = *value;
    Box::pin(async move {
      if value == 13 {
        Err(Violation::new(ViolationType::CustomError, "unlucky"))
      } else {
        Ok(())
      }
    })
  }));
  let field = FieldBuilder::<i64>::default()
    .filter(walrs_fieldfilter::FilterOp::Clamp { min: 0, max: 20 })
    .rule(Rule::Min(1).and(rule))
    .build()
    .unwrap();

  assert!(field.validate_ref_async(&7).await.is_ok());
  assert!(field.validate_async(13).await.is_err());
  assert!(field.validate_async(0).await.is_err());
  assert_eq!(field.sanitize_async(99).await.unwrap(), 20);
  assert_eq!(field.sanitize_ref_async(&5).await.unwrap(), 5);
  assert!(field.sanitize_async(13).await.is_err());
}

#[tokio::test]
async fn bool_field_async_validate_with_locale() {
  let field = FieldBuilder::<bool>::default()
    .locale("es")
    .rule(Rule::Required)
    .build()
    .unwrap();
  assert!(field.validate_async(false).await.is_ok());
}

// ---------------------------------------------------------------------------
// break_on_failure (async)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn break_on_failure_controls_async_violation_collection() {
  let banned = || {
    Rule::<str>::custom_async(Arc::new(|value: &str| {
      Box::pin(async move {
        if value == "bad" {
          Err(Violation::new(ViolationType::CustomError, "banned"))
        } else {
          Ok(())
        }
      })
    }))
  };
  let build = |break_on_failure: bool| {
    FieldBuilder::<String>::default()
      .locale("es")
      .rule(Rule::MinLength(5).and(banned()))
      .break_on_failure(break_on_failure)
      .build()
      .unwrap()
  };

  assert_eq!(
    build(false)
      .validate_ref_async("bad")
      .await
      .unwrap_err()
      .len(),
    2
  );
  assert_eq!(
    build(true)
      .validate_ref_async("bad")
      .await
      .unwrap_err()
      .len(),
    1
  );
  assert_eq!(
    build(false)
      .sanitize_async("bad".to_string())
      .await
      .unwrap_err()
      .len(),
    2
  );
  assert!(build(false).validate_ref_async("goodness").await.is_ok());

  let number = FieldBuilder::<i64>::default()
    .rules(vec![Rule::Min(10), Rule::Step(4)])
    .break_on_failure(false)
    .build()
    .unwrap();
  assert_eq!(number.validate_async(3).await.unwrap_err().len(), 2);
}

// ---------------------------------------------------------------------------
// Optional values (async)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn option_async_none_passes_unless_required() {
  let optional = Field::<String>::builder()
    .filter(FilterOp::Trim)
    .rule(Rule::MinLength(3))
    .build()
    .unwrap();
  assert!(optional.validate_option_async(None).await.is_ok());
  assert!(optional.validate_option_async(Some("ab")).await.is_err());
  assert_eq!(optional.sanitize_option_async(None).await.unwrap(), None);
  assert_eq!(
    optional
      .sanitize_option_async(Some("  abc  ".to_string()))
      .await
      .unwrap(),
    Some("abc".to_string())
  );

  let required = Field::<i64>::builder()
    .rule(Rule::Required)
    .build()
    .unwrap();
  assert!(required.validate_option_async(None).await.is_err());
  assert!(required.sanitize_option_async(None).await.is_err());
  assert!(required.validate_option_async(Some(&1)).await.is_ok());
}

// ---------------------------------------------------------------------------
// Locale and validation traits (async)
// ---------------------------------------------------------------------------

fn locale_echo<T: ?Sized + ToOwned>(rule: Rule<T>) -> Rule<T> {
  rule.with_message_provider(
    |ctx| format!("locale={}", ctx.locale.unwrap_or("none")),
    None,
  )
}

#[tokio::test]
async fn locale_reaches_message_provider_async() {
  for break_on_failure in [true, false] {
    let text = Field::<String>::builder()
      .locale("es")
      .rule(locale_echo(Rule::MinLength(3)))
      .break_on_failure(break_on_failure)
      .build()
      .unwrap();
    let violations = text.validate_ref_async("ab").await.unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");

    let number = Field::<i64>::builder()
      .locale("es")
      .rule(locale_echo(Rule::Min(3)))
      .break_on_failure(break_on_failure)
      .build()
      .unwrap();
    let violations = number.validate_async(1).await.unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");

    let flag = Field::<bool>::builder()
      .locale("es")
      .rule(locale_echo(Rule::Equals(true)))
      .break_on_failure(break_on_failure)
      .build()
      .unwrap();
    let violations = flag.validate_async(false).await.unwrap_err();
    assert_eq!(violations.iter().next().unwrap().message(), "locale=es");
  }
}

async fn first_violation_async<V: ValidateRefAsync<str>>(v: &V, value: &str) -> ValidatorResult {
  v.validate_ref_async(value).await
}

async fn all_violations_async<V: ValidateRefAllAsync<str>>(
  v: &V,
  value: &str,
) -> Result<(), Violations> {
  v.validate_ref_all_async(value).await
}

async fn validate_owned_async<V: ValidateAsync<i64>>(v: &V, value: i64) -> ValidatorResult {
  v.validate_async(value).await
}

#[tokio::test]
async fn async_validation_traits_ignore_break_on_failure() {
  for break_on_failure in [true, false] {
    let field = Field::<String>::builder()
      .rules(vec![Rule::MinLength(5), Rule::Email(Default::default())])
      .break_on_failure(break_on_failure)
      .build()
      .unwrap();
    assert_eq!(
      first_violation_async(&field, "a")
        .await
        .unwrap_err()
        .violation_type(),
      ViolationType::TooShort
    );
    assert_eq!(
      all_violations_async(&field, "a").await.unwrap_err().len(),
      2
    );
    assert!(
      first_violation_async(&field, "user@example.com")
        .await
        .is_ok()
    );
    assert!(
      all_violations_async(&field, "user@example.com")
        .await
        .is_ok()
    );
  }

  let empty = Field::<String>::default();
  assert!(first_violation_async(&empty, "").await.is_ok());
  assert!(all_violations_async(&empty, "").await.is_ok());
}

#[tokio::test]
async fn async_validate_trait_takes_owned_value_and_uses_locale() {
  let field = Field::<i64>::builder()
    .locale("es")
    .rule(locale_echo(Rule::Min(3)))
    .build()
    .unwrap();
  assert!(validate_owned_async(&field, 3).await.is_ok());
  assert_eq!(
    validate_owned_async(&field, 1).await.unwrap_err().message(),
    "locale=es"
  );
}
