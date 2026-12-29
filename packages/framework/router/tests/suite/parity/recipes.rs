use std::borrow::Cow;

use nativeview_router::prelude::*;

define_routes! {
    pub enum Article {
        #[route("/posts/:article")]
        Post { article: SlugId },
    }
}

#[test]
fn old_links_resolve_by_id_and_redirect_only_once() {
    let title = "  CAFÉ / 東京 💫 launch-2 ";
    let canonical = SlugId::new(title, 42);
    assert_eq!(canonical.to_string(), "café-東京-launch-2-42");
    let Article::Post { article } = Article::parse_uri("/posts/old-name-042").unwrap();
    assert_eq!(article.id(), 42);
    assert_eq!(article.redirect(title), Some(canonical.clone()));
    assert_eq!(canonical.redirect(title), None);
    let route = Article::Post { article: canonical };
    assert_eq!(
        route.to_path(),
        "/posts/caf%C3%A9-%E6%9D%B1%E4%BA%AC-launch-2-42"
    );
    assert_eq!(Article::parse_uri(&route.to_path()), Some(route));
    assert_eq!(SlugId::new("...", 0).to_string(), "0");
    assert!(matches!(slugify("already-slugged"), Cow::Borrowed(_)));
    for bad in [
        "",
        ".",
        "..",
        "-4",
        "a-",
        "a-+1",
        "a/b-1",
        "a-18446744073709551616",
    ] {
        assert!(bad.parse::<SlugId>().is_err(), "{bad}");
    }
}

#[test]
fn canonical_paths_keep_segment_boundaries_and_sort_decoded_pairs() {
    assert_eq!(
        canonical_path(["café", "a/b", "%2F", "?#"]).as_deref(),
        Some("/caf%C3%A9/a%2Fb/%252F/%3F%23")
    );
    assert_eq!(
        canonical_path(std::iter::empty::<&str>()).as_deref(),
        Some("/")
    );
    for segment in ["", ".", ".."] {
        assert!(canonical_path(["safe", segment]).is_none());
    }
    let input = "/%7e/caf%c3%a9/a%2fb/?z=+&tag=z&tag=a&tag=a&%61#Read me";
    let canonical = "/~/caf%C3%A9/a%2Fb?a=&tag=a&tag=a&tag=z&z=%2B#Read%20me";
    assert_eq!(canonical_uri(input).as_deref(), Ok(canonical));
    assert_eq!(canonical_uri(canonical).as_deref(), Ok(canonical));
    for bad in [
        "", "//", "relative", "/a//b", "/.", "/%2E.", "/%FF", "/x?bad=%", "/#%g0",
    ] {
        assert!(canonical_uri(bad).is_err(), "{bad}");
    }
    let query = QueryParams::parse("b=2&b=1&a=b%20c").unwrap();
    assert_eq!(query.canonical_query(), "a=b%20c&b=1&b=2");
    assert_eq!(query.get("b"), Some("2"));
}

#[test]
fn query_delimiters_are_removed_once_and_escaped_data_survives_round_trips() {
    assert_eq!(
        canonical_uri("/??x=%23&k=a=b#").as_deref(),
        Ok("/?%3Fx=%23&k=a%3Db#")
    );
    assert_eq!(
        canonical_uri("/a%2fb/%252e?z=1&&=x").as_deref(),
        Ok("/a%2Fb/%252e?=x&z=1")
    );
    assert_eq!(canonical_uri("/#").as_deref(), Ok("/#"));
    assert_eq!(canonical_uri("/%2E%2e/foo").ok(), None);
}

#[test]
fn slug_marks_stay_attached_and_route_identity_ignores_decimal_padding() {
    use std::collections::{BTreeSet, HashSet};
    for word in ["re\u{301}sume\u{301}", "हिन्दी", "a\u{20dd}b", "কি", "بِسْمِ"]
    {
        assert_eq!(slugify(word), word);
        assert_eq!(slugify(&format!("...{word} !")), word);
    }
    for slug in ["--42", "foo--42", "   -42", "a--b-2", "-a-2", "-42"] {
        assert!(slug.parse::<SlugId>().is_err(), "{slug}");
    }
    let old = "café-0042".parse::<SlugId>().unwrap();
    let canonical = SlugId::new("Café", 42);
    assert_eq!(old.redirect("Café"), Some(canonical.clone()));
    assert_eq!(HashSet::from([old.clone(), canonical.clone()]).len(), 1);
    assert_eq!(BTreeSet::from([old.clone(), canonical]).len(), 1);
    let route = Article::Post { article: old };
    assert_eq!(Article::parse_uri(&route.to_path()), Some(route));
}

#[test]
fn canonical_recipes_reject_controls_and_encoded_nul_in_every_component() {
    for b in (0u8..=31).chain([127]) {
        let c = char::from(b);
        assert!(canonical_path([format!("x{c}z")]).is_none());
        for uri in [format!("/a{c}"), format!("/?x={c}"), format!("/#{c}")] {
            assert!(canonical_uri(&uri).is_err());
        }
    }
    for uri in ["/%00", "/?a=%00", "/?%00=1", "/#%00"] {
        assert!(canonical_uri(uri).is_err(), "{uri}");
    }
    assert_eq!(canonical_uri("/%2500").as_deref(), Ok("/%2500"));
}

#[test]
fn decimal_spelling_is_reported_separately_from_route_identity() {
    assert!(!"resume-00042".parse::<SlugId>().unwrap().is_canonical());
    assert!("resume-42".parse::<SlugId>().unwrap().is_canonical());
    assert!(!"Title-42".parse::<SlugId>().unwrap().is_canonical());
    assert!(matches!(slugify(&" ".repeat(8192)), Cow::Owned(s) if s.capacity() <= 256));
}
