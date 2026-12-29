#![cfg(feature = "async")]

use std::sync::Arc;
use walrs_fieldfilter::Rule;
use walrs_fieldfilter::{FieldBuilder, Violation, ViolationType};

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
