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
//! use walrs_validation_poc::{NumRule, Rules};
//!
//! let rules = Rules::from(NumRule::Min(0));
//! rules.validate("not a number");
//! ```
//!
//! ```
//! use walrs_validation_poc::{Rules, StrRule};
//!
//! let rules = Rules::from(StrRule::MinLength(3)).and(StrRule::MaxLength(20));
//! assert!(rules.validate("hello").is_ok());
//! assert!(rules.validate("hi").is_err());
//! ```

pub mod collection;
pub mod field;
pub mod filter;
pub mod html;
pub mod number;
pub mod rules;
pub mod string;
pub mod violation;

/// Derives [`Fieldset`](trait@Fieldset) for a struct with named fields.
///
/// It generates what a hand-written impl holds: for each `#[field(..)]`, an
/// associated function `<name>_field()` returning the `&'static Field`,
/// built once; `filter`; and `validate`, which records each field under its
/// name. Fields without the attribute are left alone.
///
/// | Attribute | Meaning |
/// |---|---|
/// | `#[fieldset(report_all = bool)]` | whether each field's rules report every violation instead of the first |
/// | `#[fieldset(check = path)]` | a form-level `fn(&Self) -> Result<(), Violation>`; repeatable |
/// | `#[field(rules(..))]` | rules by name, checked at compile time against the field's type |
/// | `#[field(rules = expr)]` | any rule or tree (`Any`, `When`, custom rules, messages) |
/// | `#[field(filter(..))]` | `trim`, `lowercase`, `uppercase`, `collapse_whitespace` |
/// | `#[field(report_all = bool)]` | overrides the fieldset's setting |
/// | `#[field(required)]` | an `Option` field must be `Some`; otherwise `Option` means optional |
/// | `#[field(nested)]` | the field's type is itself a `Fieldset` |
///
/// Rule names: strings take `not_blank`, `min_length`, `max_length`,
/// `exact_length`, `pattern`, `email`, `hostname`, `equals`; numbers take
/// `min`, `max`, `equals`, `step(base = .., step = ..)`; a `Vec` takes
/// `min_length`, `max_length`, `exact_length` and `each(..)`, which holds its
/// items' rules.
///
/// ```
/// use walrs_validation_poc::{Fieldset, Violation, ViolationCode};
///
/// #[derive(Fieldset)]
/// #[fieldset(check = passwords_match)]
/// struct Signup {
///   #[field(filter(trim, lowercase), rules(email))]
///   email: String,
///   #[field(rules(min_length = 8))]
///   password: String,
///   password_confirm: String,
///   #[field(rules(max_length = 5, each(pattern = "^[a-z]+$")))]
///   tags: Vec<String>,
/// }
///
/// fn passwords_match(form: &Signup) -> Result<(), Violation> {
///   if form.password == form.password_confirm {
///     Ok(())
///   } else {
///     Err(Violation::new(ViolationCode::NotEqual))
///   }
/// }
///
/// let form = Signup {
///   email: " Ann@Example.com ".into(),
///   password: "correct horse".into(),
///   password_confirm: "correct horse".into(),
///   tags: vec!["rust".into()],
/// };
/// assert_eq!(form.sanitize().unwrap().email, "ann@example.com");
/// assert_eq!(Signup::password_field().html_attributes()[1], ("minlength", "8".into()));
/// ```
///
/// A rule that does not apply to the field's type, and a pattern that does
/// not compile, are compile errors:
///
/// ```compile_fail
/// #[derive(walrs_validation_poc::Fieldset)]
/// struct Form {
///   #[field(rules(min_length = 3))]
///   age: u8,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(walrs_validation_poc::Fieldset)]
/// struct Form {
///   #[field(rules(pattern = "("))]
///   name: String,
/// }
/// ```
pub use walrs_validation_poc_derive::Fieldset;

pub use collection::{Collection, CollectionRule};
pub use field::{AsyncValidate, BoxFuture, Field, Fieldset, Presence, Validated};
pub use filter::{FromStrParse, Parse, StrFilter};
pub use html::{Attribute, ToHtmlAttributes};
pub use number::{NumRule, Number};
pub use rules::{Rules, Validatable, Validate, first_violation};
pub use string::{
  ConfigError, EmailOptions, FnRule, HostnameOptions, Named, Pattern, StrRegistry, StrRule,
};
pub use violation::{
  English, FieldViolation, FieldViolations, MessageOverride, Messages, Param, Path, PathSegment,
  Rendered, Templates, Violation, ViolationCode, Violations,
};
