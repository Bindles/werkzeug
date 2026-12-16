#![forbid(unsafe_code)]
#![warn(missing_docs)]
//! URL rule matching and building shaped like werkzeug's routing module.
//!
//! A [`Rule`] is a path pattern with literal segments and converter variables
//! (`<int:id>`, `<string:name>`, `<float:price>`, `<path:tail>`, `<uuid:key>`,
//! `<any(a,b):kind>`, or a bare `<name>` string variable). Rules are collected
//! in a [`Map`], which matches request paths and methods and builds URLs for
//! named endpoints.
//!
//! ```
//! use std::collections::BTreeMap;
//! use werkzeug::{Map, MatchOutcome, Rule};
//!
//! let mut map = Map::new();
//! map.add(Rule::new("/users/<int:id>").unwrap().endpoint("user"))
//!     .unwrap();
//!
//! assert_eq!(
//!     map.match_request("GET", "/users/0042"),
//!     MatchOutcome::Matched {
//!         endpoint: "user".to_string(),
//!         arguments: BTreeMap::from([("id".to_string(), "42".to_string())]),
//!     }
//! );
//! // A strict rule without the trailing slash redirects the slash form.
//! assert_eq!(
//!     map.match_request("GET", "/users/42/"),
//!     MatchOutcome::Redirect {
//!         location: "/users/42".to_string()
//!     }
//! );
//! assert_eq!(
//!     map.build("user", &BTreeMap::from([("id".to_string(), "7".to_string())]))
//!         .unwrap(),
//!     "/users/7"
//! );
//! ```
//!
//! # Behaviour
//!
//! - Paths are split on `/`; each segment is percent-decoded before matching
//!   (`+` is a literal plus sign). A query string or fragment in the path
//!   passed to [`Map::match_request`] is ignored.
//! - Literal segments match case-sensitively. Converters normalize their
//!   captured value: `<int>` returns the decimal form of an `i64`, `<float>`
//!   the canonical `f64` display of a finite number, `<uuid>` the lowercase
//!   hyphenated UUID, `<any>` the matched item.
//! - Precedence among matching rules: more literal segments first, then the
//!   converter ranks `<any>` > `<uuid>` > `<int>` > `<float>` > `<string>` >
//!   `<path>` compared in segment order, then earliest registration.
//! - When the path matches at least one rule but no rule accepts the method,
//!   the result is [`MatchOutcome::MethodNotAllowed`] with the sorted union of
//!   the allowed methods (`HEAD` is added automatically to rules that allow
//!   `GET`). If nothing matches, strict rules with the opposite trailing-slash
//!   form and an allowed method produce [`MatchOutcome::Redirect`]; otherwise
//!   the result is [`MatchOutcome::NotFound`].
//! - [`Map::build`] percent-encodes substituted values, keeping only
//!   unreserved characters (`A-Z a-z 0-9 - _ . ~`). Slashes inside a `<path>`
//!   value stay as path separators.
//!
//! # Limits and divergences from werkzeug
//!
//! - No URL host matching, WebSocket/`build_only`/`merge_slashes` options,
//!   custom converter classes, default values or request objects; this crate
//!   only covers rule parsing, matching and building.
//! - `<path>` always consumes the rest of the path and is rejected unless it
//!   is the last segment of a rule.
//! - Merge of repeated slashes is not implemented: `//` produces an empty
//!   segment and does not match ordinary rules.
//! - Methods are plain uppercase strings. No validation against standard HTTP
//!   method names is done, except that `GET` implies `HEAD` and empty method
//!   lists fall back to `GET`.
//! - Sub-locations, weighted host matching and endpoint redirects (`redirect`)
//!   are not ported.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write;

use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use thiserror::Error;

/// Characters kept verbatim when building URL path segments: everything that
/// is not an RFC 3986 unreserved character is percent-encoded.
const UNRESERVED: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~');

/// Errors from rule validation, map registration and URL building.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RoutingError {
    /// The rule text is malformed.
    #[error("invalid rule: {0}")]
    InvalidRule(String),
    /// A rule with the same endpoint name is already registered.
    #[error("duplicate endpoint: {0}")]
    DuplicateEndpoint(String),
    /// No rule has the requested endpoint name.
    #[error("unknown endpoint: {0}")]
    UnknownEndpoint(String),
    /// A variable has no value in the build arguments.
    #[error("missing argument: {0}")]
    MissingArgument(String),
    /// A build argument cannot be converted by its converter.
    #[error("invalid value {value:?} for argument {name:?}")]
    InvalidValue {
        /// Name of the rule argument that failed conversion.
        name: String,
        /// Original string value supplied by the caller.
        value: String,
    },
}

/// Result of matching a request path and method against a [`Map`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchOutcome {
    /// A rule matched; carries its endpoint name and captured arguments.
    Matched {
        /// Endpoint name of the selected rule.
        endpoint: String,
        /// Captured variables with normalized values, sorted by name.
        arguments: BTreeMap<String, String>,
    },
    /// The path matches a rule only with the opposite trailing slash.
    Redirect {
        /// Canonical path to redirect to (never includes a query string).
        location: String,
    },
    /// The path matches at least one rule, but none allows the method.
    MethodNotAllowed {
        /// Sorted, unique allowed methods across path-matching rules.
        allowed: Vec<String>,
    },
    /// No rule matched the path.
    NotFound,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Specificity {
    literals: usize,
    ranks: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Converter {
    String,
    Int,
    Float,
    Path,
    Uuid,
    Any(Vec<String>),
}

impl Converter {
    fn rank(&self) -> u8 {
        match self {
            Converter::Any(_) => 6,
            Converter::Uuid => 5,
            Converter::Int => 4,
            Converter::Float => 3,
            Converter::String => 2,
            Converter::Path => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Variable { name: String, converter: Converter },
}

/// A URL rule: a path pattern plus endpoint, methods and trailing-slash
/// strictness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    raw: String,
    segments: Vec<Segment>,
    specificity: Specificity,
    endpoint: Option<String>,
    methods: Vec<String>,
    strict_slashes: bool,
    trailing_slash: bool,
}

impl Rule {
    /// Parse a rule path such as `"/users/<int:id>"`.
    ///
    /// # Errors
    ///
    /// Returns [`RoutingError::InvalidRule`] when the rule does not start
    /// with `/`, contains an empty segment, mixes literal text with a variable
    /// in one segment, has unbalanced angle brackets, an invalid or duplicate
    /// variable name, an unknown converter, a malformed `<any(...)>` list, or
    /// a `<path>` converter that is not the last segment.
    pub fn new(rule: &str) -> Result<Rule, RoutingError> {
        let (segments, trailing_slash) = parse_rule(rule)?;
        let specificity = specificity_of(&segments);
        Ok(Rule {
            raw: rule.to_string(),
            segments,
            specificity,
            endpoint: None,
            methods: default_methods(),
            strict_slashes: true,
            trailing_slash,
        })
    }

    /// Set the endpoint name. Without it, the endpoint name is the rule text.
    pub fn endpoint(mut self, endpoint: &str) -> Rule {
        self.endpoint = Some(endpoint.to_string());
        self
    }

    /// Set the allowed HTTP methods.
    ///
    /// Names are trimmed and uppercased, duplicates are dropped and empty
    /// names are ignored. An empty list resets to the default `GET`. When
    /// `GET` is present, `HEAD` is added automatically.
    pub fn methods(mut self, methods: &[&str]) -> Rule {
        let mut normalized: Vec<String> = Vec::new();
        for method in methods {
            let upper = method.trim().to_ascii_uppercase();
            if !upper.is_empty() && !normalized.contains(&upper) {
                normalized.push(upper);
            }
        }
        if normalized.is_empty() {
            normalized = default_methods();
        } else if normalized.iter().any(|m| m == "GET") && !normalized.iter().any(|m| m == "HEAD") {
            normalized.push("HEAD".to_string());
        }
        self.methods = normalized;
        self
    }

    /// Require the rule's own trailing-slash form when `true` (the default).
    /// When `false`, both forms match directly with no redirect.
    pub fn strict_slashes(mut self, strict: bool) -> Rule {
        self.strict_slashes = strict;
        self
    }

    /// The endpoint name: the explicit name, or the rule text when unset.
    pub fn endpoint_name(&self) -> &str {
        self.endpoint.as_deref().unwrap_or(&self.raw)
    }

    /// The rule text as passed to [`Rule::new`].
    pub fn rule(&self) -> &str {
        &self.raw
    }

    fn allows(&self, method: &str) -> bool {
        self.methods.iter().any(|allowed| allowed == method)
    }
}

fn specificity_of(segments: &[Segment]) -> Specificity {
    let mut literals = 0usize;
    let mut ranks = Vec::with_capacity(segments.len());
    for segment in segments {
        match segment {
            Segment::Literal(_) => literals += 1,
            Segment::Variable { converter, .. } => ranks.push(converter.rank()),
        }
    }
    Specificity { literals, ranks }
}

fn default_methods() -> Vec<String> {
    vec!["GET".to_string(), "HEAD".to_string()]
}

fn invalid(message: impl Into<String>) -> RoutingError {
    RoutingError::InvalidRule(message.into())
}

fn parse_rule(rule: &str) -> Result<(Vec<Segment>, bool), RoutingError> {
    if !rule.starts_with('/') {
        return Err(invalid(format!("rule must start with '/': {rule:?}")));
    }
    if rule == "/" {
        return Ok((Vec::new(), false));
    }

    let trailing_slash = rule.ends_with('/');
    let core = if trailing_slash {
        &rule[..rule.len() - 1]
    } else {
        rule
    };
    let body = &core[1..];
    if body.is_empty() {
        return Err(invalid(format!("rule has no path segments: {rule:?}")));
    }

    let parts: Vec<&str> = body.split('/').collect();
    let part_count = parts.len();
    let mut segments = Vec::with_capacity(part_count);
    let mut names: Vec<String> = Vec::new();

    for (index, part) in parts.into_iter().enumerate() {
        if part.is_empty() {
            return Err(invalid(format!("rule contains an empty segment: {rule:?}")));
        }
        if part.contains('<') || part.contains('>') {
            let segment = parse_variable_segment(part, rule)?;
            if let Segment::Variable { name, converter } = &segment {
                if names.contains(name) {
                    return Err(invalid(format!(
                        "duplicate variable {name:?} in rule {rule:?}"
                    )));
                }
                if matches!(converter, Converter::Path) && index + 1 != part_count {
                    return Err(invalid(format!(
                        "<path> converter must be the last segment in rule {rule:?}"
                    )));
                }
                names.push(name.clone());
            }
            segments.push(segment);
        } else {
            segments.push(Segment::Literal(part.to_string()));
        }
    }

    Ok((segments, trailing_slash))
}

fn parse_variable_segment(part: &str, rule: &str) -> Result<Segment, RoutingError> {
    if part.len() < 2 || !part.starts_with('<') || !part.ends_with('>') {
        return Err(invalid(format!(
            "malformed variable segment {part:?} in rule {rule:?}"
        )));
    }
    let inner = &part[1..part.len() - 1];
    if inner.contains('<') || inner.contains('>') {
        return Err(invalid(format!(
            "unbalanced angle brackets in segment {part:?} of rule {rule:?}"
        )));
    }
    if inner.is_empty() {
        return Err(invalid(format!("empty variable segment in rule {rule:?}")));
    }

    let (converter_part, name) = match inner.rsplit_once(':') {
        Some((converter, name)) => (converter, name),
        None => ("string", inner),
    };
    if !is_valid_name(name) {
        return Err(invalid(format!(
            "invalid variable name {name:?} in rule {rule:?}"
        )));
    }
    let converter = parse_converter(converter_part, rule)?;
    Ok(Segment::Variable {
        name: name.to_string(),
        converter,
    })
}

fn is_valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return false;
    }
    bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

fn parse_converter(converter: &str, rule: &str) -> Result<Converter, RoutingError> {
    match converter {
        "string" => Ok(Converter::String),
        "int" => Ok(Converter::Int),
        "float" => Ok(Converter::Float),
        "path" => Ok(Converter::Path),
        "uuid" => Ok(Converter::Uuid),
        other => {
            if let Some(rest) = other
                .strip_prefix("any(")
                .and_then(|text| text.strip_suffix(')'))
            {
                if rest.is_empty() {
                    return Err(invalid(format!(
                        "<any> converter needs at least one item in rule {rule:?}"
                    )));
                }
                let mut items = Vec::new();
                for item in rest.split(',') {
                    if item.is_empty()
                        || item.contains('(')
                        || item.contains(')')
                        || item.contains('<')
                        || item.contains('>')
                    {
                        return Err(invalid(format!(
                            "invalid <any> item {item:?} in rule {rule:?}"
                        )));
                    }
                    items.push(item.to_string());
                }
                Ok(Converter::Any(items))
            } else {
                Err(invalid(format!(
                    "unknown converter {other:?} in rule {rule:?}"
                )))
            }
        }
    }
}

/// A parsed [`Map`] of rules with helpers for matching and building.
#[derive(Debug, Clone, Default)]
pub struct Map {
    rules: Vec<Rule>,
    endpoints: BTreeMap<String, usize>,
}

impl Map {
    /// Create an empty map.
    pub fn new() -> Map {
        Map {
            rules: Vec::new(),
            endpoints: BTreeMap::new(),
        }
    }

    /// Register a rule.
    ///
    /// # Errors
    ///
    /// Returns [`RoutingError::DuplicateEndpoint`] when a rule with the same
    /// endpoint name is already registered.
    pub fn add(&mut self, rule: Rule) -> Result<(), RoutingError> {
        let name = rule.endpoint_name();
        if self.endpoints.contains_key(name) {
            return Err(RoutingError::DuplicateEndpoint(name.to_string()));
        }
        let index = self.rules.len();
        self.endpoints.insert(name.to_string(), index);
        self.rules.push(rule);
        Ok(())
    }

    /// Registered rules in registration order.
    pub fn rules(&self) -> Vec<&Rule> {
        self.rules.iter().collect()
    }

    /// Match a request method and path against the registered rules.
    ///
    /// A query string or fragment in `path` is ignored. The method is
    /// uppercased before matching.
    pub fn match_request(&self, method: &str, path: &str) -> MatchOutcome {
        let method = method.to_ascii_uppercase();
        let Some((segments, trailing)) = split_request_path(path) else {
            return MatchOutcome::NotFound;
        };

        let mut best_full: Option<(&Specificity, String, BTreeMap<String, String>)> = None;
        let mut best_redirect: Option<(&Specificity, String)> = None;
        let mut any_path_match = false;
        let mut allowed: Vec<String> = Vec::new();

        for rule in &self.rules {
            let Some(arguments) = match_segments(rule, &segments) else {
                continue;
            };
            let slash_matches = !rule.strict_slashes || rule.trailing_slash == trailing;

            if slash_matches {
                any_path_match = true;
                if rule.allows(&method) {
                    let better = match &best_full {
                        Some((best, _, _)) => &rule.specificity > best,
                        None => true,
                    };
                    if better {
                        best_full = Some((
                            &rule.specificity,
                            rule.endpoint_name().to_string(),
                            arguments,
                        ));
                    }
                } else if best_full.is_none() {
                    allowed.extend(rule.methods.iter().cloned());
                }
            } else if best_full.is_none() && rule.allows(&method) {
                // Strict rule with the opposite trailing-slash form: candidate
                // for a canonical redirect, but only if nothing matches
                // directly.
                if let Some(location) = render_rule_path(rule, &arguments) {
                    let better = match &best_redirect {
                        Some((best, _)) => &rule.specificity > best,
                        None => true,
                    };
                    if better {
                        best_redirect = Some((&rule.specificity, location));
                    }
                }
            }
        }

        if let Some((_, endpoint, arguments)) = best_full {
            return MatchOutcome::Matched {
                endpoint,
                arguments,
            };
        }
        if any_path_match {
            allowed.sort();
            allowed.dedup();
            return MatchOutcome::MethodNotAllowed { allowed };
        }
        if let Some((_, location)) = best_redirect {
            return MatchOutcome::Redirect { location };
        }
        MatchOutcome::NotFound
    }

    /// Build a URL path for an endpoint from variable values.
    ///
    /// Values are validated and normalized by their converters, then
    /// percent-encoded. Extra keys in `values` are ignored.
    ///
    /// # Errors
    ///
    /// - [`RoutingError::UnknownEndpoint`] when no rule has that endpoint.
    /// - [`RoutingError::MissingArgument`] when a variable has no value.
    /// - [`RoutingError::InvalidValue`] when a value does not fit its
    ///   converter.
    pub fn build(
        &self,
        endpoint: &str,
        values: &BTreeMap<String, String>,
    ) -> Result<String, RoutingError> {
        let index = *self
            .endpoints
            .get(endpoint)
            .ok_or_else(|| RoutingError::UnknownEndpoint(endpoint.to_string()))?;
        let rule = &self.rules[index];

        if rule.segments.is_empty() {
            return Ok("/".to_string());
        }

        let mut out = String::from("/");
        for (index, segment) in rule.segments.iter().enumerate() {
            if index > 0 {
                out.push('/');
            }
            match segment {
                Segment::Literal(literal) => push_percent_encoded(&mut out, literal),
                Segment::Variable { name, converter } => {
                    let value = values
                        .get(name)
                        .ok_or_else(|| RoutingError::MissingArgument(name.clone()))?;
                    let encoded = render_value(converter, value).ok_or_else(|| {
                        RoutingError::InvalidValue {
                            name: name.clone(),
                            value: value.clone(),
                        }
                    })?;
                    out.push_str(&encoded);
                }
            }
        }
        if rule.trailing_slash {
            out.push('/');
        }
        Ok(out)
    }
}

fn split_request_path(path: &str) -> Option<(Vec<Cow<'_, str>>, bool)> {
    let end = path.find(['?', '#']).unwrap_or(path.len());
    let raw = &path[..end];
    if !raw.starts_with('/') {
        return None;
    }
    if raw == "/" {
        return Some((Vec::new(), false));
    }

    let rest = &raw[1..];
    let trailing = rest.ends_with('/');
    let core = if trailing {
        &rest[..rest.len() - 1]
    } else {
        rest
    };
    let segments = if core.is_empty() {
        vec![Cow::Borrowed("")]
    } else {
        core.split('/').map(decode_segment).collect()
    };
    Some((segments, trailing))
}

fn decode_segment(raw: &str) -> Cow<'_, str> {
    if !raw.as_bytes().contains(&b'%') {
        return Cow::Borrowed(raw);
    }
    Cow::Owned(
        percent_encoding::percent_decode_str(raw)
            .decode_utf8_lossy()
            .into_owned(),
    )
}

fn match_segments(rule: &Rule, segments: &[Cow<'_, str>]) -> Option<BTreeMap<String, String>> {
    let mut arguments = BTreeMap::new();
    let mut index = 0usize;

    for segment in &rule.segments {
        match segment {
            Segment::Literal(literal) => {
                let decoded = segments.get(index)?;
                if literal != decoded.as_ref() {
                    return None;
                }
                index += 1;
            }
            Segment::Variable {
                name,
                converter: Converter::Path,
            } => {
                // Validation guarantees <path> is the last rule segment.
                if index >= segments.len() {
                    return None;
                }
                let mut rest = String::new();
                for (offset, segment) in segments[index..].iter().enumerate() {
                    if offset > 0 {
                        rest.push('/');
                    }
                    rest.push_str(segment.as_ref());
                }
                if rest.is_empty() {
                    return None;
                }
                arguments.insert(name.clone(), rest);
                index = segments.len();
            }
            Segment::Variable { name, converter } => {
                let decoded = segments.get(index)?;
                let value = normalize_captured(converter, decoded.as_ref())?;
                arguments.insert(name.clone(), value);
                index += 1;
            }
        }
    }

    if index == segments.len() {
        Some(arguments)
    } else {
        None
    }
}

fn normalize_captured(converter: &Converter, decoded: &str) -> Option<String> {
    match converter {
        Converter::String => {
            if decoded.is_empty() || decoded.contains('/') {
                None
            } else {
                Some(decoded.to_string())
            }
        }
        Converter::Int => {
            if !is_int_literal(decoded) {
                return None;
            }
            decoded.parse::<i64>().ok().map(|value| value.to_string())
        }
        Converter::Float => {
            if !is_float_literal(decoded) {
                return None;
            }
            let value: f64 = decoded.parse().ok()?;
            if !value.is_finite() {
                return None;
            }
            if value == 0.0 {
                Some("0".to_string())
            } else {
                Some(value.to_string())
            }
        }
        Converter::Uuid => normalize_uuid(decoded),
        Converter::Any(items) => {
            if items.iter().any(|item| item == decoded) {
                Some(decoded.to_string())
            } else {
                None
            }
        }
        Converter::Path => {
            if decoded.is_empty() {
                None
            } else {
                Some(decoded.to_string())
            }
        }
    }
}

fn is_int_literal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    !body.is_empty() && body.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_float_literal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let mut parts = body.split('.');
    let Some(integer) = parts.next() else {
        return false;
    };
    if integer.is_empty() || !integer.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    match parts.next() {
        None => true,
        Some(fraction) => {
            parts.next().is_none()
                && !fraction.is_empty()
                && fraction.bytes().all(|byte| byte.is_ascii_digit())
        }
    }
}

fn normalize_uuid(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return None;
    }
    for (index, byte) in bytes.iter().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            if *byte != b'-' {
                return None;
            }
        } else if !byte.is_ascii_hexdigit() {
            return None;
        }
    }
    Some(text.to_ascii_lowercase())
}

fn encode_unreserved(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    push_percent_encoded(&mut out, value);
    out
}

fn push_percent_encoded(out: &mut String, value: &str) {
    write!(out, "{}", utf8_percent_encode(value, UNRESERVED))
        .expect("writing into a String cannot fail");
}

fn render_value(converter: &Converter, value: &str) -> Option<String> {
    match converter {
        Converter::String => {
            if value.is_empty() || value.contains('/') {
                None
            } else {
                Some(encode_unreserved(value))
            }
        }
        Converter::Path => {
            if value.is_empty() || value.starts_with('/') || value.ends_with('/') {
                return None;
            }
            let mut out = String::with_capacity(value.len());
            for (index, part) in value.split('/').enumerate() {
                if part.is_empty() {
                    return None;
                }
                if index > 0 {
                    out.push('/');
                }
                push_percent_encoded(&mut out, part);
            }
            Some(out)
        }
        Converter::Int => value.parse::<i64>().ok().map(|number| number.to_string()),
        Converter::Float => {
            let number: f64 = value.parse().ok()?;
            if !number.is_finite() {
                return None;
            }
            if number == 0.0 {
                Some("0".to_string())
            } else {
                Some(number.to_string())
            }
        }
        Converter::Uuid => normalize_uuid(value),
        Converter::Any(items) => {
            if items.iter().any(|item| item == value) {
                Some(encode_unreserved(value))
            } else {
                None
            }
        }
    }
}

fn render_rule_path(rule: &Rule, arguments: &BTreeMap<String, String>) -> Option<String> {
    if rule.segments.is_empty() {
        return Some("/".to_string());
    }
    let mut out = String::from("/");
    for (index, segment) in rule.segments.iter().enumerate() {
        if index > 0 {
            out.push('/');
        }
        match segment {
            Segment::Literal(literal) => push_percent_encoded(&mut out, literal),
            Segment::Variable { name, converter } => {
                let value = arguments.get(name)?;
                out.push_str(&render_value(converter, value)?);
            }
        }
    }
    if rule.trailing_slash {
        out.push('/');
    }
    Some(out)
}
