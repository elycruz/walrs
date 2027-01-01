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
//! use walrs_validation_poc::{NumRule, Rules, Validate};
//!
//! let rules = Rules::from(NumRule::Min(0));
//! rules.validate("not a number");
//! ```
//!
//! ```
//! use walrs_validation_poc::{Rules, StrRule, Validate};
//!
//! let rules = Rules::from(StrRule::MinLength(3)).and(StrRule::MaxLength(20));
//! assert!(rules.validate("hello").is_ok());
//! assert!(rules.validate("hi").is_err());
//! ```

pub mod field;
pub mod filter;
pub mod html;
pub mod number;
pub mod rules;
pub mod string;
pub mod violation;

pub use field::{AsyncValidate, BoxFuture, Field, Fieldset, Presence, Validated};
pub use filter::{FromStrParse, Parse, StrFilter};
pub use html::{Attribute, ToHtmlAttributes};
pub use number::{NumRule, Number};
pub use rules::{DEFAULT_STOP_ON_FIRST, Rules, Ruleset, Validate};
pub use string::{
  ConfigError, EmailOptions, FnRule, HostnameOptions, Named, Pattern, StrRegistry, StrRule,
};
pub use violation::{
  English, FieldViolation, FieldViolations, MessageOverride, Messages, Param, Path, PathSegment,
  Rendered, Violation, ViolationCode, Violations,
};
