use std::collections::BTreeMap;

use werkzeug::{Map, MatchOutcome, RoutingError, Rule};

fn args(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn matched(endpoint: &str, pairs: &[(&str, &str)]) -> MatchOutcome {
    MatchOutcome::Matched {
        endpoint: endpoint.to_string(),
        arguments: args(pairs),
    }
}

fn map_with(rules: Vec<Rule>) -> Map {
    let mut map = Map::new();
    for rule in rules {
        map.add(rule).unwrap();
    }
    map
}

fn redirect(location: &str) -> MatchOutcome {
    MatchOutcome::Redirect {
        location: location.to_string(),
    }
}

fn not_allowed(allowed: &[&str]) -> MatchOutcome {
    MatchOutcome::MethodNotAllowed {
        allowed: allowed
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    }
}

#[test]
fn static_rules_root_and_query_strings() {
    let map = map_with(vec![
        Rule::new("/").unwrap().endpoint("root"),
        Rule::new("/about").unwrap().endpoint("about"),
        Rule::new("/about/team").unwrap().endpoint("team"),
    ]);

    assert_eq!(map.match_request("GET", "/"), matched("root", &[]));
    assert_eq!(
        map.match_request("GET", "/about?x=1&y=2"),
        matched("about", &[])
    );
    assert_eq!(
        map.match_request("GET", "/about/team#people"),
        matched("team", &[])
    );
    assert_eq!(map.match_request("GET", "/nope"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", ""), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "about"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "//about"), MatchOutcome::NotFound);
}

#[test]
fn default_endpoint_is_rule_text_and_builders_chain() {
    let plain = Rule::new("/x/<int:id>").unwrap();
    assert_eq!(plain.rule(), "/x/<int:id>");
    assert_eq!(plain.endpoint_name(), "/x/<int:id>");

    let named = Rule::new("/x/<int:id>").unwrap().endpoint("item");
    assert_eq!(named.endpoint_name(), "item");
    assert_eq!(named.rule(), "/x/<int:id>");

    assert_eq!(Rule::new("/a").unwrap(), Rule::new("/a").unwrap());
    assert_ne!(
        Rule::new("/a").unwrap(),
        Rule::new("/a").unwrap().endpoint("a")
    );
    assert_ne!(
        Rule::new("/a").unwrap(),
        Rule::new("/a").unwrap().strict_slashes(false)
    );
    assert_ne!(
        Rule::new("/a").unwrap(),
        Rule::new("/a").unwrap().methods(&["POST"])
    );
}

#[test]
fn default_string_converter() {
    let map = map_with(vec![Rule::new("/users/<name>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/users/alice"),
        matched("/users/<name>", &[("name", "alice")])
    );
    assert_eq!(
        map.match_request("GET", "/users/a%20b"),
        matched("/users/<name>", &[("name", "a b")])
    );
    // '+' is a literal plus sign in paths, not a space.
    assert_eq!(
        map.match_request("GET", "/users/a+b"),
        matched("/users/<name>", &[("name", "a+b")])
    );
    // Percent-encoded slash decodes to '/' inside the segment, which <string>
    // does not accept.
    assert_eq!(
        map.match_request("GET", "/users/a%2Fb"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/users/ol%C3%A9"),
        matched("/users/<name>", &[("name", "olé")])
    );
    // Missing segment, extra segment and empty segment do not match.
    assert_eq!(map.match_request("GET", "/users/"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/users"), MatchOutcome::NotFound);
    assert_eq!(
        map.match_request("GET", "/users/a/b"),
        MatchOutcome::NotFound
    );
}

#[test]
fn named_string_converter() {
    let map = map_with(vec![Rule::new("/posts/<string:slug>").unwrap()]);
    assert_eq!(
        map.match_request("GET", "/posts/hello-world"),
        matched("/posts/<string:slug>", &[("slug", "hello-world")])
    );
    assert_eq!(map.match_request("GET", "/posts/"), MatchOutcome::NotFound);
    assert_eq!(
        map.match_request("GET", "/posts/a/b"),
        MatchOutcome::NotFound
    );
}

#[test]
fn int_converter_normalizes_and_rejects_non_integers() {
    let map = map_with(vec![Rule::new("/users/<int:id>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/users/42"),
        matched("/users/<int:id>", &[("id", "42")])
    );
    assert_eq!(
        map.match_request("GET", "/users/-7"),
        matched("/users/<int:id>", &[("id", "-7")])
    );
    assert_eq!(
        map.match_request("GET", "/users/007"),
        matched("/users/<int:id>", &[("id", "7")])
    );
    assert_eq!(
        map.match_request("GET", "/users/-0"),
        matched("/users/<int:id>", &[("id", "0")])
    );
    assert_eq!(
        map.match_request("GET", "/users/9223372036854775807"),
        matched("/users/<int:id>", &[("id", "9223372036854775807")])
    );
    assert_eq!(
        map.match_request("GET", "/users/9223372036854775808"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/users/abc"),
        MatchOutcome::NotFound
    );
    // A leading plus sign is not part of the pinned int syntax.
    assert_eq!(
        map.match_request("GET", "/users/+5"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/users/1.5"),
        MatchOutcome::NotFound
    );
    assert_eq!(map.match_request("GET", "/users/-"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/users/"), MatchOutcome::NotFound);
}

#[test]
fn float_converter_normalizes_and_rejects_bad_shapes() {
    let map = map_with(vec![Rule::new("/price/<float:amount>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/price/1.50"),
        matched("/price/<float:amount>", &[("amount", "1.5")])
    );
    assert_eq!(
        map.match_request("GET", "/price/3"),
        matched("/price/<float:amount>", &[("amount", "3")])
    );
    assert_eq!(
        map.match_request("GET", "/price/-0.25"),
        matched("/price/<float:amount>", &[("amount", "-0.25")])
    );
    assert_eq!(
        map.match_request("GET", "/price/-0.0"),
        matched("/price/<float:amount>", &[("amount", "0")])
    );
    let huge = "9".repeat(400);
    assert_eq!(
        map.match_request("GET", &format!("/price/{huge}")),
        MatchOutcome::NotFound
    );
    for bad in ["1.2.3", ".5", "1.", "1e3", "+1.5", "-", "NaN", "inf", "abc"] {
        assert_eq!(
            map.match_request("GET", &format!("/price/{bad}")),
            MatchOutcome::NotFound,
            "should reject {bad:?}"
        );
    }
}

#[test]
fn uuid_converter_requires_canonical_form() {
    let map = map_with(vec![Rule::new("/items/<uuid:key>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/items/12345678-1234-5678-1234-567812345678"),
        matched(
            "/items/<uuid:key>",
            &[("key", "12345678-1234-5678-1234-567812345678")]
        )
    );
    assert_eq!(
        map.match_request("GET", "/items/12345678-1234-5678-1234-56781234567A"),
        matched(
            "/items/<uuid:key>",
            &[("key", "12345678-1234-5678-1234-56781234567a")]
        )
    );
    assert_eq!(
        map.match_request("GET", "/items/12345678123456781234567812345678"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/items/12345678-1234-5678-1234_567812345678"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/items/12345678-1234-5678-1234-56781234567"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/items/12345678-1234-5678-1234-56781234567g"),
        MatchOutcome::NotFound
    );
}

#[test]
fn path_converter_takes_the_rest() {
    let map = map_with(vec![Rule::new("/files/<path:p>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/files/a/b/c"),
        matched("/files/<path:p>", &[("p", "a/b/c")])
    );
    assert_eq!(
        map.match_request("GET", "/files/a"),
        matched("/files/<path:p>", &[("p", "a")])
    );
    assert_eq!(
        map.match_request("GET", "/files/a%20b/c"),
        matched("/files/<path:p>", &[("p", "a b/c")])
    );
    // A decoded slash inside one raw segment is part of the captured rest.
    assert_eq!(
        map.match_request("GET", "/files/a%2Fb"),
        matched("/files/<path:p>", &[("p", "a/b")])
    );
    assert_eq!(
        map.match_request("GET", "/files/a/b/"),
        redirect("/files/a/b")
    );
    assert_eq!(map.match_request("GET", "/files/"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/files"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/other"), MatchOutcome::NotFound);

    let trailing = map_with(vec![Rule::new("/assets/<path:p>/").unwrap()]);
    assert_eq!(
        trailing.match_request("GET", "/assets/css/app.css/"),
        matched("/assets/<path:p>/", &[("p", "css/app.css")])
    );
    assert_eq!(
        trailing.match_request("GET", "/assets/css/app.css"),
        redirect("/assets/css/app.css/")
    );
}

#[test]
fn any_converter_matches_listed_items_only() {
    let map = map_with(vec![Rule::new("/k/<any(a,b,hello-world):kind>").unwrap()]);

    for item in ["a", "b", "hello-world"] {
        assert_eq!(
            map.match_request("GET", &format!("/k/{item}")),
            matched("/k/<any(a,b,hello-world):kind>", &[("kind", item)])
        );
    }
    assert_eq!(map.match_request("GET", "/k/c"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/k/A"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/k/ab"), MatchOutcome::NotFound);
    assert_eq!(map.match_request("GET", "/k/a/b"), MatchOutcome::NotFound);

    let single = map_with(vec![Rule::new("/s/<any(only):k>").unwrap()]);
    assert_eq!(
        single.match_request("GET", "/s/only"),
        matched("/s/<any(only):k>", &[("k", "only")])
    );
    assert_eq!(
        single.match_request("GET", "/s/other"),
        MatchOutcome::NotFound
    );

    let unicode = map_with(vec![Rule::new("/c/<any(café,thé):k>").unwrap()]);
    assert_eq!(
        unicode.match_request("GET", "/c/caf%C3%A9"),
        matched("/c/<any(café,thé):k>", &[("k", "café")])
    );
}

#[test]
fn variables_can_sit_between_literals() {
    let map = map_with(vec![Rule::new("/a/<int:id>/b/<string:tail>").unwrap()]);

    assert_eq!(
        map.match_request("GET", "/a/5/b/x"),
        matched("/a/<int:id>/b/<string:tail>", &[("id", "5"), ("tail", "x")])
    );
    assert_eq!(map.match_request("GET", "/a/5/b"), MatchOutcome::NotFound);
    assert_eq!(
        map.match_request("GET", "/a/5/b/x/y"),
        MatchOutcome::NotFound
    );
    assert_eq!(map.match_request("GET", "/a/5/b/x/"), redirect("/a/5/b/x"));
}

#[test]
fn methods_default_to_get_and_head() {
    let map = map_with(vec![Rule::new("/x").unwrap()]);

    assert_eq!(map.match_request("GET", "/x"), matched("/x", &[]));
    assert_eq!(map.match_request("HEAD", "/x"), matched("/x", &[]));
    assert_eq!(map.match_request("get", "/x"), matched("/x", &[]));
    assert_eq!(
        map.match_request("POST", "/x"),
        not_allowed(&["GET", "HEAD"])
    );
    assert_eq!(
        map.match_request("post", "/x"),
        not_allowed(&["GET", "HEAD"])
    );
    // OPTIONS is not added automatically.
    assert_eq!(
        map.match_request("OPTIONS", "/x"),
        not_allowed(&["GET", "HEAD"])
    );
}

#[test]
fn custom_method_lists_are_normalized() {
    let map = map_with(vec![Rule::new("/a")
        .unwrap()
        .methods(&["post", "GET", "post", "  "])
        .endpoint("a")]);

    assert_eq!(map.match_request("GET", "/a"), matched("a", &[]));
    assert_eq!(map.match_request("HEAD", "/a"), matched("a", &[]));
    assert_eq!(map.match_request("POST", "/a"), matched("a", &[]));
    assert_eq!(
        map.match_request("DELETE", "/a"),
        not_allowed(&["GET", "HEAD", "POST"])
    );

    let post_only = map_with(vec![Rule::new("/b").unwrap().methods(&["POST"])]);
    assert_eq!(post_only.match_request("POST", "/b"), matched("/b", &[]));
    assert_eq!(post_only.match_request("GET", "/b"), not_allowed(&["POST"]));
    assert_eq!(
        post_only.match_request("HEAD", "/b"),
        not_allowed(&["POST"])
    );

    // An empty slice resets to the default GET.
    let fallback = map_with(vec![Rule::new("/c").unwrap().methods(&[])]);
    assert_eq!(fallback.match_request("GET", "/c"), matched("/c", &[]));
    assert_eq!(
        fallback.match_request("POST", "/c"),
        not_allowed(&["GET", "HEAD"])
    );

    // Duplicate methods collapse and PUT does not imply HEAD.
    let put = map_with(vec![Rule::new("/d")
        .unwrap()
        .methods(&["put", "PUT", "patch"])]);
    assert_eq!(put.match_request("PUT", "/d"), matched("/d", &[]));
    assert_eq!(put.match_request("PATCH", "/d"), matched("/d", &[]));
    assert_eq!(
        put.match_request("HEAD", "/d"),
        not_allowed(&["PATCH", "PUT"])
    );
}

#[test]
fn same_path_different_methods_and_allowed_union() {
    let map = map_with(vec![
        Rule::new("/items/<int:id>")
            .unwrap()
            .endpoint("get_item")
            .methods(&["GET"]),
        Rule::new("/items/<int:id>")
            .unwrap()
            .endpoint("update_item")
            .methods(&["PUT", "POST"]),
    ]);

    assert_eq!(
        map.match_request("GET", "/items/5"),
        matched("get_item", &[("id", "5")])
    );
    assert_eq!(
        map.match_request("HEAD", "/items/5"),
        matched("get_item", &[("id", "5")])
    );
    assert_eq!(
        map.match_request("POST", "/items/5"),
        matched("update_item", &[("id", "5")])
    );
    assert_eq!(
        map.match_request("PUT", "/items/5"),
        matched("update_item", &[("id", "5")])
    );
    assert_eq!(
        map.match_request("DELETE", "/items/5"),
        not_allowed(&["GET", "HEAD", "POST", "PUT"])
    );
}

#[test]
fn converter_specificity_order() {
    let map = map_with(vec![
        Rule::new("/x/<string:s>").unwrap().endpoint("string"),
        Rule::new("/x/<float:f>").unwrap().endpoint("float"),
        Rule::new("/x/<int:i>").unwrap().endpoint("int"),
        Rule::new("/x/<uuid:u>").unwrap().endpoint("uuid"),
        Rule::new("/x/<any(a,b):k>").unwrap().endpoint("any"),
        Rule::new("/x/<path:p>").unwrap().endpoint("path"),
    ]);

    assert_eq!(
        map.match_request("GET", "/x/123"),
        matched("int", &[("i", "123")])
    );
    assert_eq!(
        map.match_request("GET", "/x/1.5"),
        matched("float", &[("f", "1.5")])
    );
    assert_eq!(
        map.match_request("GET", "/x/a"),
        matched("any", &[("k", "a")])
    );
    assert_eq!(
        map.match_request("GET", "/x/12345678-1234-5678-1234-567812345678"),
        matched("uuid", &[("u", "12345678-1234-5678-1234-567812345678")])
    );
    assert_eq!(
        map.match_request("GET", "/x/hello"),
        matched("string", &[("s", "hello")])
    );
    assert_eq!(
        map.match_request("GET", "/x/a/b"),
        matched("path", &[("p", "a/b")])
    );

    // Registration order does not change converter precedence.
    let reversed = map_with(vec![
        Rule::new("/x/<path:p>").unwrap().endpoint("path"),
        Rule::new("/x/<any(a,b):k>").unwrap().endpoint("any"),
        Rule::new("/x/<uuid:u>").unwrap().endpoint("uuid"),
        Rule::new("/x/<int:i>").unwrap().endpoint("int"),
        Rule::new("/x/<float:f>").unwrap().endpoint("float"),
        Rule::new("/x/<string:s>").unwrap().endpoint("string"),
    ]);
    assert_eq!(
        reversed.match_request("GET", "/x/123"),
        matched("int", &[("i", "123")])
    );
    assert_eq!(
        reversed.match_request("GET", "/x/a"),
        matched("any", &[("k", "a")])
    );
    assert_eq!(
        reversed.match_request("GET", "/x/hello"),
        matched("string", &[("s", "hello")])
    );
}

#[test]
fn static_segments_beat_dynamic_and_more_literals_win() {
    let map = map_with(vec![
        Rule::new("/users/<string:name>")
            .unwrap()
            .endpoint("dynamic"),
        Rule::new("/users/me").unwrap().endpoint("static"),
    ]);

    assert_eq!(
        map.match_request("GET", "/users/me"),
        matched("static", &[])
    );
    assert_eq!(
        map.match_request("GET", "/users/alice"),
        matched("dynamic", &[("name", "alice")])
    );
    assert_eq!(
        map.match_request("GET", "/users/me/"),
        redirect("/users/me")
    );

    let nested = map_with(vec![
        Rule::new("/a/<string:x>/<string:y>")
            .unwrap()
            .endpoint("one_literal"),
        Rule::new("/a/b/<string:x>")
            .unwrap()
            .endpoint("two_literals"),
    ]);
    // Both rules match "/a/b/c"; the rule with two literal segments wins
    // over the rule with one literal segment, even though it was registered
    // later.
    assert_eq!(
        nested.match_request("GET", "/a/b/c"),
        matched("two_literals", &[("x", "c")])
    );
    let tied = map_with(vec![
        Rule::new("/a/<string:x>/c").unwrap().endpoint("first"),
        Rule::new("/a/b/<string:x>").unwrap().endpoint("second"),
    ]);
    // Same literal count and same converter rank: earliest registration wins.
    assert_eq!(
        tied.match_request("GET", "/a/b/c"),
        matched("first", &[("x", "b")])
    );
}

#[test]
fn equal_specificity_prefers_earliest_registration() {
    let map = map_with(vec![
        Rule::new("/p/<int:a>/<int:b>").unwrap().endpoint("first"),
        Rule::new("/p/<int:a>/<int:c>").unwrap().endpoint("second"),
    ]);

    assert_eq!(
        map.match_request("GET", "/p/1/2"),
        matched("first", &[("a", "1"), ("b", "2")])
    );
}

#[test]
fn strict_trailing_slashes_redirect_both_directions() {
    let map = map_with(vec![
        Rule::new("/a").unwrap().endpoint("no_slash"),
        Rule::new("/b/").unwrap().endpoint("with_slash"),
    ]);

    assert_eq!(map.match_request("GET", "/a"), matched("no_slash", &[]));
    assert_eq!(map.match_request("GET", "/a/"), redirect("/a"));
    // Query strings are ignored and never included in the redirect location.
    assert_eq!(map.match_request("GET", "/a/?x=1"), redirect("/a"));
    assert_eq!(map.match_request("GET", "/a?x=1"), matched("no_slash", &[]));
    assert_eq!(map.match_request("GET", "/b/"), matched("with_slash", &[]));
    assert_eq!(map.match_request("GET", "/b"), redirect("/b/"));
    assert_eq!(map.match_request("HEAD", "/b"), redirect("/b/"));
}

#[test]
fn strict_slashes_false_matches_both_forms_directly() {
    let map = map_with(vec![
        Rule::new("/c").unwrap().strict_slashes(false).endpoint("c"),
        Rule::new("/d/")
            .unwrap()
            .strict_slashes(false)
            .endpoint("d"),
    ]);

    assert_eq!(map.match_request("GET", "/c"), matched("c", &[]));
    assert_eq!(map.match_request("GET", "/c/"), matched("c", &[]));
    assert_eq!(
        map.match_request("POST", "/c/"),
        not_allowed(&["GET", "HEAD"])
    );
    assert_eq!(map.match_request("GET", "/d/"), matched("d", &[]));
    assert_eq!(map.match_request("GET", "/d"), matched("d", &[]));
    // A non-strict rule does not create redirect candidates for other paths.
    assert_eq!(map.match_request("GET", "/c//"), MatchOutcome::NotFound);
}

#[test]
fn redirects_normalize_and_encode_variables() {
    let int_map = map_with(vec![Rule::new("/users/<int:id>").unwrap()]);
    assert_eq!(
        int_map.match_request("GET", "/users/007/"),
        redirect("/users/7")
    );
    assert_eq!(
        int_map.match_request("GET", "/users/007"),
        matched("/users/<int:id>", &[("id", "7")])
    );

    let trailing = map_with(vec![Rule::new("/users/<int:id>/").unwrap()]);
    assert_eq!(
        trailing.match_request("GET", "/users/007"),
        redirect("/users/7/")
    );

    let string_map = map_with(vec![Rule::new("/u/<name>").unwrap()]);
    assert_eq!(
        string_map.match_request("GET", "/u/a%20b/"),
        redirect("/u/a%20b")
    );

    let uuid_map = map_with(vec![Rule::new("/items/<uuid:key>").unwrap()]);
    assert_eq!(
        uuid_map.match_request("GET", "/items/12345678-1234-5678-1234-56781234567A/"),
        redirect("/items/12345678-1234-5678-1234-56781234567a")
    );

    let unicode_map = map_with(vec![Rule::new("/café/<name>/").unwrap()]);
    assert_eq!(
        unicode_map.match_request("GET", "/caf%C3%A9/a%20b"),
        redirect("/caf%C3%A9/a%20b/")
    );
    assert_eq!(
        unicode_map.match_request("GET", "/caf%C3%A9/ol%C3%A9/"),
        matched("/café/<name>/", &[("name", "olé")])
    );
}

#[test]
fn direct_matches_win_over_redirects_and_highest_specificity_redirects() {
    let both = map_with(vec![
        Rule::new("/p").unwrap().endpoint("no_slash"),
        Rule::new("/p/").unwrap().endpoint("with_slash"),
    ]);
    // Both slash forms exist, so each request matches directly.
    assert_eq!(both.match_request("GET", "/p"), matched("no_slash", &[]));
    assert_eq!(both.match_request("GET", "/p/"), matched("with_slash", &[]));

    let candidates = map_with(vec![
        Rule::new("/r/<string:x>").unwrap().endpoint("string"),
        Rule::new("/r/<int:x>").unwrap().endpoint("int"),
    ]);
    // Both are strict slash candidates for "/r/5/"; int has higher specificity.
    assert_eq!(candidates.match_request("GET", "/r/5/"), redirect("/r/5"));
    assert_eq!(
        candidates.match_request("GET", "/r/abc/"),
        redirect("/r/abc")
    );
}

#[test]
fn path_matches_with_wrong_method_return_405_before_redirects() {
    let map = map_with(vec![Rule::new("/a").unwrap().methods(&["POST"])]);

    assert_eq!(map.match_request("GET", "/a"), not_allowed(&["POST"]));
    assert_eq!(map.match_request("PUT", "/a"), not_allowed(&["POST"]));
    // "/a/" does not match the strict rule; no rule allows GET after toggling
    // the slash, so the result is NotFound.
    assert_eq!(map.match_request("GET", "/a/"), MatchOutcome::NotFound);

    let mixed = map_with(vec![
        Rule::new("/q/").unwrap().endpoint("q_slash"),
        Rule::new("/q")
            .unwrap()
            .endpoint("q_plain")
            .methods(&["POST"]),
    ]);
    assert_eq!(mixed.match_request("GET", "/q/"), matched("q_slash", &[]));
    // "/q" matches the POST-only rule path directly: 405, not a redirect.
    assert_eq!(mixed.match_request("GET", "/q"), not_allowed(&["POST"]));
}

#[test]
fn literals_are_case_sensitive_and_percent_decoded() {
    let map = map_with(vec![
        Rule::new("/Users/<name>").unwrap().endpoint("users"),
        Rule::new("/hello world").unwrap().endpoint("space"),
        Rule::new("/a+b").unwrap().endpoint("plus"),
        Rule::new("/a b").unwrap().endpoint("decoded_plus"),
    ]);

    assert_eq!(
        map.match_request("GET", "/Users/alice"),
        matched("users", &[("name", "alice")])
    );
    assert_eq!(
        map.match_request("GET", "/users/alice"),
        MatchOutcome::NotFound
    );
    assert_eq!(
        map.match_request("GET", "/hello%20world"),
        matched("space", &[])
    );
    assert_eq!(
        map.match_request("GET", "/hello world"),
        matched("space", &[])
    );
    assert_eq!(map.match_request("GET", "/a+b"), matched("plus", &[]));
    assert_eq!(
        map.match_request("GET", "/a%20b"),
        matched("decoded_plus", &[])
    );
    // "%2B" decodes to '+', so it matches the plus literal, not the space one.
    assert_eq!(map.match_request("GET", "/a%2Bb"), matched("plus", &[]));
}

#[test]
fn invalid_utf8_percent_escapes_do_not_panic() {
    let map = map_with(vec![Rule::new("/u/<name>").unwrap()]);
    assert_eq!(
        map.match_request("GET", "/u/%FF"),
        matched("/u/<name>", &[("name", "\u{FFFD}")])
    );
    // Malformed escapes stay literal.
    assert_eq!(
        map.match_request("GET", "/u/%ZZ"),
        matched("/u/<name>", &[("name", "%ZZ")])
    );
}

#[test]
fn rule_validation_rejects_malformed_rules() {
    let invalid_rules = [
        "",
        "users",
        "users/",
        "//",
        "///",
        "//a",
        "/a//b",
        "/a/<id>/<id>",
        "/a/<id",
        "/a/id>",
        "/a/pre<id>",
        "/a/<id>suffix",
        "/a/<>",
        "/a/<int:>",
        "/a/<:id>",
        "/a/<int:1a>",
        "/a/<int:bad-name>",
        "/a/<slug:x>",
        "/a/<any(a,b)>",
        "/a/<any():x>",
        "/a/<any(a,):x>",
        "/a/<any(,a):x>",
        "/a/<any(a,,b):x>",
        "/a/<any(a,b:x>",
        "/a/<any(a)b):x>",
        "/a/<path:p>/tail",
        "/a/<path:p>/<int:x>",
        "/a/<id>tail<x>",
    ];
    for rule in invalid_rules {
        let error = Rule::new(rule).expect_err(&format!("rule {rule:?} should be invalid"));
        assert!(
            matches!(error, RoutingError::InvalidRule(_)),
            "rule {rule:?} gave {error:?}"
        );
    }
}

#[test]
fn rule_validation_accepts_valid_shapes() {
    let valid = [
        "/",
        "/a",
        "/a/",
        "/<name>",
        "/<string:a>/<int:b_2>/<uuid:c>",
        "/<any(x,y):kind>",
        "/<path:rest>",
        "/_x/<_y>",
        "/a-b_c.d~e/<float:f>",
        "/files/<path:p>/",
        "/x/<any(a:b,c):k>",
    ];
    for rule in valid {
        assert!(Rule::new(rule).is_ok(), "rule {rule:?} should be valid");
    }
}

#[test]
fn duplicate_endpoints_are_rejected_and_rules_listed_in_order() {
    let mut map = Map::new();
    map.add(Rule::new("/a").unwrap().endpoint("thing")).unwrap();
    let error = map
        .add(Rule::new("/b").unwrap().endpoint("thing"))
        .unwrap_err();
    assert_eq!(error, RoutingError::DuplicateEndpoint("thing".to_string()));
    assert_eq!(map.rules().len(), 1);

    // The default endpoint is the rule text, so identical rules collide.
    map.add(Rule::new("/b").unwrap()).unwrap();
    let error = map.add(Rule::new("/b").unwrap()).unwrap_err();
    assert_eq!(error, RoutingError::DuplicateEndpoint("/b".to_string()));

    // An explicit endpoint equal to another rule's default text collides too.
    let error = map
        .add(Rule::new("/c").unwrap().endpoint("/b"))
        .unwrap_err();
    assert_eq!(error, RoutingError::DuplicateEndpoint("/b".to_string()));
    assert_eq!(map.rules().len(), 2);

    // Failed adds leave matching unchanged.
    assert_eq!(map.match_request("GET", "/b"), matched("/b", &[]));

    let names: Vec<&str> = map.rules().iter().map(|rule| rule.rule()).collect();
    assert_eq!(names, vec!["/a", "/b"]);
    assert_eq!(map.rules()[0].endpoint_name(), "thing");

    let mut fresh = Map::new();
    fresh.add(Rule::new("/a").unwrap().endpoint("x")).unwrap();
    fresh.add(Rule::new("/b").unwrap()).unwrap();
    assert_eq!(fresh.rules()[0].endpoint_name(), "x");
    assert_eq!(fresh.rules()[1].endpoint_name(), "/b");
}

#[test]
fn build_static_and_trailing_slash_rules() {
    let map = map_with(vec![
        Rule::new("/").unwrap().endpoint("root"),
        Rule::new("/about").unwrap().endpoint("about"),
        Rule::new("/about/").unwrap().endpoint("about_slash"),
        Rule::new("/café/über").unwrap().endpoint("encoded_literal"),
    ]);

    assert_eq!(map.build("root", &args(&[])).unwrap(), "/");
    assert_eq!(map.build("about", &args(&[])).unwrap(), "/about");
    assert_eq!(map.build("about_slash", &args(&[])).unwrap(), "/about/");
    assert_eq!(
        map.build("encoded_literal", &args(&[])).unwrap(),
        "/caf%C3%A9/%C3%BCber"
    );
    assert_eq!(
        map.build("about", &args(&[("unused", "value")])).unwrap(),
        "/about"
    );
}

#[test]
fn build_validates_and_normalizes_each_converter() {
    let map = map_with(vec![
        Rule::new("/users/<int:id>").unwrap().endpoint("user"),
        Rule::new("/price/<float:amount>")
            .unwrap()
            .endpoint("price"),
        Rule::new("/items/<uuid:key>").unwrap().endpoint("item"),
        Rule::new("/k/<any(a,b,hello-world):kind>")
            .unwrap()
            .endpoint("kind"),
        Rule::new("/files/<path:p>").unwrap().endpoint("file"),
        Rule::new("/u/<name>").unwrap().endpoint("name"),
        Rule::new("/trailing/<int:id>/")
            .unwrap()
            .endpoint("trailing"),
    ]);

    assert_eq!(
        map.build("user", &args(&[("id", "007")])).unwrap(),
        "/users/7"
    );
    assert_eq!(
        map.build("user", &args(&[("id", "+5")])).unwrap(),
        "/users/5"
    );
    assert_eq!(
        map.build("user", &args(&[("id", "-0")])).unwrap(),
        "/users/0"
    );
    assert_eq!(
        map.build("user", &args(&[("id", "abc")])).unwrap_err(),
        RoutingError::InvalidValue {
            name: "id".to_string(),
            value: "abc".to_string()
        }
    );
    assert!(matches!(
        map.build("user", &args(&[("id", "99999999999999999999")])),
        Err(RoutingError::InvalidValue { .. })
    ));

    assert_eq!(
        map.build("price", &args(&[("amount", "1.50")])).unwrap(),
        "/price/1.5"
    );
    assert_eq!(
        map.build("price", &args(&[("amount", "3")])).unwrap(),
        "/price/3"
    );
    assert_eq!(
        map.build("price", &args(&[("amount", "-0.0")])).unwrap(),
        "/price/0"
    );
    for bad in ["NaN", "inf", "-inf", "abc"] {
        assert_eq!(
            map.build("price", &args(&[("amount", bad)])).unwrap_err(),
            RoutingError::InvalidValue {
                name: "amount".to_string(),
                value: bad.to_string()
            }
        );
    }

    assert_eq!(
        map.build(
            "item",
            &args(&[("key", "12345678-1234-5678-1234-56781234567A")])
        )
        .unwrap(),
        "/items/12345678-1234-5678-1234-56781234567a"
    );
    assert!(matches!(
        map.build("item", &args(&[("key", "not-a-uuid")])),
        Err(RoutingError::InvalidValue { .. })
    ));

    assert_eq!(
        map.build("kind", &args(&[("kind", "hello-world")]))
            .unwrap(),
        "/k/hello-world"
    );
    assert_eq!(
        map.build("kind", &args(&[("kind", "c")])).unwrap_err(),
        RoutingError::InvalidValue {
            name: "kind".to_string(),
            value: "c".to_string()
        }
    );

    assert_eq!(
        map.build("file", &args(&[("p", "docs/a b/c")])).unwrap(),
        "/files/docs/a%20b/c"
    );
    for bad in ["", "/a", "a/", "a//b", "/"] {
        assert_eq!(
            map.build("file", &args(&[("p", bad)])).unwrap_err(),
            RoutingError::InvalidValue {
                name: "p".to_string(),
                value: bad.to_string()
            }
        );
    }

    assert_eq!(
        map.build("trailing", &args(&[("id", "7")])).unwrap(),
        "/trailing/7/"
    );
}

#[test]
fn build_escapes_values_and_round_trips_through_matching() {
    let map = map_with(vec![
        Rule::new("/u/<name>").unwrap().endpoint("u"),
        Rule::new("/café/<name>").unwrap().endpoint("cafe"),
        Rule::new("/k/<any(hello-world,b):kind>")
            .unwrap()
            .endpoint("k"),
        Rule::new("/files/<path:p>").unwrap().endpoint("f"),
    ]);

    assert_eq!(
        map.build("u", &args(&[("name", "a b")])).unwrap(),
        "/u/a%20b"
    );
    assert_eq!(
        map.build("u", &args(&[("name", "100%")])).unwrap(),
        "/u/100%25"
    );
    assert_eq!(
        map.build("u", &args(&[("name", "a+b")])).unwrap(),
        "/u/a%2Bb"
    );
    assert_eq!(
        map.build("u", &args(&[("name", "café")])).unwrap(),
        "/u/caf%C3%A9"
    );
    assert_eq!(
        map.build("u", &args(&[("name", "Az09-_.~")])).unwrap(),
        "/u/Az09-_.~"
    );
    // Values are raw, not pre-encoded: a literal percent is escaped too.
    assert_eq!(
        map.build("u", &args(&[("name", "a%2Fb")])).unwrap(),
        "/u/a%252Fb"
    );
    for bad in ["", "a/b"] {
        assert!(matches!(
            map.build("u", &args(&[("name", bad)])),
            Err(RoutingError::InvalidValue { .. })
        ));
    }

    // Round trips: every built URL matches the rule with the original value.
    let cases = [
        ("u", "name", "a b"),
        ("u", "name", "100%"),
        ("u", "name", "a+b"),
        ("u", "name", "café"),
        ("cafe", "name", "olé"),
        ("k", "kind", "hello-world"),
        ("f", "p", "docs/a b/c++"),
    ];
    for (endpoint, key, value) in cases {
        let built = map.build(endpoint, &args(&[(key, value)])).unwrap();
        assert_eq!(
            map.match_request("GET", &built),
            matched(endpoint, &[(key, value)]),
            "round trip for {endpoint} {value:?} via {built}"
        );
    }
    // Literal segments are percent-encoded by build and decoded by match.
    assert_eq!(
        map.build("cafe", &args(&[("name", "olé")])).unwrap(),
        "/caf%C3%A9/ol%C3%A9"
    );
}

#[test]
fn build_errors_for_unknown_endpoint_and_missing_arguments() {
    let map = map_with(vec![Rule::new("/users/<int:id>/<string:tab>")
        .unwrap()
        .endpoint("user")]);

    assert_eq!(
        map.build("nope", &args(&[])).unwrap_err(),
        RoutingError::UnknownEndpoint("nope".to_string())
    );
    assert_eq!(
        map.build("user", &args(&[])).unwrap_err(),
        RoutingError::MissingArgument("id".to_string())
    );
    assert_eq!(
        map.build("user", &args(&[("id", "5")])).unwrap_err(),
        RoutingError::MissingArgument("tab".to_string())
    );
    assert_eq!(
        map.build("user", &args(&[("id", "5"), ("tab", "posts")]))
            .unwrap(),
        "/users/5/posts"
    );
    // Extra values are ignored.
    assert_eq!(
        map.build(
            "user",
            &args(&[("id", "5"), ("tab", "posts"), ("extra", "ignored")])
        )
        .unwrap(),
        "/users/5/posts"
    );
    // The first failing variable in segment order is reported.
    assert_eq!(
        map.build("user", &args(&[("id", "bad"), ("tab", "posts")]))
            .unwrap_err(),
        RoutingError::InvalidValue {
            name: "id".to_string(),
            value: "bad".to_string()
        }
    );
}

#[test]
fn error_display_and_trait_impls() {
    fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
    assert_error::<RoutingError>();

    assert_eq!(
        RoutingError::InvalidRule("bad".to_string()).to_string(),
        "invalid rule: bad"
    );
    assert_eq!(
        RoutingError::DuplicateEndpoint("/a".to_string()).to_string(),
        "duplicate endpoint: /a"
    );
    assert_eq!(
        RoutingError::UnknownEndpoint("x".to_string()).to_string(),
        "unknown endpoint: x"
    );
    assert_eq!(
        RoutingError::MissingArgument("id".to_string()).to_string(),
        "missing argument: id"
    );
    assert_eq!(
        RoutingError::InvalidValue {
            name: "id".to_string(),
            value: "abc".to_string()
        }
        .to_string(),
        "invalid value \"abc\" for argument \"id\""
    );
    let map = Map::default();
    assert_eq!(map.match_request("GET", "/"), MatchOutcome::NotFound);
    assert!(map.rules().is_empty());
}

#[test]
fn many_rules_still_pick_the_right_one() {
    let mut map = Map::new();
    for index in 0..25 {
        let rule = Rule::new(&format!("/r{index}/<int:id>"))
            .unwrap()
            .endpoint(&format!("r{index}"));
        map.add(rule).unwrap();
    }
    for index in 0..25 {
        assert_eq!(
            map.match_request("GET", &format!("/r{index}/42")),
            matched(&format!("r{index}"), &[("id", "42")])
        );
    }
    assert_eq!(map.match_request("GET", "/r25/42"), MatchOutcome::NotFound);
    assert_eq!(
        map.match_request("DELETE", "/r7/42"),
        not_allowed(&["GET", "HEAD"])
    );
}

#[test]
fn precomputed_specificity_and_indexed_endpoints_preserve_behaviour() {
    let map = map_with(vec![
        Rule::new("/users/<int:id>").unwrap().endpoint("int"),
        Rule::new("/users/<name>").unwrap().endpoint("string"),
        Rule::new("/users/me").unwrap().endpoint("literal"),
        Rule::new("/files/<path:rest>").unwrap().endpoint("files"),
    ]);
    assert_eq!(
        map.match_request("GET", "/users/me"),
        matched("literal", &[])
    );
    assert_eq!(
        map.match_request("GET", "/users/42"),
        matched("int", &[("id", "42")])
    );
    assert_eq!(
        map.match_request("GET", "/users/alice"),
        matched("string", &[("name", "alice")])
    );
    assert_eq!(
        map.match_request("GET", "/files/a/b%20c"),
        matched("files", &[("rest", "a/b c")])
    );
    assert_eq!(
        map.match_request("GET", "/users/me/"),
        redirect("/users/me")
    );
    assert_eq!(
        map.match_request("DELETE", "/users/me"),
        not_allowed(&["GET", "HEAD"])
    );
    let mut duplicate = Map::new();
    duplicate.add(Rule::new("/a").unwrap()).unwrap();
    assert_eq!(
        duplicate
            .add(Rule::new("/b").unwrap().endpoint("/a"))
            .unwrap_err(),
        RoutingError::DuplicateEndpoint("/a".to_string())
    );
    assert_eq!(map.build("literal", &args(&[])).unwrap(), "/users/me");
    assert_eq!(
        map.build("int", &args(&[("id", "007")])).unwrap(),
        "/users/7"
    );
}

#[test]
fn borrowed_and_encoded_segments_match_and_build_unchanged() {
    let map = map_with(vec![
        Rule::new("/u/<name>/<uuid:key>").unwrap().endpoint("u"),
        Rule::new("/docs/<path:file>").unwrap().endpoint("docs"),
    ]);
    assert_eq!(
        map.match_request(
            "GET",
            "/u/ol%C3%A9/550E8400-E29B-41D4-A716-446655440000?x=1"
        ),
        matched(
            "u",
            &[
                ("name", "olé"),
                ("key", "550e8400-e29b-41d4-a716-446655440000"),
            ]
        )
    );
    assert_eq!(
        map.build(
            "u",
            &args(&[
                ("name", "a b"),
                ("key", "550E8400-E29B-41D4-A716-446655440000"),
            ])
        )
        .unwrap(),
        "/u/a%20b/550e8400-e29b-41d4-a716-446655440000"
    );
    assert_eq!(
        map.match_request("GET", "/docs/a/b%2Fc"),
        matched("docs", &[("file", "a/b/c")])
    );
    assert_eq!(
        map.build("docs", &args(&[("file", "a/b c")])).unwrap(),
        "/docs/a/b%20c"
    );
    assert_eq!(
        map.build("docs", &args(&[("file", "a//b")])).unwrap_err(),
        RoutingError::InvalidValue {
            name: "file".to_string(),
            value: "a//b".to_string()
        }
    );
}

#[test]
fn unicode_literals_and_raw_spaces_redirect_with_percent_encoding() {
    let map = map_with(vec![
        Rule::new("/café/<name>/").unwrap().endpoint("cafe"),
        Rule::new("/files/<path:p>/").unwrap().endpoint("files"),
    ]);

    assert_eq!(
        map.match_request("GET", "/caf%C3%A9/a%20b"),
        redirect("/caf%C3%A9/a%20b/")
    );
    assert_eq!(
        map.match_request("GET", "/caf%C3%A9/a%20b/"),
        matched("cafe", &[("name", "a b")])
    );
    // Literal segments are percent-encoded in redirect locations too.
    assert_eq!(
        map.match_request("GET", "/files/a%20b/c"),
        redirect("/files/a%20b/c/")
    );
    assert_eq!(
        map.match_request("GET", "/files/a b/c/"),
        matched("files", &[("p", "a b/c")])
    );
}
