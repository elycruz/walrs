//! Proof of concept for a redesigned walrs validation engine (issue #376).
//!
//! Implements design points D1–D8 from
//! `md/analyses/2026-12-30-walrs-validation-crate-review.md` for string and
//! numeric values. Not published; see `README.md` for what it shows and what
//! it leaves out.
//!
//! A leaf that does not apply to a value type is a compile error, not a
//! silent pass:
//!
//! ```compile_fail
//! use walrs_validation_poc::{Context, NumCheck, Rule, Validate};
//!
//! let rule = Rule::from(NumCheck::Min(0));
//! rule.validate("not a number", &Context::new());
//! ```
//!
//! ```
//! use walrs_validation_poc::{Context, Rule, StrCheck, Validate};
//!
//! let rule = Rule::from(StrCheck::MinLength(3)).and(StrCheck::MaxLength(20));
//! assert!(rule.validate("hello", &Context::new()).is_ok());
//! assert!(rule.validate("hi", &Context::new()).is_err());
//! ```

pub mod field;
pub mod filter;
pub mod html;
pub mod number;
pub mod rule;
pub mod string;
pub mod violation;

pub use field::{AsyncCheck, BoxFuture, Field, Fieldset, Presence, Validated};
pub use filter::{FromStrParse, Parse, StrFilter};
pub use html::{Attribute, HtmlConstraints};
pub use number::{NumCheck, Number};
pub use rule::{Check, Context, Rule, Validate};
pub use string::{
  ConfigError, EmailOptions, FnCheck, HostnameOptions, Named, Pattern, StrCheck, StrRegistry,
};
pub use violation::{
  English, FieldViolation, FieldViolations, MessageOverride, Messages, Param, Path, PathSegment,
  Rendered, Violation, ViolationCode, Violations,
};
