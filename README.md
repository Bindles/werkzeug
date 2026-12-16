# werkzeug

[![CI](https://github.com/Bindles/werkzeug/actions/workflows/ci.yml/badge.svg)](https://github.com/Bindles/werkzeug/actions/workflows/ci.yml)

URL rule matching and building with converters, methods and trailing-slash
redirects, shaped like werkzeug's routing module.

**Ports:** werkzeug.routing (PyPI: `Werkzeug`)

Part of [#rustports](https://github.com/Bindles/bindles#rust-ports-rustports).

Online: [GitHub][port-repo] · [Docs][port-docs] ·
[How and why][port-blog] · [Map][port-map].

[port-repo]: https://github.com/Bindles/werkzeug
[port-docs]: https://bindles-rust-ports-7k5h3q.freebuff.site/docs/werkzeug
[port-blog]: https://bindles-rust-ports-7k5h3q.freebuff.site/blog/werkzeug-how-and-why
[port-map]: https://github.com/Bindles/bindles#rust-ports-rustports

## Install

Not on crates.io yet. Use a git dependency:

```toml
[dependencies]
werkzeug = { git = "https://github.com/Bindles/werkzeug" }
```

Dependencies: `thiserror`, `percent-encoding` (`form_urlencoded` is frozen in
the workspace manifest and unused at present).

## Quick start

```rust
use std::collections::BTreeMap;
use werkzeug::{Map, MatchOutcome, Rule};

fn main() {
    let mut map = Map::new();
    map.add(
        Rule::new("/users/<int:id>")
            .unwrap()
            .endpoint("user")
            .methods(&["GET"]),
    )
    .unwrap();
    map.add(Rule::new("/files/<path:tail>").unwrap().endpoint("file"))
        .unwrap();

    let outcome = map.match_request("GET", "/users/0042");
    assert_eq!(
        outcome,
        MatchOutcome::Matched {
            endpoint: "user".to_string(),
            arguments: BTreeMap::from([("id".to_string(), "42".to_string())]),
        }
    );

    // Strict rules redirect the opposite trailing-slash form.
    assert_eq!(
        map.match_request("GET", "/users/42/"),
        MatchOutcome::Redirect {
            location: "/users/42".to_string()
        }
    );

    // A known path with the wrong method lists the allowed methods.
    assert_eq!(
        map.match_request("POST", "/users/42"),
        MatchOutcome::MethodNotAllowed {
            allowed: vec!["GET".to_string(), "HEAD".to_string()],
        }
    );

    assert_eq!(map.match_request("GET", "/missing"), MatchOutcome::NotFound);

    let url = map
        .build(
            "user",
            &BTreeMap::from([("id".to_string(), "7".to_string())]),
        )
        .unwrap();
    assert_eq!(url, "/users/7");

    let file = map
        .build(
            "file",
            &BTreeMap::from([("tail".to_string(), "docs/a b.txt".to_string())]),
        )
        .unwrap();
    assert_eq!(file, "/files/docs/a%20b.txt");
}
```

## API

| Item | Description |
|---|---|
| `RoutingError` | `InvalidRule(String)`, `DuplicateEndpoint(String)`, `UnknownEndpoint(String)`, `MissingArgument(String)`, `InvalidValue { name, value }` (`thiserror`). |
| `Rule::new(&str)` | Parse a rule path; returns `Result<Rule, RoutingError>`. |
| `.endpoint(&str)` | Set the endpoint name (default: the rule text). |
| `.methods(&[&str])` | Set allowed methods: trimmed, uppercased, deduplicated; empty list resets to `GET`; `GET` adds `HEAD`. |
| `.strict_slashes(bool)` | Require the rule's own trailing-slash form (default `true`). |
| `Rule::endpoint_name()` / `Rule::rule()` | Endpoint name and original rule text. |
| `MatchOutcome` | `Matched { endpoint, arguments }`, `Redirect { location }`, `MethodNotAllowed { allowed }`, `NotFound`. |
| `Map::new()` | Empty map (also `Default`). |
| `Map::add(Rule)` | Register a rule; duplicate endpoint names give `DuplicateEndpoint`. |
| `Map::match_request(method, path)` | Match a request and return a `MatchOutcome`. |
| `Map::build(endpoint, &BTreeMap<String, String>)` | Build a URL path for an endpoint. |
| `Map::rules()` | Registered rules in registration order. |

## Rule syntax

A rule must start with `/`. With the leading slash removed, the path is split
on `/`; each part is either literal text or one converter variable. A single
trailing slash is allowed; any other empty segment (`//`, `/a//b`, `//a`) is
invalid.

| Converter | Matches | Captured value |
|---|---|---|
| `<name>` or `<string:name>` | One non-empty segment without `/` | The decoded segment |
| `<int:name>` | `-?\d+` that fits in `i64` | Canonical decimal: `007` → `7`, `-0` → `0` |
| `<float:name>` | `-?\d+(\.\d+)?` that parses to a finite `f64` | Canonical `f64` display: `1.50` → `1.5`, `-0.0` → `0` |
| `<uuid:name>` | Canonical `8-4-4-4-12` hex UUID, any case | Lowercase hyphenated UUID |
| `<any(a,b,...):name>` | Exactly one listed item (case-sensitive) | The matched item |
| `<path:name>` | The rest of the path (one or more characters, may include `/`) | The remaining segments joined by `/` |

Variable names must match `[A-Za-z_][A-Za-z0-9_]*` and be unique in a rule.
`<path>` must be the last segment. Malformed rules return
`RoutingError::InvalidRule`: missing leading `/`, empty segments, mixed
literal and variable text in one segment, unbalanced `<`/`>`, invalid or
duplicate names, unknown converters, and `<any>` lists with zero items or an
empty item.

## Behaviour

- **Decoding.** `match_request` ignores a query string or fragment in `path`
  (`?` or `#` and everything after it). It splits the path on `/` and
  percent-decodes each segment; `+` stays a literal plus sign. Invalid UTF-8
  percent escapes decode lossily (`%FF` becomes U+FFFD); malformed escapes
  such as `%ZZ` stay literal. A path without a leading `/` is `NotFound`.
- **Precedence.** Among rules that match the path and method, the winner is
  chosen by: (1) the number of literal segments (more wins, so static beats
  dynamic), (2) the converter ranks in segment order — `<any>` > `<uuid>` >
  `<int>` > `<float>` > `<string>` > `<path>`, compared rank by rank at the
  first difference — then (3) earliest registration.
- **Methods.** Methods are compared after uppercasing the request method.
  Rules default to `GET` and always include `HEAD` when `GET` is allowed; no
  other method is added. If the path matches at least one rule in its exact
  slash form but no rule allows the method, the result is
  `MethodNotAllowed { allowed }` with the sorted union of the matching rules'
  methods.
- **Trailing slashes.** A strict rule (`strict_slashes(true)`, the default)
  matches only its own form. If no rule matches the path and method directly
  and no path-only match exists, a strict rule with the opposite trailing
  slash whose methods allow the request method yields `Redirect { location }`.
  The location is rebuilt from the winning rule with normalized, percent-
  encoded literal segments and arguments and never includes a query string. With
  `strict_slashes(false)`, both slash forms match directly with no redirect.
  The root rule `/` has only one form.
- **Building.** `build` validates and normalizes every value, then
  percent-encodes it with the unreserved set `A-Z a-z 0-9 - _ . ~` kept:
  space → `%20`, `%` → `%25`, `+` → `%2B`, `/` → `%2F`, UTF-8 bytes as
  uppercase `%XX`. Literal segments are encoded the same way. A `<path>` value
  is split on `/`; each piece is encoded and the slashes stay as separators
  (`docs/a b/c` → `docs/a%20b/c`). Values that are empty, contain an empty
  path piece, or fail their converter give `InvalidValue`; missing values give
  `MissingArgument`; an unknown endpoint gives `UnknownEndpoint`. Extra keys
  are ignored.
- **Round trips.** For any valid value, the URL built by `build` matches the
  same endpoint with the normalized value, except that `<path>` captures the
  joined decoded pieces (`/` separators) and `<any>` items must match
  exactly.

## Divergences and limits

- No host matching, subdomains, `build_only`, `merge_slashes`,
  `redirect_defaults`, custom converter classes, websocket rules or request
  objects; only rule parsing, matching and building.
- `<path>` must be the last segment of a rule and always consumes the rest of
  the path. It cannot match an empty tail.
- Non-strict rules (`strict_slashes(false)`) are never chosen as redirect
  candidates; they simply match both forms.
- A strict rule with the opposite trailing slash only produces a redirect if
  it also allows the request method. For example, with a single strict `POST`
  rule `/a`, `GET /a` is `MethodNotAllowed { allowed: ["POST"] }` while
  `GET /a/` is `NotFound`.
- `<int>` does not accept a leading `+`; `<float>` accepts only plain decimal
  digits with an optional fraction (no exponent, `NaN` or infinity). `build`
  accepts anything Rust's `i64`/`f64` parser accepts (so `+5`, `1e3`) and
  normalizes it.
- Repeated slashes are not merged; `//` produces an empty segment and does not
  match ordinary rules.
- No gzip-like request path normalization, percent-encoding of rule literals
  is only applied by `build` and redirect locations, not by `Rule::new`.
- Methods are arbitrary uppercase strings; no validation against HTTP method
  tokens is done.

## Tests

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

The suite covers static and dynamic matching, every converter and its
normalization and rejection cases, method handling (`GET`/`HEAD`, custom
lists, `405` unions), precedence and tie-breaking, strict-slash redirects in
both directions, non-strict rules, percent-decoding and encoding, Unicode
literal and raw-space redirect encoding, rule validation errors, duplicate
endpoints, every `build` error, escaping and round trips, and doctests.

## License

MIT. See [LICENSE](LICENSE).
