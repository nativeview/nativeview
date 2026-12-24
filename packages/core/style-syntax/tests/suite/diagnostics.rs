use nativeview_style_syntax::{parse_classes, parse_css_theme, ByteSpan};

#[test]
fn levenshtein_suggestions_for_typos() {
    let err = parse_classes("flex item-center").unwrap_err();
    assert_eq!(err.span, ByteSpan::new(5, 16));
    assert_eq!(
        err.suggestion.as_deref(),
        Some("Did you mean 'items-center'?")
    );

    let err = parse_classes("hovre:bg-primary").unwrap_err();
    assert_eq!(err.span, ByteSpan::new(0, 5));
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'hover'?"));

    let err = parse_classes("bg-primry/80").unwrap_err();
    assert_eq!(
        err.suggestion.as_deref(),
        Some("Did you mean 'bg-primary/80'?")
    );

    let err = parse_classes("drak:text-white").unwrap_err();
    assert_eq!(err.span, ByteSpan::new(0, 4));
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'dark'?"));

    let err = parse_classes("flex-cl").unwrap_err();
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'flex-col'?"));

    let err = parse_classes("text-centr").unwrap_err();
    assert_eq!(
        err.suggestion.as_deref(),
        Some("Did you mean 'text-center'?")
    );

    let err = parse_classes("p-saf").unwrap_err();
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'p-safe'?"));

    // Multi-byte UTF-8 whitespace preserves exact UTF-8 byte spans
    let utf8_src = "flex\u{3000}item-center";
    let err = parse_classes(utf8_src).unwrap_err();
    assert_eq!(err.span.slice(utf8_src), "item-center");
    assert_eq!(
        err.suggestion.as_deref(),
        Some("Did you mean 'items-center'?")
    );

    // Keyframe animation preset typos
    for (typo, want) in [
        ("animate-spn", "animate-spin"),
        ("animte-pulse", "animate-pulse"),
        ("animate-bounse", "animate-bounce"),
        ("animate-pong", "animate-ping"),
        ("animate-nnoe", "animate-none"),
    ] {
        let err = parse_classes(typo).unwrap_err();
        assert_eq!(
            err.suggestion.as_deref(),
            Some(format!("Did you mean '{want}'?").as_str()),
            "`{typo}`"
        );
    }
    let err = parse_classes("hover:animate-spn").unwrap_err();
    assert_eq!(err.span, ByteSpan::new(6, 17));
    assert_eq!(err.suggestion.as_deref(), Some("Did you mean 'animate-spin'?"));

    // Completely unrelated garbage yields None (no bogus suggestion)
    let err = parse_classes("zzzzqqqqxxxx").unwrap_err();
    assert_eq!(err.suggestion, None);

    // S8 utilities are present in Levenshtein suggestion table
    for (typo, want) in [
        ("bg-conik", "bg-conic"),
        ("decoraton-wavy", "decoration-wavy"),
        ("skwe-x-6", "skew-x-6"),
    ] {
        let err = parse_classes(typo).unwrap_err();
        assert_eq!(
            err.suggestion.as_deref(),
            Some(format!("Did you mean '{want}'?").as_str()),
            "`{typo}` -> {err:?}"
        );
    }

    // Skew diagnostic reports "invalid skew", never "invalid rotation"
    let skew_err = parse_classes("skew-x-foo").unwrap_err();
    assert!(
        skew_err.message.contains("invalid skew"),
        "expected 'invalid skew', got: {}",
        skew_err.message
    );
    let skew_y_err = parse_classes("skew-y-foo").unwrap_err();
    assert!(
        skew_y_err.message.contains("invalid skew"),
        "expected 'invalid skew', got: {}",
        skew_y_err.message
    );

    // Unsupported bg-conic interpolation modifiers fail loudly instead of silently discarding
    for bad in ["bg-conic/increasing", "bg-conic-90/in-oklch", "bg-conic/longer"] {
        let err = parse_classes(bad).unwrap_err();
        assert!(
            err.message.contains("conic gradient interpolation modifier"),
            "`{bad}` -> {err:?}"
        );
    }

    // CSS Values 4 `at` 1- and 2-value positions in either axis order + off-box percentages
    for valid in [
        "bg-conic-[at_top,#f00,#00f]",
        "bg-conic-[at_top_left,#f00,#00f]",
        "bg-conic-[at_bottom_right,#f00,#00f]",
        "bg-conic-[at_25%_top,#f00,#00f]",
        "bg-conic-[at_-25%_125%,#f00,#00f]",
    ] {
        assert!(parse_classes(valid).is_ok(), "expected `{valid}` to parse cleanly");
    }
}

#[test]
fn malformed_tokens_and_edge_cases_report_clean_errors() {
    let invalid_inputs = [
        ":bg-primary",
        "hover:",
        "hover::flex",
        "w-[280px",
        "w-280px]",
        "bg-(--sidebar",
        "bg---sidebar)",
        "bg-primary/",
        "bg-primary/105",
        "bg-primary/[1.5]",
        "bg-[#12345]",
        "bg-[oklch(0.5)]",
        "bg-()",
        "bg-[]",
        "opacity-150",
        "opacity-[1.5]",
        "aspect-[0/4]",
        "grid-cols-0",
        "col-start-0",
        "min-[abc]:flex",
        "@md/:flex",
        "@[badpx]/card:flex",
        "group/:flex",
        "@container/",
        "font-[0]",
        "font-[1200]",
        "duration-[abc]",
    ];

    for bad in invalid_inputs {
        let res = parse_classes(bad);
        assert!(
            res.is_err(),
            "expected `{bad}` to return Err, but got {res:?}"
        );
    }
}

#[test]
fn fuzz_stress_never_panics_on_arbitrary_inputs() {
    // Deterministic pseudo-random adversarial corpus covering brackets, colons, quotes, UTF-8,
    // comments, slashes, deep nesting, and empty fragments.
    let fragments = [
        "", " ", "\t\n\r", ":", "::", "[]", "()", "{}", "/", "@", "-", "--", "#", "/*", "*/",
        "hover:", "dark:md:", "bg-[", "text-(", "oklch(", "color-mix(", "light-dark(",
        "var(--", "@theme", ":root", ".dark", "[data-theme=\"x\"]", "🔥", "　", "a:b:c:d:",
        "[[[[[[[[", "))))))))", "bg-[#fff]/50", "w-1/0", "p-safe", "1234567890",
    ];

    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next_u64 = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    for _ in 0..400 {
        let count = (next_u64() % 6) as usize + 1;
        let mut s = String::new();
        for i in 0..count {
            if i > 0 && (next_u64() & 1) == 0 {
                s.push(' ');
            }
            let idx = (next_u64() as usize) % fragments.len();
            s.push_str(fragments[idx]);
        }
        let _ = parse_classes(&s);
        let _ = parse_css_theme(&s);
    }
}
