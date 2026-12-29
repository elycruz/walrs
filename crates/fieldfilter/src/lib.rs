//! # walrs_fieldfilter
//!
//! Field-level validation and filtering for form processing.
//!
//! This crate provides:
//!
//! - [`Fieldset`] - Typed struct validation and filtering (recommended for new code)
//! - `FieldsetAsync` - Async version of `Fieldset` (behind `async` feature)
//! - [`Field`] - Unified validation configuration
//! - [`FilterOp`] - Serializable filter enum for value transformation (re-exported from `walrs_filter`)
//! - [`TryFilterOp`] - Fallible filter enum for transformations that can fail (re-exported from `walrs_filter`)
//! - [`FilterError`] - Error type for fallible filters (re-exported from `walrs_filter`)
//!
//! ## Example
//!
//! ```rust
//! use walrs_fieldfilter::{Field, FieldBuilder, TryFilterOp, FilterError};
//! use walrs_fieldfilter::FilterOp;
//! use walrs_fieldfilter::Rule;
//! use std::sync::Arc;
//!
//! // Create a field with filters and rule (use Rule::All for multiple rules).
//! // `.filter(..)` takes one (possibly composed) filter; `.filters(vec![..])` takes a
//! // list. Likewise `.rule(..)` / `.rules(vec![..])` and `.try_filter(..)` / `.try_filters(vec![..])`.
//! let email_field = FieldBuilder::<String>::default()
//!     .name("email".to_string())
//!     .filter(FilterOp::Trim.then(FilterOp::Lowercase))
//!     .rule(Rule::Required.and(Rule::Email(Default::default())))
//!     .build()
//!     .unwrap();
//!
//! // Sanitize (filter + validate) a value
//! let result = email_field.sanitize("  TEST@EXAMPLE.COM  ".to_string());
//! assert!(result.is_ok());
//! assert_eq!(result.unwrap(), "test@example.com");
//!
//! // Field with fallible filters
//! let encoded_field = FieldBuilder::<String>::default()
//!     .name("data".to_string())
//!     .try_filters(vec![
//!         TryFilterOp::TryCustom(Arc::new(|s: String| {
//!             if s.contains('\0') {
//!                 Err(FilterError::new("null bytes not allowed"))
//!             } else {
//!                 Ok(s)
//!             }
//!         })),
//!     ])
//!     .build()
//!     .unwrap();
//!
//! assert!(encoded_field.sanitize("hello".to_string()).is_ok());
//! assert!(encoded_field.sanitize("bad\0input".to_string()).is_err());
//! ```
//!
//! ## Typed path — [`Fieldset`]
//!
//! When fields are known at compile time, define a struct and either implement
//! [`Fieldset`] manually or use `#[derive(Fieldset)]` (behind the `derive`
//! feature, re-exported as `DeriveFieldset`). You get statically-checked
//! fields, native Rust types, and per-field `sanitize()` semantics.

#[macro_use]
extern crate derive_builder;

pub mod field;
pub mod fieldset;

pub mod rule;

// Re-export IndexMap for consumers
pub use indexmap::IndexMap;

// Re-export types from walrs_validation
pub use walrs_validation::{
  Attributes, FieldsetViolations, IsEmpty, Message, MessageContext, MessageParams, ValidatorResult,
  Violation, ViolationMessage, ViolationType, Violations,
};

#[cfg(feature = "async")]
pub use walrs_validation::{ValidateAsync, ValidateRefAsync};

// Re-export FilterOp and TryFilterOp from walrs_filter
pub use walrs_filter::{FilterError, FilterOp, TryFilterOp};

pub use field::{Field, FieldBuilder, FieldValue};
pub use fieldset::Fieldset;
#[cfg(feature = "derive")]
pub use walrs_fieldset_derive::Fieldset as DeriveFieldset;

#[cfg(feature = "async")]
pub use fieldset::FieldsetAsync;

pub use rule::{Condition, Rule, RuleResult};

/// The full `walrs_filter` crate, so it need not be a direct dependency.
/// `#[derive(Fieldset)]` output resolves filter types through this path.
pub use walrs_filter as filter;
/// The full `walrs_validation` crate, so it need not be a direct dependency.
/// `#[derive(Fieldset)]` output resolves validation types through this path.
pub use walrs_validation as validation;
