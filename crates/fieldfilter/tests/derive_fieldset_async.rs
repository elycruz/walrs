//! Integration tests for `#[derive(Fieldset)]` with `#[fieldset(async)]`.
//!
//! Exercises the async codegen: a sync rule (e.g. `email`) plus a
//! `custom_async = "..."` rule, then asserts both success and failure paths.

#![cfg(all(feature = "derive", feature = "async"))]

use walrs_fieldfilter::{DeriveFieldset, Fieldset, FieldsetAsync};
use walrs_fieldfilter::{ValidatorResult, Violation, ViolationType};

// Async validator used by the derive — must take the field's `&str`/`&T` view
// and return a `ValidatorResult`.
async fn check_unique_username(name: &str) -> ValidatorResult {
  // Pretend we hit a database here.
  if name == "taken" {
    Err(Violation::new(
      ViolationType::CustomError,
      "username already taken",
    ))
  } else {
    Ok(())
  }
}

async fn never_allowed(_value: &str) -> ValidatorResult {
  Err(Violation::new(
    ViolationType::CustomError,
    "this field is unconditionally rejected",
  ))
}

#[derive(Debug, DeriveFieldset)]
#[fieldset(async)]
struct Registration {
  #[validate(required, email)]
  #[filter(trim, lowercase)]
  email: String,

  #[validate(required, min_length = 3, custom_async = "check_unique_username")]
  username: String,
}

#[tokio::test]
async fn validate_async_passes_when_all_rules_pass() {
  let r = Registration {
    email: "user@example.com".into(),
    username: "alice".into(),
  };
  assert!(r.validate_async().await.is_ok());
}

#[tokio::test]
async fn validate_async_fails_on_async_rule() {
  let r = Registration {
    email: "user@example.com".into(),
    username: "taken".into(),
  };
  let err = r.validate_async().await.unwrap_err();
  assert!(err.get("username").is_some());
  // email passed, username failed only via the async rule
  assert!(err.get("email").is_none());
}

#[tokio::test]
async fn validate_async_fails_on_sync_rule_in_async_path() {
  let r = Registration {
    email: "not-an-email".into(),
    username: "alice".into(),
  };
  let err = r.validate_async().await.unwrap_err();
  assert!(err.get("email").is_some());
  assert!(err.get("username").is_none());
}

#[tokio::test]
async fn validate_async_collects_both_sync_and_async_failures() {
  let r = Registration {
    email: "".into(),
    username: "taken".into(),
  };
  let err = r.validate_async().await.unwrap_err();
  assert!(err.get("email").is_some());
  assert!(err.get("username").is_some());
}

#[tokio::test]
async fn filter_async_delegates_to_sync_filter() {
  let r = Registration {
    email: "  USER@EXAMPLE.COM  ".into(),
    username: "alice".into(),
  };
  let filtered = r.filter_async().await.unwrap();
  assert_eq!(filtered.email, "user@example.com");
}

#[tokio::test]
async fn sanitize_async_runs_filter_then_validate() {
  let r = Registration {
    email: "  USER@EXAMPLE.COM  ".into(),
    username: "alice".into(),
  };
  let sanitized = r.sanitize_async().await.unwrap();
  assert_eq!(sanitized.email, "user@example.com");
  assert_eq!(sanitized.username, "alice");
}

#[tokio::test]
async fn sync_fieldset_impl_still_works() {
  // The sync impl ignores `custom_async` rules entirely.
  let r = Registration {
    email: "user@example.com".into(),
    username: "taken".into(),
  };
  // Sync validate ignores the async rule -> passes.
  assert!(r.validate().is_ok());
}

// --- Single-rule async-only field ---

#[derive(Debug, DeriveFieldset)]
#[fieldset(async)]
struct OnlyAsync {
  #[validate(custom_async = "never_allowed")]
  token: String,
}

#[tokio::test]
async fn async_only_field_runs_in_async_path() {
  let v = OnlyAsync {
    token: "anything".into(),
  };
  let err = v.validate_async().await.unwrap_err();
  assert!(err.get("token").is_some());
}

#[tokio::test]
async fn async_only_field_is_noop_in_sync_path() {
  let v = OnlyAsync {
    token: "anything".into(),
  };
  // Sync codegen has no rules for `token` -> passes.
  assert!(v.validate().is_ok());
}

// --- Option-field custom_async (locks in the Option handling contract) ---

async fn check_optional_handle(name: &str) -> ValidatorResult {
  if name == "taken" {
    Err(Violation::new(
      ViolationType::CustomError,
      "handle already taken",
    ))
  } else {
    Ok(())
  }
}

#[derive(Debug, DeriveFieldset)]
#[fieldset(async)]
struct OptionalRequired {
  // `required` + custom_async on Option<String>: None -> value_missing only
  // (custom_async must not run); Some -> custom_async receives &str.
  #[validate(required, custom_async = "check_optional_handle")]
  handle: Option<String>,
}

#[derive(Debug, DeriveFieldset)]
#[fieldset(async)]
struct OptionalNotRequired {
  // No `required`: None -> skip; Some -> custom_async receives &str.
  #[validate(custom_async = "check_optional_handle")]
  handle: Option<String>,
}

#[tokio::test]
async fn custom_async_on_required_option_runs_when_some() {
  let r = OptionalRequired {
    handle: Some("taken".into()),
  };
  let err = r.validate_async().await.unwrap_err();
  assert!(err.get("handle").is_some());
}

#[tokio::test]
async fn custom_async_on_required_option_skips_when_none() {
  // None should produce only `value_missing` from the `required` rule —
  // custom_async must not be invoked (would otherwise need to handle Option).
  let r = OptionalRequired { handle: None };
  let err = r.validate_async().await.unwrap_err();
  let fv = err.get("handle").expect("handle missing");
  // Exactly one violation: value_missing.
  assert_eq!(fv.0.len(), 1);
}

#[tokio::test]
async fn custom_async_on_optional_skips_when_none() {
  let r = OptionalNotRequired { handle: None };
  // No rules apply for None and no required -> passes.
  assert!(r.validate_async().await.is_ok());
}

#[tokio::test]
async fn custom_async_on_optional_runs_when_some() {
  let r = OptionalNotRequired {
    handle: Some("taken".into()),
  };
  let err = r.validate_async().await.unwrap_err();
  assert!(err.get("handle").is_some());
}

// --- Sync `custom` taking `&str` inside an async-derived struct ---

fn no_spaces(value: &str) -> ValidatorResult {
  if value.contains(' ') {
    Err(Violation::new(ViolationType::CustomError, "no spaces"))
  } else {
    Ok(())
  }
}

#[derive(Debug, DeriveFieldset)]
#[fieldset(async)]
struct SyncCustomInAsync {
  #[validate(custom = "no_spaces")]
  handle: String,
}

#[tokio::test]
async fn sync_custom_str_validator_runs_in_async_path() {
  let ok = SyncCustomInAsync {
    handle: "bob".into(),
  };
  assert!(ok.validate_async().await.is_ok());

  let bad = SyncCustomInAsync {
    handle: "b ob".into(),
  };
  let err = bad.validate_async().await.unwrap_err();
  assert_eq!(err.get("handle").unwrap().0[0].message(), "no spaces");
}
