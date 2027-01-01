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
//! use walrs_validation_poc::{NumConstraint, Constraints, Constraint};
//!
//! let constraints = Constraints::from(NumConstraint::Min(0));
//! constraints.validate("not a number");
//! ```
//!
//! ```
//! use walrs_validation_poc::{Constraints, StrConstraint, Constraint};
//!
//! let constraints = Constraints::from(StrConstraint::MinLength(3)).and(StrConstraint::MaxLength(20));
//! assert!(constraints.validate("hello").is_ok());
//! assert!(constraints.validate("hi").is_err());
//! ```

pub mod constraints;
pub mod field;
pub mod filter;
pub mod html;
pub mod number;
pub mod string;
pub mod violation;

pub use constraints::{Constraint, Constraints};
pub use field::{AsyncConstraint, BoxFuture, Field, Fieldset, Presence, Validated};
pub use filter::{FromStrParse, Parse, StrFilter};
pub use html::{Attribute, ToHtmlAttributes};
pub use number::{NumConstraint, Number};
pub use string::{
  ConfigError, EmailOptions, FnConstraint, HostnameOptions, Named, Pattern, StrConstraint,
  StrRegistry,
};
pub use violation::{
  English, FieldViolation, FieldViolations, MessageOverride, Messages, Param, Path, PathSegment,
  Rendered, Violation, ViolationCode,
};
