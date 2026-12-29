use crate::Violation;
use crate::options::{
  DateOptions, DateRangeOptions, EmailOptions, HostnameOptions, IpOptions, UriOptions, UrlOptions,
};
use crate::rule::{LocalizedRule, Rule, RuleResult};
use crate::traits::{Validate, ValidateRef, ValidateRefAll};

// ============================================================================
// URI / IP Validation Helpers
// ============================================================================

/// Validates a string as a URI according to the given options.
fn validate_uri(value: &str, opts: &UriOptions) -> RuleResult {
  if !opts.allow_absolute && !opts.allow_relative {
    return Err(Violation::invalid_uri());
  }

  // Try parsing as an absolute URI
  match url::Url::parse(value) {
    Ok(parsed) => {
      if !opts.allow_absolute {
        return Err(Violation::invalid_uri());
      }
      // Check allowed schemes
      if let Some(schemes) = &opts.allowed_schemes {
        let scheme = parsed.scheme();
        if !schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
          return Err(Violation::invalid_uri());
        }
      }
      Ok(())
    }
    Err(_) => {
      // Not an absolute URI — check if relative is allowed
      if opts.allow_relative && !value.is_empty() {
        // Validate as a relative reference using a fixed base URL.
        // This ensures syntactically invalid relative URIs are rejected.
        let base =
          url::Url::parse("http://example.com/").expect("hard-coded base URL must be valid");
        match url::Url::options().base_url(Some(&base)).parse(value) {
          Ok(_) => Ok(()),
          Err(_) => Err(Violation::invalid_uri()),
        }
      } else {
        Err(Violation::invalid_uri())
      }
    }
  }
}

/// Validates a string as a URL using the `url` crate's WHATWG parser.
fn validate_url(value: &str, opts: &UrlOptions) -> RuleResult {
  match url::Url::parse(value) {
    Ok(parsed) => {
      if let Some(schemes) = &opts.allowed_schemes {
        let scheme = parsed.scheme();
        if !schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme)) {
          return Err(Violation::invalid_url());
        }
      }
      Ok(())
    }
    Err(_) => Err(Violation::invalid_url()),
  }
}

/// Validates a string as an IP address according to the given options.
fn validate_ip(value: &str, opts: &IpOptions) -> RuleResult {
  // Handle bracket-literal notation
  let inner = if value.starts_with('[') && value.ends_with(']') {
    if !opts.allow_literal {
      return Err(Violation::invalid_ip());
    }
    &value[1..value.len() - 1]
  } else {
    value
  };

  // Try IPvFuture: v<hex>.<unreserved/sub-delims/:>
  if opts.allow_ipvfuture && is_ipvfuture(inner) {
    return Ok(());
  }

  // Try IPv4
  if opts.allow_ipv4 && inner.parse::<std::net::Ipv4Addr>().is_ok() {
    return Ok(());
  }

  // Try IPv6
  if opts.allow_ipv6 && inner.parse::<std::net::Ipv6Addr>().is_ok() {
    return Ok(());
  }

  Err(Violation::invalid_ip())
}

/// Checks if a string matches IPvFuture syntax per RFC 3986 §3.2.2:
/// `v<hex-digit>+.<unreserved / sub-delims / ":">`
fn is_ipvfuture(s: &str) -> bool {
  let bytes = s.as_bytes();
  if bytes.len() < 4 {
    return false;
  }
  if bytes[0] != b'v' && bytes[0] != b'V' {
    return false;
  }

  // Find the dot separator
  let dot_pos = match bytes.iter().position(|&b| b == b'.') {
    Some(p) if p > 1 => p,
    _ => return false,
  };

  // Hex digits between 'v' and '.'
  if !bytes[1..dot_pos].iter().all(|b| b.is_ascii_hexdigit()) {
    return false;
  }

  // After the dot: unreserved / sub-delims / ":"
  if dot_pos + 1 >= bytes.len() {
    return false;
  }
  bytes[dot_pos + 1..]
    .iter()
    .all(|&b| b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:".contains(&b))
}

// ============================================================================
// Hostname Validation Helpers
// ============================================================================

/// Returns `true` if `addr` is a reserved (non-public) IPv4 address.
fn is_reserved_ipv4(addr: std::net::Ipv4Addr) -> bool {
  let octets = addr.octets();
  let [a, b, _, _] = octets;

  // 0.0.0.0/8 – Current network
  a == 0
  // 10.0.0.0/8 – Private (RFC 1918)
  || a == 10
  // 100.64.0.0/10 – Shared address space (RFC 6598)
  || (a == 100 && (b & 0xC0) == 64)
  // 127.0.0.0/8 – Loopback
  || a == 127
  // 169.254.0.0/16 – Link-local
  || (a == 169 && b == 254)
  // 172.16.0.0/12 – Private (RFC 1918)
  || (a == 172 && (b & 0xF0) == 16)
  // 192.0.0.0/24 – IETF protocol assignments
  || (a == 192 && b == 0 && octets[2] == 0)
  // 192.0.2.0/24 – Documentation (RFC 5737)
  || (a == 192 && b == 0 && octets[2] == 2)
  // 192.168.0.0/16 – Private (RFC 1918)
  || (a == 192 && b == 168)
  // 198.18.0.0/15 – Benchmarking
  || (a == 198 && (b & 0xFE) == 18)
  // 198.51.100.0/24 – Documentation (RFC 5737)
  || (a == 198 && b == 51 && octets[2] == 100)
  // 203.0.113.0/24 – Documentation (RFC 5737)
  || (a == 203 && b == 0 && octets[2] == 113)
  // 224.0.0.0/4 – Multicast
  || (a & 0xF0) == 224
  // 240.0.0.0/4 – Reserved for future use + 255.255.255.255 broadcast
  || (a & 0xF0) == 240
}

/// Validates a single DNS label per RFC 952/1123.
fn is_valid_dns_label(label: &str) -> bool {
  let len = label.len();
  if len == 0 || len > 63 {
    return false;
  }
  let bytes = label.as_bytes();
  // Must start and end with alphanumeric
  if !bytes[0].is_ascii_alphanumeric() || !bytes[len - 1].is_ascii_alphanumeric() {
    return false;
  }
  // Interior characters: alphanumeric or hyphen
  bytes
    .iter()
    .all(|&b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Validates a hostname string according to the given options.
fn validate_hostname(value: &str, opts: &HostnameOptions) -> RuleResult {
  if value.is_empty() {
    return Err(Violation::invalid_hostname());
  }

  // Try parsing as an IP address (IPv4 or IPv6)
  if let Ok(ipv4) = value.parse::<std::net::Ipv4Addr>() {
    if !opts.allow_ip {
      return Err(Violation::invalid_hostname());
    }
    if opts.require_public_ipv4 && is_reserved_ipv4(ipv4) {
      return Err(Violation::invalid_hostname());
    }
    return Ok(());
  }

  if value.parse::<std::net::Ipv6Addr>().is_ok() {
    if !opts.allow_ip {
      return Err(Violation::invalid_hostname());
    }
    // IPv6 addresses are not IPv4, so require_public_ipv4 does not reject them
    return Ok(());
  }

  // Not an IP — treat as a hostname
  // Strip optional trailing dot (root label) if present
  let hostname = value.strip_suffix('.').unwrap_or(value);
  if hostname.is_empty() {
    return Err(Violation::invalid_hostname());
  }

  // Total length check (max 253 chars per RFC 1035, excluding optional trailing dot)
  if hostname.len() > 253 {
    return Err(Violation::invalid_hostname());
  }

  let labels: Vec<&str> = hostname.split('.').collect();

  // Single-label hostname (local name)
  if labels.len() == 1 {
    if !opts.allow_local {
      return Err(Violation::invalid_hostname());
    }
    return if is_valid_dns_label(labels[0]) {
      Ok(())
    } else {
      Err(Violation::invalid_hostname())
    };
  }

  // Multi-label hostname (DNS)
  if !opts.allow_dns {
    return Err(Violation::invalid_hostname());
  }

  // Validate each label
  for label in &labels {
    if !is_valid_dns_label(label) {
      return Err(Violation::invalid_hostname());
    }
  }

  // TLD must be alphabetic (no all-numeric TLDs)
  let tld = labels.last().unwrap();
  if !tld.bytes().all(|b| b.is_ascii_alphabetic()) {
    return Err(Violation::invalid_hostname());
  }

  Ok(())
}

// ============================================================================
// Email Validation Helper
// ============================================================================

/// Characters allowed in the local part of an email address (RFC 5321/5322 simplified).
fn is_valid_local_char(b: u8) -> bool {
  b.is_ascii_alphanumeric() || b"!#$%&'*+/=?^_`{|}~-.".contains(&b)
}

/// Validates an email address string according to the given options.
fn validate_email(value: &str, opts: &EmailOptions) -> RuleResult {
  // Split into local and domain parts
  let at_pos = match value.rfind('@') {
    Some(pos) => pos,
    None => {
      // No '@' — only valid if domain checking is disabled
      if !opts.check_domain {
        return validate_email_local_part(value, opts);
      }
      return Err(Violation::invalid_email());
    }
  };

  let local = &value[..at_pos];
  let domain = &value[at_pos + 1..];

  // Validate local part
  validate_email_local_part(local, opts)?;

  // Validate domain part (if enabled)
  if opts.check_domain {
    if domain.is_empty() {
      return Err(Violation::invalid_email());
    }

    // Handle IP-literal domains: `[192.168.0.1]` or `[IPv6:::1]`
    if domain.starts_with('[') && domain.ends_with(']') {
      if !opts.allow_ip {
        return Err(Violation::invalid_email());
      }
      let inner = &domain[1..domain.len() - 1];
      // Strip optional "IPv6:" prefix for IPv6 literals
      let ip_str = inner.strip_prefix("IPv6:").unwrap_or(inner);
      if ip_str.parse::<std::net::Ipv4Addr>().is_err()
        && ip_str.parse::<std::net::Ipv6Addr>().is_err()
      {
        return Err(Violation::invalid_email());
      }
      return Ok(());
    }

    // Validate as a hostname
    let hostname_opts = HostnameOptions {
      allow_dns: opts.allow_dns,
      allow_ip: false,
      allow_local: opts.allow_local,
      require_public_ipv4: false,
    };
    validate_hostname(domain, &hostname_opts).map_err(|_| Violation::invalid_email())?;
  }

  Ok(())
}

/// Validates the local part of an email address.
fn validate_email_local_part(local: &str, opts: &EmailOptions) -> RuleResult {
  let len = local.len();
  if len < opts.min_local_part_length || len > opts.max_local_part_length {
    return Err(Violation::invalid_email());
  }

  // Must not start or end with a dot
  if local.starts_with('.') || local.ends_with('.') {
    return Err(Violation::invalid_email());
  }

  // No consecutive dots
  if local.contains("..") {
    return Err(Violation::invalid_email());
  }

  // Check allowed characters
  if !local.bytes().all(is_valid_local_char) {
    return Err(Violation::invalid_email());
  }

  Ok(())
}

/// Dispatches date string validation to the active date crate.
/// When both `chrono` and `jiff` are enabled, `chrono` takes precedence.
#[cfg(feature = "chrono")]
fn validate_date_str_dispatch(value: &str, opts: &DateOptions) -> RuleResult {
  crate::rule_impls::date_chrono::validate_date_str(value, opts)
}

#[cfg(all(feature = "jiff", not(feature = "chrono")))]
fn validate_date_str_dispatch(value: &str, opts: &DateOptions) -> RuleResult {
  crate::rule_impls::date_jiff::validate_date_str(value, opts)
}

#[cfg(not(any(feature = "chrono", feature = "jiff")))]
fn validate_date_str_dispatch(_value: &str, _opts: &DateOptions) -> RuleResult {
  Err(Violation::new(
    crate::ViolationType::CustomError,
    "Date validation requires the `chrono` or `jiff` feature.",
  ))
}

/// Dispatches date range string validation to the active date crate.
#[cfg(feature = "chrono")]
fn validate_date_range_str_dispatch(value: &str, opts: &DateRangeOptions) -> RuleResult {
  crate::rule_impls::date_chrono::validate_date_range_str(value, opts)
}

#[cfg(all(feature = "jiff", not(feature = "chrono")))]
fn validate_date_range_str_dispatch(value: &str, opts: &DateRangeOptions) -> RuleResult {
  crate::rule_impls::date_jiff::validate_date_range_str(value, opts)
}

#[cfg(not(any(feature = "chrono", feature = "jiff")))]
fn validate_date_range_str_dispatch(_value: &str, _opts: &DateRangeOptions) -> RuleResult {
  Err(Violation::new(
    crate::ViolationType::CustomError,
    "Date range validation requires the `chrono` or `jiff` feature.",
  ))
}

impl Rule<str> {
  /// Validates a string value against this rule.
  pub(crate) fn validate_str(&self, value: &str) -> RuleResult {
    self.validate_str_inner(value, None)
  }

  /// Internal validation with inherited locale from an outer `WithMessage`.
  ///
  /// The `inherited_locale` is passed down through the rule tree so that
  /// inner `WithMessage` nodes can use it when their own locale is `None`.
  fn validate_str_inner(&self, value: &str, inherited_locale: Option<&str>) -> RuleResult {
    match self {
      Rule::Required => {
        if value.trim().is_empty() {
          Err(Violation::value_missing())
        } else {
          Ok(())
        }
      }
      Rule::MinLength(min) => {
        let len = value.chars().count();
        if len < *min {
          Err(Violation::too_short(*min, len))
        } else {
          Ok(())
        }
      }
      Rule::MaxLength(max) => {
        let len = value.chars().count();
        if len > *max {
          Err(Violation::too_long(*max, len))
        } else {
          Ok(())
        }
      }
      Rule::ExactLength(expected) => {
        let len = value.chars().count();
        if len != *expected {
          Err(Violation::exact_length(*expected, len))
        } else {
          Ok(())
        }
      }
      Rule::Pattern(cp) => {
        if cp.0.is_match(value) {
          Ok(())
        } else {
          Err(Violation::pattern_mismatch(cp.as_str()))
        }
      }
      Rule::Email(opts) => validate_email(value, opts),
      Rule::Url(opts) => validate_url(value, opts),
      Rule::Uri(opts) => validate_uri(value, opts),
      Rule::Ip(opts) => validate_ip(value, opts),
      Rule::Hostname(opts) => validate_hostname(value, opts),
      Rule::Date(opts) => validate_date_str_dispatch(value, opts),
      Rule::DateRange(opts) => validate_date_range_str_dispatch(value, opts),
      Rule::Equals(expected) => {
        if value == expected {
          Ok(())
        } else {
          Err(Violation::not_equal(expected))
        }
      }
      Rule::OneOf(allowed) => {
        if allowed.iter().any(|v| v.as_str() == value) {
          Ok(())
        } else {
          Err(Violation::not_one_of())
        }
      }
      Rule::All(rules) => {
        for rule in rules {
          rule.validate_str_inner(value, inherited_locale)?;
        }
        Ok(())
      }
      Rule::Any(rules) => {
        if rules.is_empty() {
          return Ok(());
        }
        let mut last_err = None;
        for rule in rules {
          match rule.validate_str_inner(value, inherited_locale) {
            Ok(()) => return Ok(()),
            Err(e) => last_err = Some(e),
          }
        }
        Err(last_err.unwrap())
      }
      Rule::Not(inner) => match inner.validate_str_inner(value, inherited_locale) {
        Ok(()) => Err(Violation::negation_failed()),
        Err(_) => Ok(()),
      },
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => {
        let should_apply = condition.evaluate_str(value);
        if should_apply {
          then_rule.validate_str_inner(value, inherited_locale)
        } else {
          match else_rule {
            Some(rule) => rule.validate_str_inner(value, inherited_locale),
            None => Ok(()),
          }
        }
      }
      Rule::Custom(f) => f(value),
      #[cfg(feature = "async")]
      Rule::CustomAsync(_) => Ok(()),
      Rule::Ref(name) => Err(Violation::unresolved_ref(name)),
      Rule::WithMessage {
        rule,
        message,
        locale,
      } => {
        let eff = locale.as_deref().or(inherited_locale);
        match message {
          Some(msg) => msg.wrap_result(rule.validate_str_inner(value, eff), value, eff),
          None => rule.validate_str_inner(value, eff),
        }
      }
      // Numeric rules don't apply to strings - pass through
      Rule::Min(_) | Rule::Max(_) | Rule::Range { .. } | Rule::Step(_) => Ok(()),
    }
  }

  /// Validates a string value and collects all violations.
  ///
  /// Returns `Ok(())` if validation passes, or `Err(Violations)` with all failures.
  pub(crate) fn validate_str_all(&self, value: &str) -> Result<(), crate::Violations> {
    let mut violations = crate::Violations::default();
    self.collect_violations_str(value, None, &mut violations);
    if violations.is_empty() {
      Ok(())
    } else {
      Err(violations)
    }
  }

  /// Validates an optional string value.
  #[allow(dead_code)] // Reserved for a future `validate_option` public API
  pub(crate) fn validate_str_option(&self, value: Option<&str>) -> RuleResult {
    match value {
      Some(v) => self.validate_str(v),
      None if self.requires_value() => Err(Violation::value_missing()),
      None => Ok(()),
    }
  }

  /// Validates an optional string value and collects all violations.
  #[allow(dead_code)] // Reserved for a future `validate_option_all` public API
  pub(crate) fn validate_str_option_all(
    &self,
    value: Option<&str>,
  ) -> Result<(), crate::Violations> {
    match value {
      Some(v) => self.validate_str_all(v),
      None if self.requires_value() => Err(crate::Violations::from(Violation::value_missing())),
      None => Ok(()),
    }
  }

  /// Helper to collect all violations recursively.
  fn collect_violations_str(
    &self,
    value: &str,
    inherited_locale: Option<&str>,
    violations: &mut crate::Violations,
  ) {
    match self {
      Rule::All(rules) => {
        for rule in rules {
          rule.collect_violations_str(value, inherited_locale, violations);
        }
      }
      Rule::Any(rules) => {
        // For Any, we only add violations if ALL rules fail
        let mut any_violations = crate::Violations::default();
        let mut any_passed = false;
        for rule in rules {
          let mut rule_violations = crate::Violations::default();
          rule.collect_violations_str(value, inherited_locale, &mut rule_violations);
          if rule_violations.is_empty() {
            any_passed = true;
            break;
          }
          any_violations.extend(rule_violations);
        }
        if !any_passed && !rules.is_empty() {
          violations.extend(any_violations);
        }
      }
      Rule::When {
        condition,
        then_rule,
        else_rule,
      } => {
        let should_apply = condition.evaluate_str(value);
        if should_apply {
          then_rule.collect_violations_str(value, inherited_locale, violations);
        } else if let Some(rule) = else_rule {
          rule.collect_violations_str(value, inherited_locale, violations);
        }
      }
      Rule::WithMessage {
        rule,
        message,
        locale,
      } => {
        let eff = locale.as_deref().or(inherited_locale);
        match message {
          Some(msg) => {
            let mut inner_violations = crate::Violations::default();
            rule.collect_violations_str(value, eff, &mut inner_violations);
            msg.wrap_violations(inner_violations, value, eff, violations);
          }
          None => rule.collect_violations_str(value, eff, violations),
        }
      }
      _ => {
        if let Err(v) = self.validate_str_inner(value, inherited_locale) {
          violations.push(v);
        }
      }
    }
  }
}

impl ValidateRef<str> for Rule<str> {
  fn validate_ref(&self, value: &str) -> crate::ValidatorResult {
    Rule::validate_str(self, value)
  }
}

/// Convenience so `rule.validate_ref(&owned_string)` compiles; same as the `&str` entry point.
impl ValidateRefAll<str> for Rule<str> {
  fn validate_ref_all(&self, value: &str) -> Result<(), crate::Violations> {
    self.validate_str_all(value)
  }
}

impl ValidateRef<str> for LocalizedRule<'_, str> {
  fn validate_ref(&self, value: &str) -> crate::ValidatorResult {
    self.rule.validate_str_inner(value, self.locale)
  }
}

impl ValidateRefAll<str> for LocalizedRule<'_, str> {
  fn validate_ref_all(&self, value: &str) -> Result<(), crate::Violations> {
    let mut violations = crate::Violations::default();
    self
      .rule
      .collect_violations_str(value, self.locale, &mut violations);
    super::into_result(violations)
  }
}

impl ValidateRef<String> for Rule<str> {
  fn validate_ref(&self, value: &String) -> crate::ValidatorResult {
    self.validate_str_inner(value, None)
  }
}

impl Validate<Option<String>> for Rule<str> {
  fn validate(&self, value: Option<String>) -> crate::ValidatorResult {
    match value {
      None if self.requires_value() => Err(Violation::value_missing()),
      None => Ok(()),
      Some(ref v) => ValidateRef::<String>::validate_ref(self, v),
    }
  }
}

impl ValidateRef<Option<String>> for Rule<str> {
  fn validate_ref(&self, value: &Option<String>) -> crate::ValidatorResult {
    match value {
      None if self.requires_value() => Err(Violation::value_missing()),
      None => Ok(()),
      Some(v) => ValidateRef::<String>::validate_ref(self, v),
    }
  }
}

// ============================================================================
// Async String Validation
// ============================================================================

#[cfg(feature = "async")]
impl Rule<str> {
  /// Validates a string value asynchronously.
  ///
  /// Runs all rules: sync rules execute inline, `CustomAsync` rules are awaited.
  pub(crate) async fn validate_str_async(&self, value: &str) -> RuleResult {
    self.validate_str_async_inner(value, None).await
  }

  /// Internal async validation with inherited locale.
  /// Handles both sync and async rules in a single traversal.
  fn validate_str_async_inner<'a>(
    &'a self,
    value: &'a str,
    inherited_locale: Option<&'a str>,
  ) -> std::pin::Pin<Box<dyn std::future::Future<Output = RuleResult> + Send + 'a>> {
    Box::pin(async move {
      match self {
        Rule::CustomAsync(f) => f(value).await,

        Rule::All(rules) => {
          for rule in rules {
            rule
              .validate_str_async_inner(value, inherited_locale)
              .await?;
          }
          Ok(())
        }
        Rule::Any(rules) => {
          if rules.is_empty() {
            return Ok(());
          }
          let mut last_err = None;
          for rule in rules {
            match rule.validate_str_async_inner(value, inherited_locale).await {
              Ok(()) => return Ok(()),
              Err(e) => last_err = Some(e),
            }
          }
          Err(last_err.unwrap())
        }
        Rule::Not(inner) => match inner
          .validate_str_async_inner(value, inherited_locale)
          .await
        {
          Ok(()) => Err(Violation::negation_failed()),
          Err(_) => Ok(()),
        },
        Rule::When {
          condition,
          then_rule,
          else_rule,
        } => {
          if condition.evaluate_str(value) {
            then_rule
              .validate_str_async_inner(value, inherited_locale)
              .await
          } else {
            match else_rule {
              Some(rule) => rule.validate_str_async_inner(value, inherited_locale).await,
              None => Ok(()),
            }
          }
        }
        Rule::WithMessage {
          rule,
          message,
          locale,
        } => {
          let eff = locale.as_deref().or(inherited_locale);
          match message {
            Some(msg) => {
              msg.wrap_result(rule.validate_str_async_inner(value, eff).await, value, eff)
            }
            None => rule.validate_str_async_inner(value, eff).await,
          }
        }

        // All sync rules — delegate to sync validation
        other => other.validate_str_inner(value, inherited_locale),
      }
    })
  }
}

#[cfg(feature = "async")]
impl Rule<str> {
  /// Validates a string value asynchronously and collects all violations.
  pub(crate) async fn validate_str_all_async(&self, value: &str) -> Result<(), crate::Violations> {
    let mut violations = crate::Violations::default();
    self
      .collect_violations_str_async(value, None, &mut violations)
      .await;
    if violations.is_empty() {
      Ok(())
    } else {
      Err(violations)
    }
  }

  /// Async counterpart of `collect_violations_str`.
  fn collect_violations_str_async<'a>(
    &'a self,
    value: &'a str,
    inherited_locale: Option<&'a str>,
    violations: &'a mut crate::Violations,
  ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    collect_violations_async!(
      self,
      value,
      inherited_locale,
      violations,
      collect = collect_violations_str_async,
      leaf = validate_str_async_inner,
      when = |condition| condition.evaluate_str(value),
      message_value = value,
    )
  }
}

#[cfg(feature = "async")]
impl crate::ValidateRefAllAsync<str> for Rule<str> {
  async fn validate_ref_all_async(&self, value: &str) -> Result<(), crate::Violations> {
    self.validate_str_all_async(value).await
  }
}

#[cfg(feature = "async")]
impl crate::ValidateRefAsync<str> for Rule<str> {
  async fn validate_ref_async(&self, value: &str) -> crate::ValidatorResult {
    self.validate_str_async(value).await
  }
}

#[cfg(feature = "async")]
impl crate::ValidateRefAsync<str> for LocalizedRule<'_, str> {
  async fn validate_ref_async(&self, value: &str) -> crate::ValidatorResult {
    self.rule.validate_str_async_inner(value, self.locale).await
  }
}

#[cfg(feature = "async")]
impl crate::ValidateRefAllAsync<str> for LocalizedRule<'_, str> {
  async fn validate_ref_all_async(&self, value: &str) -> Result<(), crate::Violations> {
    let mut violations = crate::Violations::default();
    self
      .rule
      .collect_violations_str_async(value, self.locale, &mut violations)
      .await;
    super::into_result(violations)
  }
}

/// Async counterpart of `ValidateRef<String>`.
#[cfg(feature = "async")]
impl crate::ValidateRefAsync<String> for Rule<str> {
  async fn validate_ref_async(&self, value: &String) -> crate::ValidatorResult {
    self.validate_str_async_inner(value, None).await
  }
}

#[cfg(feature = "async")]
impl crate::ValidateAsync<Option<String>> for Rule<str> {
  async fn validate_async(&self, value: Option<String>) -> crate::ValidatorResult {
    match value {
      None if self.requires_value() => Err(Violation::value_missing()),
      None => Ok(()),
      Some(ref v) => self.validate_str_async_inner(v, None).await,
    }
  }
}

#[cfg(feature = "async")]
impl crate::ValidateRefAsync<Option<String>> for Rule<str> {
  async fn validate_ref_async(&self, value: &Option<String>) -> crate::ValidatorResult {
    match value {
      None if self.requires_value() => Err(Violation::value_missing()),
      None => Ok(()),
      Some(v) => self.validate_str_async_inner(v, None).await,
    }
  }
}

// ============================================================================
// Tests
// ============================================================================

#[cfg(test)]
mod tests {
  use crate::rule::{Condition, Rule};
  use crate::{EmailOptions, Validate, ValidateRef, Violation};

  // ========================================================================
  // Option<String> Validation Tests
  // ========================================================================

  #[test]
  fn validate_option_string_none_is_ok_when_not_required() {
    let rule = Rule::<str>::All(vec![]);

    assert!(Validate::<Option<String>>::validate(&rule, None).is_ok());
  }

  #[test]
  fn validate_option_string_none_errors_when_required() {
    let rule = Rule::<str>::Required;

    let result = Validate::<Option<String>>::validate(&rule, None);
    assert_eq!(result, Err(Violation::value_missing()));
  }

  #[test]
  fn validate_option_string_some_delegates_to_string_validation() {
    let rule = Rule::<str>::Email(EmailOptions::default());

    assert!(
      Validate::<Option<String>>::validate(&rule, Some("user@example.com".to_owned())).is_ok()
    );
    assert!(Validate::<Option<String>>::validate(&rule, Some("not-an-email".to_owned())).is_err());
  }

  #[test]
  fn validate_ref_option_string_none_is_ok_when_not_required() {
    let rule = Rule::<str>::All(vec![]);

    assert!(ValidateRef::<Option<String>>::validate_ref(&rule, &None).is_ok());
  }

  #[test]
  fn validate_ref_option_string_none_errors_when_required() {
    let rule = Rule::<str>::Required;

    let result = ValidateRef::<Option<String>>::validate_ref(&rule, &None);
    assert_eq!(result, Err(Violation::value_missing()));
  }

  #[test]
  fn validate_ref_option_string_some_delegates_to_string_validation() {
    let rule = Rule::<str>::Email(EmailOptions::default());
    let valid = Some("user@example.com".to_owned());
    let invalid = Some("not-an-email".to_owned());

    assert!(ValidateRef::<Option<String>>::validate_ref(&rule, &valid).is_ok());
    assert!(ValidateRef::<Option<String>>::validate_ref(&rule, &invalid).is_err());
  }

  // ========================================================================
  // String Validation Tests
  // ========================================================================

  #[test]
  fn test_validate_str_required() {
    let rule = Rule::<str>::Required;
    assert!(rule.validate_str("hello").is_ok());
    assert!(rule.validate_str("").is_err());
    assert!(rule.validate_str("   ").is_err());
  }

  #[test]
  fn test_validate_str_min_length() {
    let rule = Rule::<str>::MinLength(3);
    assert!(rule.validate_str("hello").is_ok());
    assert!(rule.validate_str("abc").is_ok());
    assert!(rule.validate_str("ab").is_err());
    assert!(rule.validate_str("").is_err());
  }

  #[test]
  fn test_validate_str_max_length() {
    let rule = Rule::<str>::MaxLength(5);
    assert!(rule.validate_str("hello").is_ok());
    assert!(rule.validate_str("hi").is_ok());
    assert!(rule.validate_str("").is_ok());
    assert!(rule.validate_str("hello!").is_err());
  }

  #[test]
  fn test_validate_str_exact_length() {
    let rule = Rule::<str>::ExactLength(5);
    assert!(rule.validate_str("hello").is_ok());
    assert!(rule.validate_str("hi").is_err());
    assert!(rule.validate_str("hello!").is_err());
  }

  #[test]
  fn test_validate_str_pattern() {
    let rule = Rule::<str>::pattern(r"^\d+$").unwrap();
    assert!(rule.validate_str("123").is_ok());
    assert!(rule.validate_str("abc").is_err());
    assert!(rule.validate_str("12a").is_err());
  }

  #[test]
  fn test_validate_str_email() {
    let rule = Rule::<str>::Email(Default::default());
    assert!(rule.validate_str("user@example.com").is_ok());
    assert!(rule.validate_str("user@sub.example.com").is_ok());
    assert!(rule.validate_str("invalid").is_err());
    assert!(rule.validate_str("@example.com").is_err());
    assert!(rule.validate_str("user@").is_err());
    assert!(rule.validate_str("").is_err());
    assert!(rule.validate_str(".user@example.com").is_err());
    assert!(rule.validate_str("user.@example.com").is_err());
    assert!(rule.validate_str("u..ser@example.com").is_err());
  }

  #[test]
  fn test_validate_str_email_allow_ip() {
    let rule = Rule::<str>::Email(crate::EmailOptions {
      allow_ip: true,
      ..Default::default()
    });
    assert!(rule.validate_str("user@[192.168.0.1]").is_ok());
    assert!(rule.validate_str("user@[IPv6:::1]").is_ok());
    assert!(rule.validate_str("user@example.com").is_ok());
    // IP without brackets must still be rejected (RFC 5321 requires brackets)
    assert!(rule.validate_str("user@192.168.0.1").is_err());
    assert!(rule.validate_str("user@[not-an-ip]").is_err());
  }

  #[test]
  fn test_validate_str_email_allow_local() {
    let rule = Rule::<str>::Email(crate::EmailOptions {
      allow_local: true,
      ..Default::default()
    });
    assert!(rule.validate_str("user@localhost").is_ok());
    assert!(rule.validate_str("user@example.com").is_ok());

    // Without allow_local, localhost is rejected
    let strict = Rule::<str>::Email(Default::default());
    assert!(strict.validate_str("user@localhost").is_err());
  }

  #[test]
  fn test_validate_str_email_no_check_domain() {
    let rule = Rule::<str>::Email(crate::EmailOptions {
      check_domain: false,
      ..Default::default()
    });
    assert!(rule.validate_str("user").is_ok());
    assert!(rule.validate_str("user@anything").is_ok());
    assert!(rule.validate_str("").is_err()); // still enforces min_local_part_length
  }

  #[test]
  fn test_validate_str_email_local_part_length() {
    let rule = Rule::<str>::Email(crate::EmailOptions {
      min_local_part_length: 3,
      max_local_part_length: 10,
      ..Default::default()
    });
    assert!(rule.validate_str("abc@example.com").is_ok());
    assert!(rule.validate_str("ab@example.com").is_err()); // too short
    assert!(rule.validate_str("abcdefghijk@example.com").is_err()); // too long (11 chars)
    assert!(rule.validate_str("abcdefghij@example.com").is_ok()); // exactly 10
  }

  #[test]
  fn test_validate_str_email_ip_rejected_by_default() {
    let rule = Rule::<str>::Email(Default::default());
    assert!(rule.validate_str("user@[192.168.0.1]").is_err());
  }

  #[test]
  fn test_validate_str_email_local_rejected_by_default() {
    let rule = Rule::<str>::Email(Default::default());
    assert!(rule.validate_str("user@localhost").is_err());
  }

  #[test]
  fn test_validate_str_url() {
    let rule = Rule::<str>::Url(crate::UrlOptions::default());
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("https://example.com/path").is_ok());
    assert!(rule.validate_str("not-a-url").is_err());
    assert!(rule.validate_str("ftp://example.com").is_err()); // Only http/https by default
  }

  #[test]
  fn test_validate_str_url_any_scheme() {
    let rule = Rule::<str>::Url(crate::UrlOptions {
      allowed_schemes: None,
    });
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("https://example.com").is_ok());
    assert!(rule.validate_str("ftp://example.com").is_ok());
    assert!(rule.validate_str("custom://example.com").is_ok());
    assert!(rule.validate_str("not-a-url").is_err());
  }

  #[test]
  fn test_validate_str_url_custom_schemes() {
    let rule = Rule::<str>::Url(crate::UrlOptions {
      allowed_schemes: Some(vec!["ftp".into(), "ftps".into()]),
    });
    assert!(rule.validate_str("ftp://example.com").is_ok());
    assert!(rule.validate_str("ftps://example.com").is_ok());
    assert!(rule.validate_str("http://example.com").is_err());
    assert!(rule.validate_str("https://example.com").is_err());
  }

  #[test]
  fn test_validate_str_url_scheme_case_insensitive() {
    let rule = Rule::<str>::Url(crate::UrlOptions {
      allowed_schemes: Some(vec!["https".into()]),
    });
    assert!(rule.validate_str("https://example.com").is_ok());
    assert!(rule.validate_str("HTTPS://example.com").is_ok());
    assert!(rule.validate_str("http://example.com").is_err());
  }

  #[test]
  fn test_validate_str_url_composed_with_required() {
    let rule = Rule::<str>::Required.and(Rule::Url(crate::UrlOptions::default()));
    assert!(rule.validate_str("https://example.com").is_ok());
    assert!(rule.validate_str("").is_err());
    assert!(rule.validate_str("not-a-url").is_err());
  }

  #[test]
  fn test_validate_str_url_compiled() {
    let rule = Rule::<str>::Url(crate::UrlOptions::default());
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(
      rule
        .validate_str("https://example.com/path?q=1#frag")
        .is_ok()
    );
    assert!(rule.validate_str("not-a-url").is_err());
    assert!(rule.validate_str("ftp://example.com").is_err());
  }

  #[test]
  fn test_validate_str_url_with_message() {
    let rule =
      Rule::<str>::Url(crate::UrlOptions::default()).with_message("Please enter a valid URL");
    let err = rule.validate_str("bad").unwrap_err();
    assert_eq!(err.message(), "Please enter a valid URL");
  }

  #[test]
  fn test_validate_str_equals() {
    let rule = Rule::<str>::Equals("secret".to_string());
    assert!(rule.validate_str("secret").is_ok());
    assert!(rule.validate_str("wrong").is_err());
  }

  #[test]
  fn test_validate_str_one_of() {
    let rule = Rule::<str>::OneOf(vec!["a".to_string(), "b".to_string(), "c".to_string()]);
    assert!(rule.validate_str("a").is_ok());
    assert!(rule.validate_str("b").is_ok());
    assert!(rule.validate_str("d").is_err());
  }

  #[test]
  fn test_validate_str_all() {
    let rule = Rule::<str>::MinLength(3).and(Rule::MaxLength(10));
    assert!(rule.validate_str("hello").is_ok());
    assert!(rule.validate_str("hi").is_err());
    assert!(rule.validate_str("hello world!").is_err());
  }

  #[test]
  fn test_validate_str_any() {
    let rule = Rule::<str>::Email(Default::default()).or(Rule::Url(Default::default()));
    assert!(rule.validate_str("user@example.com").is_ok());
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("neither").is_err());
  }

  #[test]
  fn test_validate_str_not() {
    let rule = Rule::<str>::MinLength(5).not();
    assert!(rule.validate_str("hi").is_ok()); // Less than 5 chars, so NOT passes
    assert!(rule.validate_str("hello").is_err()); // 5 chars, so NOT fails
  }

  #[test]
  fn test_validate_str_when() {
    let rule = Rule::<str>::When {
      condition: Condition::IsNotEmpty,
      then_rule: Box::new(Rule::MinLength(5)),
      else_rule: None,
    };
    assert!(rule.validate_str("").is_ok()); // Empty, condition false, no rule applied
    assert!(rule.validate_str("hello").is_ok()); // Not empty, MinLength(5) passes
    assert!(rule.validate_str("hi").is_err()); // Not empty, MinLength(5) fails
  }

  #[test]
  fn test_validate_str_with_message() {
    let rule = Rule::<str>::MinLength(8).with_message("Password too short.");
    let result = rule.validate_str("hi");
    assert!(result.is_err());
    let violation = result.unwrap_err();
    assert_eq!(violation.message(), "Password too short.");
  }

  #[test]
  fn test_validate_str_all_violations() {
    let rule = Rule::<str>::MinLength(3)
      .and(Rule::MaxLength(5))
      .and(Rule::pattern(r"^\d+$").unwrap());

    assert!(rule.validate_str_all("123").is_ok());

    let result = rule.validate_str_all("ab");
    assert!(result.is_err());
    let violations = result.unwrap_err();
    assert!(!violations.is_empty()); // At least TooShort
  }

  // ========================================================================
  // Option Validation (String) Tests
  // ========================================================================

  #[test]
  fn test_validate_str_option_none_non_required() {
    let rule = Rule::<str>::MinLength(3);
    assert!(rule.validate_str_option(None).is_ok());

    let rule = Rule::<str>::pattern(r"^\d+$").unwrap();
    assert!(rule.validate_str_option(None).is_ok());

    let rule = Rule::<str>::Email(Default::default());
    assert!(rule.validate_str_option(None).is_ok());
  }

  #[test]
  fn test_validate_str_option_none_required() {
    let rule = Rule::<str>::Required;
    assert!(rule.validate_str_option(None).is_err());

    let violation = rule.validate_str_option(None).unwrap_err();
    assert_eq!(
      violation.violation_type(),
      crate::ViolationType::ValueMissing
    );
  }

  #[test]
  fn test_validate_str_option_none_all_with_required() {
    let rule = Rule::<str>::Required.and(Rule::MinLength(3));
    assert!(rule.validate_str_option(None).is_err());
  }

  #[test]
  fn test_validate_str_option_none_all_without_required() {
    let rule = Rule::<str>::MinLength(3).and(Rule::MaxLength(10));
    assert!(rule.validate_str_option(None).is_ok());
  }

  #[test]
  fn test_validate_str_option_some_valid() {
    let rule = Rule::<str>::MinLength(3);
    assert!(rule.validate_str_option(Some("hello")).is_ok());
  }

  #[test]
  fn test_validate_str_option_some_invalid() {
    let rule = Rule::<str>::MinLength(5);
    assert!(rule.validate_str_option(Some("hi")).is_err());
  }

  #[test]
  fn test_validate_str_option_all() {
    let rule = Rule::<str>::Required.and(Rule::MinLength(3));

    let result = rule.validate_str_option_all(None);
    assert!(result.is_err());
    let violations = result.unwrap_err();
    assert_eq!(violations.len(), 1);

    assert!(rule.validate_str_option_all(Some("hello")).is_ok());
    assert!(rule.validate_str_option_all(Some("hi")).is_err());
  }

  // ========================================================================
  // URI Validation Tests
  // ========================================================================

  #[test]
  fn test_validate_uri_absolute_default() {
    let rule = Rule::<str>::Uri(crate::UriOptions::default());
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("https://example.com/path?q=1").is_ok());
    assert!(rule.validate_str("ftp://files.example.com").is_ok());
  }

  #[test]
  fn test_validate_uri_relative_default() {
    let rule = Rule::<str>::Uri(crate::UriOptions::default());
    assert!(rule.validate_str("/path/to/resource").is_ok());
    assert!(rule.validate_str("relative/path").is_ok());
    assert!(rule.validate_str("../parent").is_ok());
  }

  #[test]
  fn test_validate_uri_empty_string() {
    let rule = Rule::<str>::Uri(crate::UriOptions::default());
    // Empty string is not a valid relative URI
    assert!(rule.validate_str("").is_err());
  }

  #[test]
  fn test_validate_uri_absolute_only() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: None,
    });
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("relative/path").is_err());
  }

  #[test]
  fn test_validate_uri_relative_only() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: false,
      allow_relative: true,
      allowed_schemes: None,
    });
    assert!(rule.validate_str("http://example.com").is_err());
    assert!(rule.validate_str("/path/to/resource").is_ok());
  }

  #[test]
  fn test_validate_uri_both_disabled() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: false,
      allow_relative: false,
      allowed_schemes: None,
    });
    assert!(rule.validate_str("http://example.com").is_err());
    assert!(rule.validate_str("relative/path").is_err());
  }

  #[test]
  fn test_validate_uri_allowed_schemes() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: Some(vec!["https".into()]),
    });
    assert!(rule.validate_str("https://example.com").is_ok());
    assert!(rule.validate_str("http://example.com").is_err());
    assert!(rule.validate_str("ftp://example.com").is_err());
  }

  #[test]
  fn test_validate_uri_scheme_case_insensitive() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: Some(vec!["HTTPS".into()]),
    });
    assert!(rule.validate_str("https://example.com").is_ok());
  }

  #[test]
  fn test_validate_uri_with_message() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: Some(vec!["https".into()]),
    })
    .with_message("Must be a secure URL.");

    let result = rule.validate_str("http://example.com");
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().message(), "Must be a secure URL.");
  }

  #[test]
  fn test_validate_uri_composed() {
    let rule = Rule::<str>::Required.and(Rule::Uri(crate::UriOptions::default()));
    assert!(rule.validate_str("http://example.com").is_ok());
    assert!(rule.validate_str("").is_err());
  }

  #[test]
  fn test_validate_uri_scheme_restriction() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: Some(vec!["https".into()]),
    });
    assert!(rule.validate_str("https://example.com").is_ok());
    assert!(rule.validate_str("http://example.com").is_err());
  }

  // ========================================================================
  // IP Validation Tests
  // ========================================================================

  #[test]
  fn test_validate_ip_v4_default() {
    let rule = Rule::<str>::Ip(crate::IpOptions::default());
    assert!(rule.validate_str("192.168.1.1").is_ok());
    assert!(rule.validate_str("0.0.0.0").is_ok());
    assert!(rule.validate_str("255.255.255.255").is_ok());
  }

  #[test]
  fn test_validate_ip_v4_invalid() {
    let rule = Rule::<str>::Ip(crate::IpOptions::default());
    assert!(rule.validate_str("256.1.1.1").is_err());
    assert!(rule.validate_str("not-an-ip").is_err());
    assert!(rule.validate_str("").is_err());
  }

  #[test]
  fn test_validate_ip_v6_default() {
    let rule = Rule::<str>::Ip(crate::IpOptions::default());
    assert!(rule.validate_str("::1").is_ok());
    assert!(rule.validate_str("2001:db8::1").is_ok());
    assert!(rule.validate_str("fe80::1%25eth0").is_err()); // zone id not valid for std parser
  }

  #[test]
  fn test_validate_ip_v4_only() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipv4: true,
      allow_ipv6: false,
      ..Default::default()
    });
    assert!(rule.validate_str("192.168.1.1").is_ok());
    assert!(rule.validate_str("::1").is_err());
  }

  #[test]
  fn test_validate_ip_v6_only() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipv4: false,
      allow_ipv6: true,
      ..Default::default()
    });
    assert!(rule.validate_str("192.168.1.1").is_err());
    assert!(rule.validate_str("::1").is_ok());
  }

  #[test]
  fn test_validate_ip_literal_brackets() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_literal: true,
      ..Default::default()
    });
    assert!(rule.validate_str("[::1]").is_ok());
    assert!(rule.validate_str("[192.168.1.1]").is_ok());
  }

  #[test]
  fn test_validate_ip_literal_disabled() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_literal: false,
      ..Default::default()
    });
    assert!(rule.validate_str("[::1]").is_err());
    assert!(rule.validate_str("::1").is_ok());
  }

  #[test]
  fn test_validate_ip_ipvfuture() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipvfuture: true,
      ..Default::default()
    });
    assert!(rule.validate_str("v1.test").is_ok());
    assert!(rule.validate_str("vFF.hello:world").is_ok());
  }

  #[test]
  fn test_validate_ip_ipvfuture_disabled() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipvfuture: false,
      allow_ipv4: false,
      allow_ipv6: false,
      allow_literal: false,
    });
    assert!(rule.validate_str("v1.test").is_err());
  }

  #[test]
  fn test_validate_ip_ipvfuture_in_brackets() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipvfuture: true,
      allow_literal: true,
      ..Default::default()
    });
    assert!(rule.validate_str("[v1.test]").is_ok());
  }

  #[test]
  fn test_validate_ip_with_message() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipv4: true,
      allow_ipv6: false,
      ..Default::default()
    })
    .with_message("Must be an IPv4 address.");

    let result = rule.validate_str("::1");
    assert!(result.is_err());
    assert_eq!(result.unwrap_err().message(), "Must be an IPv4 address.");
  }

  #[test]
  fn test_validate_ip_composed() {
    let rule = Rule::<str>::Required.and(Rule::Ip(crate::IpOptions::default()));
    assert!(rule.validate_str("192.168.1.1").is_ok());
    assert!(rule.validate_str("").is_err());
  }

  #[test]
  fn test_validate_ip_all_violations() {
    let rule = Rule::<str>::Required.and(Rule::Ip(crate::IpOptions {
      allow_ipv4: true,
      allow_ipv6: false,
      ..Default::default()
    }));

    assert!(rule.validate_str_all("192.168.1.1").is_ok());

    let result = rule.validate_str_all("::1");
    assert!(result.is_err());
  }

  // ========================================================================
  // Serialization Tests for Uri / Ip
  // ========================================================================

  #[test]
  fn test_uri_rule_serialization() {
    let rule = Rule::<str>::Uri(crate::UriOptions {
      allow_absolute: true,
      allow_relative: false,
      allowed_schemes: Some(vec!["https".into()]),
    });
    let json = serde_json::to_string(&rule).unwrap();
    let deserialized: Rule<str> = serde_json::from_str(&json).unwrap();
    assert_eq!(rule, deserialized);
  }

  #[test]
  fn test_ip_rule_serialization() {
    let rule = Rule::<str>::Ip(crate::IpOptions {
      allow_ipv4: true,
      allow_ipv6: false,
      allow_ipvfuture: true,
      allow_literal: false,
    });
    let json = serde_json::to_string(&rule).unwrap();
    let deserialized: Rule<str> = serde_json::from_str(&json).unwrap();
    assert_eq!(rule, deserialized);
  }

  // ========================================================================
  // Convenience Constructor Tests
  // ========================================================================

  #[test]
  fn test_uri_constructor() {
    let opts = crate::UriOptions::default();
    let rule = Rule::<str>::uri(opts.clone());
    assert_eq!(rule, Rule::Uri(opts));
  }

  #[test]
  fn test_ip_constructor() {
    let opts = crate::IpOptions::default();
    let rule = Rule::<str>::ip(opts.clone());
    assert_eq!(rule, Rule::Ip(opts));
  }

  // ========================================================================
  // Hostname Validation Tests
  // ========================================================================

  #[test]
  fn test_validate_hostname_dns() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    assert!(rule.validate_str("example.com").is_ok());
    assert!(rule.validate_str("sub.example.com").is_ok());
    assert!(rule.validate_str("deep.sub.example.com").is_ok());
    assert!(rule.validate_str("example.co.uk").is_ok());
    assert!(rule.validate_str("a.com").is_ok());
  }

  #[test]
  fn test_validate_hostname_dns_trailing_dot() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    assert!(rule.validate_str("example.com.").is_ok());
  }

  #[test]
  fn test_validate_hostname_dns_disallowed() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      allow_dns: false,
      ..Default::default()
    });
    assert!(rule.validate_str("example.com").is_err());
    assert!(rule.validate_str("sub.example.com").is_err());
  }

  #[test]
  fn test_validate_hostname_ip_allowed() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    assert!(rule.validate_str("192.168.1.1").is_ok());
    assert!(rule.validate_str("10.0.0.1").is_ok());
    assert!(rule.validate_str("::1").is_ok());
  }

  #[test]
  fn test_validate_hostname_ip_disallowed() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      allow_ip: false,
      ..Default::default()
    });
    assert!(rule.validate_str("192.168.1.1").is_err());
    assert!(rule.validate_str("::1").is_err());
    // DNS hostnames should still be accepted
    assert!(rule.validate_str("example.com").is_ok());
  }

  #[test]
  fn test_validate_hostname_local_default_rejected() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    assert!(rule.validate_str("localhost").is_err());
    assert!(rule.validate_str("myhost").is_err());
  }

  #[test]
  fn test_validate_hostname_local_allowed() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      allow_local: true,
      ..Default::default()
    });
    assert!(rule.validate_str("localhost").is_ok());
    assert!(rule.validate_str("myhost").is_ok());
    assert!(rule.validate_str("server1").is_ok());
  }

  #[test]
  fn test_validate_hostname_require_public_ipv4() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      require_public_ipv4: true,
      ..Default::default()
    });
    // Public IPs should pass
    assert!(rule.validate_str("8.8.8.8").is_ok());
    assert!(rule.validate_str("1.1.1.1").is_ok());
    assert!(rule.validate_str("203.0.114.1").is_ok());

    // Reserved IPs should fail
    assert!(rule.validate_str("10.0.0.1").is_err());
    assert!(rule.validate_str("172.16.0.1").is_err());
    assert!(rule.validate_str("192.168.1.1").is_err());
    assert!(rule.validate_str("127.0.0.1").is_err());
    assert!(rule.validate_str("169.254.1.1").is_err());
    assert!(rule.validate_str("0.0.0.0").is_err());
    assert!(rule.validate_str("255.255.255.255").is_err());
    assert!(rule.validate_str("192.0.2.1").is_err());
    assert!(rule.validate_str("198.51.100.1").is_err());
    assert!(rule.validate_str("203.0.113.1").is_err());
    assert!(rule.validate_str("100.64.0.1").is_err());
    assert!(rule.validate_str("224.0.0.1").is_err());
    assert!(rule.validate_str("240.0.0.1").is_err());
    assert!(rule.validate_str("198.18.0.1").is_err());

    // IPv6 should still be accepted (not affected by require_public_ipv4)
    assert!(rule.validate_str("::1").is_ok());

    // DNS hostnames should still be accepted
    assert!(rule.validate_str("example.com").is_ok());
  }

  #[test]
  fn test_validate_hostname_invalid_inputs() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    assert!(rule.validate_str("").is_err());
    assert!(rule.validate_str("-example.com").is_err());
    assert!(rule.validate_str("example-.com").is_err());
    assert!(rule.validate_str("exam ple.com").is_err());
    assert!(rule.validate_str(".com").is_err());
    assert!(rule.validate_str("example.123").is_err());
  }

  #[test]
  fn test_validate_hostname_label_length() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    // Label with 63 chars - ok
    let long_label = "a".repeat(63);
    assert!(rule.validate_str(&format!("{}.com", long_label)).is_ok());
    // Label with 64 chars - too long
    let too_long_label = "a".repeat(64);
    assert!(
      rule
        .validate_str(&format!("{}.com", too_long_label))
        .is_err()
    );
  }

  #[test]
  fn test_validate_hostname_total_length() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default());
    // Total length > 253 should fail
    let long_hostname = format!(
      "{}.{}.{}.{}.com",
      "a".repeat(63),
      "b".repeat(63),
      "c".repeat(63),
      "d".repeat(63)
    );
    assert!(long_hostname.len() > 253);
    assert!(rule.validate_str(&long_hostname).is_err());
  }

  #[test]
  fn test_validate_hostname_with_message() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions::default())
      .with_message("Please enter a valid hostname");
    let err = rule.validate_str("!!!").unwrap_err();
    assert_eq!(err.message(), "Please enter a valid hostname");
  }

  #[test]
  fn test_validate_hostname_composed() {
    let rule = Rule::<str>::Required.and(Rule::Hostname(crate::HostnameOptions::default()));
    assert!(rule.validate_str("example.com").is_ok());
    assert!(rule.validate_str("").is_err());
    assert!(rule.validate_str("!!!").is_err());
  }

  #[test]
  fn test_validate_hostname_no_ip() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      allow_ip: false,
      ..Default::default()
    });
    assert!(rule.validate_str("example.com").is_ok());
    assert!(rule.validate_str("192.168.1.1").is_err());
  }

  #[test]
  fn test_validate_hostname_all_violations() {
    let rule = Rule::<str>::Required.and(Rule::Hostname(crate::HostnameOptions {
      allow_ip: false,
      ..Default::default()
    }));
    assert!(rule.validate_str_all("example.com").is_ok());
    let result = rule.validate_str_all("192.168.1.1");
    assert!(result.is_err());
  }

  #[test]
  fn test_hostname_rule_serialization() {
    let rule = Rule::<str>::Hostname(crate::HostnameOptions {
      allow_dns: true,
      allow_ip: false,
      allow_local: true,
      require_public_ipv4: false,
    });
    let json = serde_json::to_string(&rule).unwrap();
    let deserialized: Rule<str> = serde_json::from_str(&json).unwrap();
    assert_eq!(rule, deserialized);
  }

  #[test]
  fn test_hostname_constructor() {
    let opts = crate::HostnameOptions::default();
    let rule = Rule::<str>::hostname(opts.clone());
    assert_eq!(rule, Rule::Hostname(opts));
  }

  // ========================================================================
  // Rule::Ref tests (#143)
  // ========================================================================

  #[test]
  fn test_validate_str_ref_returns_err() {
    let rule = Rule::<str>::Ref("some_ref".into());
    let result = rule.validate_ref("test");
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert_eq!(err.violation_type(), crate::ViolationType::CustomError);
    assert!(err.message().contains("some_ref"));
  }

  #[test]
  fn test_validate_str_ref_via_validate_trait() {
    let rule = Rule::<str>::Ref("some_ref".into());
    let result: Result<(), Violation> = Validate::validate(&rule, Some("test".to_string()));
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert_eq!(err.violation_type(), crate::ViolationType::CustomError);
    assert!(err.message().contains("some_ref"));
  }

  #[test]
  fn test_validate_str_ref_inside_all() {
    let rule = Rule::<str>::All(vec![Rule::MinLength(1), Rule::Ref("some_ref".into())]);
    assert!(rule.validate_ref("test").is_err());
  }

  #[test]
  fn test_validate_str_ref_inside_any() {
    // Any: if one branch passes, the overall passes
    let rule = Rule::<str>::Any(vec![Rule::Ref("some_ref".into()), Rule::MinLength(1)]);
    assert!(rule.validate_ref("test").is_ok());

    // Any: if all branches fail, the overall fails
    let rule_all_fail = Rule::<str>::Any(vec![Rule::Ref("some_ref".into()), Rule::MinLength(100)]);
    assert!(rule_all_fail.validate_ref("test").is_err());
  }

  #[test]
  fn test_validate_str_ref_inside_not() {
    // Not(Ref) → Ref fails → Not succeeds
    let rule = Rule::<str>::Not(Box::new(Rule::Ref("some_ref".into())));
    assert!(rule.validate_ref("test").is_ok());
  }

  // ========================================================================
  // Deeply nested combinator tests (#145)
  // ========================================================================

  #[test]
  fn test_nested_depth2_all_containing_all_and_pattern() {
    let rule = Rule::<str>::All(vec![
      Rule::All(vec![Rule::MinLength(2), Rule::MaxLength(10)]),
      Rule::pattern("^[a-z]+$").unwrap(),
    ]);
    assert!(rule.validate_ref("hello").is_ok());
    assert!(rule.validate_ref("a").is_err()); // too short
    assert!(rule.validate_ref("Hello").is_err()); // pattern mismatch
    assert!(rule.validate_ref("abcdefghijk").is_err()); // too long
  }

  #[test]
  fn test_nested_depth2_when_with_combinator_then() {
    let rule = Rule::<str>::When {
      condition: Condition::IsNotEmpty,
      then_rule: Box::new(Rule::All(vec![Rule::MinLength(3), Rule::MaxLength(10)])),
      else_rule: None,
    };
    assert!(rule.validate_ref("hello").is_ok());
    assert!(rule.validate_ref("ab").is_err()); // too short
    assert!(rule.validate_ref("").is_ok()); // empty → condition false → pass
  }

  #[test]
  fn test_nested_depth2_when_with_combinator_else() {
    let rule = Rule::<str>::When {
      condition: Condition::Matches(crate::CompiledPattern::try_from("^[A-Z]").unwrap()),
      then_rule: Box::new(Rule::MinLength(5)),
      else_rule: Some(Box::new(Rule::All(vec![
        Rule::MinLength(1),
        Rule::MaxLength(3),
      ]))),
    };
    // Starts with uppercase → then: MinLength(5)
    assert!(rule.validate_ref("Hello").is_ok());
    assert!(rule.validate_ref("Hi").is_err());
    // Lowercase → else: length 1..3
    assert!(rule.validate_ref("abc").is_ok());
    assert!(rule.validate_ref("abcd").is_err());
  }

  #[test]
  fn test_nested_depth3_not_all_any() {
    // Not(All([Any([MinLength(3), MaxLength(1)]), Pattern(...)]))
    // "ab" → Any fails (len 2: MinLength(3) fail, MaxLength(1) fail) → All fails → Not passes
    // "abc" → Any passes (MinLength(3) ok) and Pattern passes → All passes → Not fails
    let rule = Rule::<str>::Not(Box::new(Rule::All(vec![
      Rule::Any(vec![Rule::MinLength(3), Rule::MaxLength(1)]),
      Rule::pattern("^[a-z]+$").unwrap(),
    ])));
    assert!(rule.validate_ref("ab").is_ok()); // inner All fails → Not passes
    assert!(rule.validate_ref("abc").is_err()); // inner All passes → Not fails
  }

  #[test]
  fn test_nested_any_with_not_and_all() {
    // Any([Not(MinLength(3)), All([MinLength(3), MaxLength(6)])])
    let rule = Rule::<str>::Any(vec![
      Rule::Not(Box::new(Rule::MinLength(3))),
      Rule::All(vec![Rule::MinLength(3), Rule::MaxLength(6)]),
    ]);
    // "ab": Not(MinLength(3)) → MinLength(3) fails → Not passes → Any passes
    assert!(rule.validate_ref("ab").is_ok());
    // "hello": Not fails (MinLength passes), All passes → Any passes
    assert!(rule.validate_ref("hello").is_ok());
    // "abcdefghij": Not fails, All fails (MaxLength) → Any fails
    assert!(rule.validate_ref("abcdefghij").is_err());
  }

  #[test]
  fn test_empty_any_passes() {
    let rule = Rule::<str>::Any(vec![]);
    assert!(rule.validate_ref("anything").is_ok());
  }

  // ---- #316: custom functions and message providers borrow the caller's bytes ----

  /// Returns a slot plus a recorder that stores the address of the `&str` it is given.
  fn addr_recorder() -> (
    std::sync::Arc<std::sync::atomic::AtomicUsize>,
    impl Fn(&str) + Send + Sync + Clone + 'static,
  ) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let slot = std::sync::Arc::new(AtomicUsize::new(0));
    let s = slot.clone();
    (slot, move |v: &str| {
      s.store(v.as_ptr() as usize, Ordering::SeqCst)
    })
  }

  #[test]
  fn custom_receives_callers_str_without_copy() {
    use std::sync::atomic::Ordering;
    let (seen, record) = addr_recorder();
    let rule = Rule::<str>::MinLength(1).and(Rule::custom(std::sync::Arc::new(move |v: &str| {
      record(v);
      Ok(())
    })));

    // `&str` entry point (the path that used to copy).
    let literal = "hello";
    assert!(rule.validate_ref(literal).is_ok());
    assert_eq!(seen.load(Ordering::SeqCst), literal.as_ptr() as usize);

    // `&String` and `Option<String>` entry points.
    let value = String::from("hello");
    assert!(rule.validate_ref(&value).is_ok());
    assert_eq!(seen.load(Ordering::SeqCst), value.as_ptr() as usize);

    let opt = Some(String::from("hello"));
    assert!(rule.validate_ref(&opt).is_ok());
    assert_eq!(
      seen.load(Ordering::SeqCst),
      opt.as_ref().unwrap().as_ptr() as usize
    );
    assert!(rule.validate(Some(String::from("hello"))).is_ok());
  }

  #[test]
  fn condition_and_message_provider_receive_callers_str_without_copy() {
    use std::sync::atomic::Ordering;
    let (cond_seen, cond_record) = addr_recorder();
    let (msg_seen, msg_record) = addr_recorder();
    let rule = Rule::<str>::MinLength(10)
      .when(Condition::Custom(std::sync::Arc::new(move |v: &str| {
        cond_record(v);
        true
      })))
      .with_message_provider(
        move |ctx| {
          msg_record(ctx.value);
          format!("bad: {}", ctx.value)
        },
        None,
      );
    let value = "short";
    let err = rule.validate_ref(value).unwrap_err();
    assert_eq!(err.message(), "bad: short");
    assert_eq!(cond_seen.load(Ordering::SeqCst), value.as_ptr() as usize);
    assert_eq!(msg_seen.load(Ordering::SeqCst), value.as_ptr() as usize);

    // Collect-all path hands the provider the same bytes.
    assert_eq!(rule.validate_str_all(value).unwrap_err().len(), 1);
    assert_eq!(msg_seen.load(Ordering::SeqCst), value.as_ptr() as usize);
  }

  #[test]
  fn custom_condition_and_message_compose_on_str() {
    let rule = Rule::<str>::custom(std::sync::Arc::new(|v: &str| {
      if v == "ok" {
        Ok(())
      } else {
        Err(Violation::new(crate::ViolationType::CustomError, "nope"))
      }
    }))
    .when(Condition::Custom(std::sync::Arc::new(|v: &str| {
      !v.is_empty()
    })))
    .with_message_provider(|ctx| format!("bad: {}", ctx.value), None);

    assert!(rule.validate_ref("ok").is_ok());
    assert!(rule.validate_ref("").is_ok());
    assert_eq!(rule.validate_ref("x").unwrap_err().message(), "bad: x");
    assert!(rule.validate_str_all("ok").is_ok());
    assert_eq!(rule.validate_str_all("x").unwrap_err().len(), 1);
  }
}
