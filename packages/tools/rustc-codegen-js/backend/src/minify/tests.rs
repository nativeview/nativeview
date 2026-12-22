use super::*;

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| nth_name(LOCAL_FIRST, REST, i)).collect()
}

#[test]
fn the_alphabet_is_little_endian_and_shortest_first() {
    let generated = names(60);
    assert_eq!(generated[0], "a");
    assert_eq!(generated[25], "z");
    assert_eq!(generated[26], "A");
    assert_eq!(generated[51], "Z");
    assert_eq!(generated[52], "_");
    // 53 single character names, then the two character ones, last character fastest.
    assert_eq!(generated[53], "aa");
    assert_eq!(generated[54], "ab");
    assert!(generated.iter().collect::<BTreeSet<_>>().len() == 60, "names repeat");
    assert!(generated.iter().all(|name| jsast::is_plain_ident(name)));
}

#[test]
fn item_names_never_collide_with_local_ones() {
    let none = BTreeSet::new();
    let mut items = Names::items(&none);
    let mut locals = Names::locals(&none);
    let item_names: BTreeSet<String> = (0..200).map(|_| items.take()).collect();
    let local_names: BTreeSet<String> = (0..200).map(|_| locals.take()).collect();
    assert!(item_names.iter().all(|name| name.starts_with('$')));
    assert!(local_names.iter().all(|name| !name.starts_with('$')));
    assert!(item_names.is_disjoint(&local_names));
    assert!(local_names.iter().all(|name| !jsast::is_reserved(name)));
}

#[test]
fn reserved_words_and_exclusions_are_skipped() {
    let excluded: BTreeSet<String> = ["a", "b"].iter().map(|s| s.to_string()).collect();
    let mut names = Names::locals(&excluded);
    assert_eq!(names.take(), "c");
    assert_eq!(names.take(), "d");
    // `do`, `if`, `in` are reserved and cannot be handed out.
    let none = BTreeSet::new();
    let mut all = Names::locals(&none);
    let generated: BTreeSet<String> = (0..4000).map(|_| all.take()).collect();
    for word in ["do", "if", "in", "let", "new", "var", "for", "try"] {
        assert!(!generated.contains(word), "handed out `{word}`");
    }
}

#[test]
fn the_scanner_skips_strings_comments_and_properties() {
    let mut seen = Vec::new();
    for_each_ident(
        r#"// alpha
let beta = obj.gamma + "delta" + 0x1f + eps;
"#,
        |_, ident| seen.push(ident.to_owned()),
    );
    assert_eq!(seen, ["let", "beta", "obj", "eps"]);
}

#[test]
fn the_scanner_reads_an_object_key_as_a_property() {
    let mut code = Vec::new();
    let mut properties = Vec::new();
    for_each_ident_kind("f({ exp: exp, mant: d.mant }, exp);", |_, ident, kind| {
        match kind {
            IdentKind::Code => code.push(ident.to_owned()),
            IdentKind::Property => properties.push(ident.to_owned()),
        }
    });
    // The two `exp`s in value position are names; the one before the `:` is a key.
    assert_eq!(code, ["f", "exp", "d", "exp"]);
    assert_eq!(properties, ["exp", "mant", "mant"]);
}

#[test]
fn an_item_sharing_a_name_with_a_field_keeps_it() {
    // `compiler_builtins` exports `exp`, and `core`'s float formatter reads a `Decoded::exp`.
    // Renaming the item would rewrite the field with it, and every read would answer
    // `undefined` — so the item keeps its name and only the other one shortens.
    let item = |name: &str, js: &str| LinkItem {
        name: crate::item::JsName::new(name.to_owned()),
        kind: crate::item::ItemKind::Fn,
        js: js.to_owned(),
        refs: BTreeSet::new(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: crate::item::Linkage::internal(),
        debug_path: String::new(),
        map: crate::item::ItemMap::default(),
        dts: None,
    };
    let items = [
        item("exp", "function exp(x) { return x; }\n"),
        item("helper", "function helper(d) { return { exp: d.exp }; }\n"),
    ];
    let refs: Vec<&LinkItem> = items.iter().collect();
    let program: String = items.iter().map(|item| item.js.clone()).collect();
    let out = apply_renames(&program, &item_renames(&program, &refs));
    assert!(out.contains("function exp(x)"), "`exp` was renamed:\n{out}");
    assert!(out.contains("{ exp: d.exp }"), "the field was rewritten:\n{out}");
    assert!(!out.contains("function helper"), "`helper` was not renamed:\n{out}");
}

/// A split program is several files printed out of one item set, so the map is computed over the
/// concatenation and applied to each file. What must hold is that a name defined in one file and
/// imported by another comes out spelled the same way in both, which is what the import clause
/// being ordinary text buys.
#[test]
fn one_map_spells_a_shared_name_the_same_way_in_every_file() {
    let item = |name: &str, js: &str| LinkItem {
        name: crate::item::JsName::new(name.to_owned()),
        kind: crate::item::ItemKind::Fn,
        js: js.to_owned(),
        refs: BTreeSet::new(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: crate::item::Linkage::internal(),
        debug_path: String::new(),
        map: crate::item::ItemMap::default(),
        dts: None,
    };
    let items = [
        item("shared$h0", "function shared$h0(x) { return x + 1; }\n"),
        item("island_a$h0", "function island_a$h0() { return shared$h0(1); }\n"),
        item("island_b$h0", "function island_b$h0() { return shared$h0(2); }\n"),
        item("$chunk$shared", "import { shared$h0 } from \"./shared.js\";\n"),
    ];
    let refs: Vec<&LinkItem> = items.iter().collect();
    let shared_file = items[0].js.clone();
    let island_file = format!("{}{}", items[3].js, items[1].js);
    let corpus = format!("{shared_file}{island_file}");

    let renames = item_renames(&corpus, &refs);
    let short = renames.get("shared$h0").expect("the shared item was renamed").clone();
    let shared_out = apply_renames(&shared_file, &renames);
    let island_out = apply_renames(&island_file, &renames);

    assert!(shared_out.contains(&format!("function {short}(")), "the definition:\n{shared_out}");
    assert!(
        island_out.contains(&format!("import {{ {short} }} from \"./shared.js\"")),
        "the import:\n{island_out}"
    );
    assert!(island_out.contains(&format!("return {short}(1)")), "the call:\n{island_out}");
}

/// An enum variant's name is a string literal in the emitted program (`value::EnumRepr`), and a
/// variant may be called anything a Rust identifier may. Both renaming passes have to leave it
/// alone, or a `switch` would compare a tag against a name the constructor no longer builds.
#[test]
fn a_variant_tag_string_is_never_renamed() {
    let item = |name: &str, js: &str| LinkItem {
        name: crate::item::JsName::new(name.to_owned()),
        kind: crate::item::ItemKind::Fn,
        js: js.to_owned(),
        refs: BTreeSet::new(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: crate::item::Linkage::internal(),
        debug_path: String::new(),
        map: crate::item::ItemMap::default(),
        dts: None,
    };
    // An item named exactly like a variant, so that a pass that did not skip strings would
    // rewrite the tag with it.
    let items = [
        item("Some", "function Some(x) { return x; }\n"),
        item(
            "read",
            "function read(o) { return o.TAG === \"Some\" ? o._0 : Some(0); }\n",
        ),
    ];
    let refs: Vec<&LinkItem> = items.iter().collect();
    let program: String = items.iter().map(|item| item.js.clone()).collect();
    let out = apply_renames(&program, &item_renames(&program, &refs));
    assert!(out.contains(r#"o.TAG === "Some""#), "a tag was rewritten:\n{out}");

    // The local pass renames the AST, where a tag is a string and `TAG` an object key.
    let mut decl = jsast::function(
        "build$h0",
        vec!["payload".into()],
        vec![jsast::ret(jsast::object(vec![
            ("TAG".to_owned(), jsast::string("Some")),
            ("_0".to_owned(), jsast::id("payload")),
        ]))],
    );
    shorten_locals_in(&mut decl);
    let text = jsast::stmt_to_string(&decl);
    assert!(text.contains(r#"TAG: "Some""#), "the tag moved:\n{text}");
    assert!(!text.contains("payload"), "the parameter was not renamed:\n{text}");
}

#[test]
fn the_scanner_survives_escapes_and_slashes() {
    let mut seen = Vec::new();
    for_each_ident(r#"a = "x\"b" / c; d = "e"; // f"#, |_, ident| seen.push(ident.to_owned()));
    assert_eq!(seen, ["a", "c", "d"]);
}

#[test]
fn locals_are_renamed_and_free_names_are_not() {
    // function f$h0(acc, n) { let t = acc; return __rt.add(t, n); }
    let mut decl = jsast::function(
        "f$h0",
        vec!["acc".into(), "n".into()],
        vec![
            jsast::let_("t", jsast::id("acc")),
            jsast::ret(jsast::rt_call("add", vec![jsast::id("t"), jsast::id("n")])),
        ],
    );
    shorten_locals_in(&mut decl);
    assert_eq!(
        jsast::stmt_to_string(&decl),
        "function f$h0(a, b) {\n  let c = a;\n  return __rt.add(c, b);\n}\n"
    );
}

#[test]
fn a_local_never_takes_a_name_the_body_already_mentions() {
    // `a` is a free identifier here (an item this function calls), so no local may become `a`.
    let mut decl = jsast::function(
        "f$h0",
        vec!["x".into()],
        vec![jsast::ret(jsast::call(jsast::id("a"), vec![jsast::id("x")]))],
    );
    shorten_locals_in(&mut decl);
    assert_eq!(jsast::stmt_to_string(&decl), "function f$h0(b) {\n  return a(b);\n}\n");
}

#[test]
fn labels_get_their_own_namespace() {
    let mut decl = jsast::function(
        "f$h0",
        vec!["x".into()],
        vec![jsast::Stmt::LoopForever(
            Some("bb0".into()),
            vec![jsast::Stmt::Break(Some("bb0".into()))],
        )],
    );
    shorten_locals_in(&mut decl);
    // The parameter took `a`; the label starts the alphabet again and takes `a` too.
    assert_eq!(
        jsast::stmt_to_string(&decl),
        "function f$h0(a) {\n  a: for (;;) {\n    break a;\n  }\n}\n"
    );
}

#[test]
fn a_raw_expression_stops_the_renaming_of_its_item() {
    let mut decl = jsast::function(
        "f$h0",
        vec!["x".into()],
        vec![jsast::ret(jsast::raw_expr("x"))],
    );
    let before = jsast::stmt_to_string(&decl);
    shorten_locals_in(&mut decl);
    assert_eq!(jsast::stmt_to_string(&decl), before);
}

#[test]
fn the_hottest_name_gets_the_shortest() {
    // Three locals, used 1, 5 and 2 times. Parameters come first regardless.
    let body = vec![
        jsast::let_("cold", jsast::num(0)),
        jsast::let_("hot", jsast::num(0)),
        jsast::let_("warm", jsast::num(0)),
        jsast::expr_stmt(jsast::assign(
            jsast::id("hot"),
            jsast::binary(
                jsast::BinOp::Add,
                jsast::binary(jsast::BinOp::Add, jsast::id("hot"), jsast::id("hot")),
                jsast::binary(jsast::BinOp::Add, jsast::id("hot"), jsast::id("warm")),
            ),
        )),
    ];
    let mut decl = jsast::function("f$h0", vec!["p".into()], body);
    shorten_locals_in(&mut decl);
    let text = jsast::stmt_to_string(&decl);
    assert!(text.starts_with("function f$h0(a) {"), "{text}");
    assert!(text.contains("let d = 0;\n  let b = 0;\n  let c = 0;"), "{text}");
}

#[test]
fn item_renames_never_collide_with_existing_dollar_locals() {
    let item = |name: &str, js: &str| LinkItem {
        name: crate::item::JsName::new(name.to_owned()),
        kind: crate::item::ItemKind::Fn,
        js: js.to_owned(),
        refs: BTreeSet::new(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage: crate::item::Linkage::internal(),
        debug_path: String::new(),
        map: crate::item::ItemMap::default(),
        dts: None,
    };
    let mut items = vec![item(
        "hybrid_fn$h0",
        "function hybrid_fn$h0($caller) { let $sp = __rt.sp; let $bb = 0; let $t0 = $sp; return $t0 + $bb; }\n",
    )];
    // Generate enough items so the $a..$z..$__ sequence crosses `$sp`, `$bb`, and `$t0`.
    for i in 0..2500 {
        let name = format!("f_{i}$h0");
        let js = format!("function {name}() {{ return {i}; }}\n");
        items.push(item(&name, &js));
    }
    let refs: Vec<&LinkItem> = items.iter().collect();
    let corpus: String = items.iter().map(|i| i.js.clone()).collect();
    let renames = item_renames(&corpus, &refs);
    for forbidden in ["$sp", "$bb", "$t0", "$caller"] {
        assert!(
            !renames.values().any(|v| v == forbidden),
            "item_renames assigned colliding name `{forbidden}`"
        );
    }
}

#[test]
fn shorten_locals_preserves_rest_spread_prefix() {
    let mut decl = jsast::function(
        "wrap$h0",
        vec!["x".into()],
        vec![jsast::ret(jsast::arrow(
            vec!["...$a".into()],
            jsast::call(jsast::id("target$h0"), vec![jsast::id("x"), jsast::id("...$a")]),
        ))],
    );
    shorten_locals_in(&mut decl);
    let compact = jsast::stmt_to_string_styled(&decl, jsast::Style::Compact);
    assert_eq!(compact, "function wrap$h0(a){return(...b)=>target$h0(a,...b)}");
}
