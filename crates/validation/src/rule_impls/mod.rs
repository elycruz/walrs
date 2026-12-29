/// Body of a fail-slow async traversal: awaits `$collect` on every branch of
/// the rule tree and `$leaf` on everything else, pushing failures into `$out`.
#[cfg(feature = "async")]
macro_rules! collect_violations_async {
  (
    $self:ident, $value:ident, $locale:ident, $out:ident,
    collect = $collect:ident,
    leaf = $leaf:ident,
    when = |$cond:ident| $applies:expr,
    message_value = $message_value:expr $(,)?
  ) => {
    Box::pin(async move {
      match $self {
        Rule::All(rules) => {
          for rule in rules {
            rule.$collect($value, $locale, &mut *$out).await;
          }
        }
        Rule::Any(rules) => {
          // For Any, violations are only reported if ALL rules fail
          let mut any_violations = crate::Violations::default();
          let mut any_passed = false;
          for rule in rules {
            let mut rule_violations = crate::Violations::default();
            rule.$collect($value, $locale, &mut rule_violations).await;
            if rule_violations.is_empty() {
              any_passed = true;
              break;
            }
            any_violations.extend(rule_violations);
          }
          if !any_passed && !rules.is_empty() {
            $out.extend(any_violations);
          }
        }
        Rule::When {
          condition: $cond,
          then_rule,
          else_rule,
        } => {
          if $applies {
            then_rule.$collect($value, $locale, &mut *$out).await;
          } else if let Some(rule) = else_rule {
            rule.$collect($value, $locale, &mut *$out).await;
          }
        }
        Rule::WithMessage {
          rule,
          message,
          locale,
        } => {
          let eff = locale.as_deref().or($locale);
          match message {
            Some(msg) => {
              let mut inner_violations = crate::Violations::default();
              rule.$collect($value, eff, &mut inner_violations).await;
              msg.wrap_violations(inner_violations, $message_value, eff, $out);
            }
            None => rule.$collect($value, eff, &mut *$out).await,
          }
        }
        _ => {
          if let Err(v) = $self.$leaf($value, $locale).await {
            $out.push(v);
          }
        }
      }
    })
  };
}

/// `Ok(())` when nothing was collected, otherwise the collected violations.
fn into_result(violations: crate::Violations) -> Result<(), crate::Violations> {
  if violations.is_empty() {
    Ok(())
  } else {
    Err(violations)
  }
}

#[cfg(feature = "serde_json_bridge")]
pub(crate) mod attributes;
#[cfg(feature = "chrono")]
pub(crate) mod date_chrono;
#[cfg(feature = "jiff")]
pub(crate) mod date_jiff;
pub(crate) mod length;
pub(crate) mod scalar;
pub(crate) mod steppable;
pub(crate) mod string;
