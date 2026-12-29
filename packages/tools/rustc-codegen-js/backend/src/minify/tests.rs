use super::*;

fn item(name: &str, js: &str) -> LinkItem {
    LinkItem {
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
    }
}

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
    for_each_ident_kind("f({ exp: exp, mant: d.mant }, exp);", |_, ident, kind| match kind {
        IdentKind::Code => code.push(ident.to_owned()),
        IdentKind::Property => properties.push(ident.to_owned()),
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
    // An item named exactly like a variant, so that a pass that did not skip strings would
    // rewrite the tag with it.
    let items = [
        item("Some", "function Some(x) { return x; }\n"),
        item("read", "function read(o) { return o.TAG === \"Some\" ? o._0 : Some(0); }\n"),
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

#[test]
fn binary_switch_keeps_one_discriminant_read_and_a_strict_default() {
    use jsast::*;
    let mut f = function(
        "choose",
        vec!["source".into()],
        vec![switch(
            member(id("source"), "tag"),
            vec![
                case(vec![num(0)], vec![ret(string("zero"))]),
                case(vec![num(1)], vec![ret(string("one"))]),
                default_case(vec![throw(string("invalid"))]),
            ],
        )],
    );
    let before = stmt_to_string_styled(&f, Style::Compact);
    shorten_locals_in(&mut f);
    let after = stmt_to_string_styled(&f, Style::Compact);
    assert!(!after.contains("switch"), "{after}");
    assert_eq!(after.matches(".tag").count(), 1);
    assert!(after.len() < before.len());
    let script = format!(
        r#"
        const assert = require("node:assert/strict");
        const old = {before}, next = {after};
        for (const tag of [0, -0, 1, NaN, 0n, 1n, Infinity, "1", false, null, 2**32-1,
                           -(2**31), (1n<<64n)-1n, -(1n<<127n), (1n<<128n)-1n, Symbol()]) {{
          function run(fn) {{
            let reads = 0;
            const source = {{get tag() {{ reads++; if (typeof tag === "symbol") throw "getter"; return tag; }}}};
            try {{ return [fn(source), reads]; }} catch (e) {{ return ["threw", e, reads]; }}
          }}
          assert.deepEqual(run(next), run(old));
        }}
    "#
    );
    assert_jitless(&script);
}

fn assert_jitless(script: &str) {
    let result = std::process::Command::new("node")
        .args(["--jitless", "-e", script])
        .output()
        .expect("node --jitless");
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

#[test]
fn switch_fallthrough_lexical_scope_and_nested_breaks_keep_their_boundary() {
    use jsast::*;
    for (first, last) in [
        (vec![expr_stmt(call(id("work"), vec![]))], vec![ret(num(42))]),
        (vec![let_("x", num(0)), Stmt::Break(None)], vec![ret(id("x"))]),
        (vec![ret(id("x"))], vec![const_("x", num(0))]),
        (vec![if_(id("x"), vec![Stmt::Break(None)]), ret(num(1))], vec![]),
        (vec![ret(num(1))], vec![if_(id("x"), vec![Stmt::Break(None)])]),
    ] {
        let mut s = switch(id("n"), vec![case(vec![num(1)], first), default_case(last)]);
        let original = s.clone();
        compact_switch(&mut s, "v", true);
        assert_eq!(s, original);
    }
}

#[test]
fn switch_keeps_case_order_loop_targets_and_closure_bindings() {
    use jsast::*;
    let tag = |n| call(id("test"), vec![num(n)]);
    let outer = Some("outer".to_owned());
    let mut f = function(
        "choose",
        vec!["input".into()],
        vec![
            let_("result", array(vec![])),
            let_("capture", arrow(vec![], id("input"))),
            Stmt::LoopForever(
                outer.clone(),
                vec![switch(
                    call(id("read"), vec![]),
                    vec![
                        case(vec![tag(0)], vec![Stmt::Continue(outer.clone())]),
                        case(vec![tag(1)], vec![Stmt::Break(outer)]),
                        default_case(vec![
                            while_(boolean(true), vec![Stmt::Break(None)]),
                            expr_stmt(method_call(
                                id("result"),
                                "push",
                                vec![call(id("capture"), vec![]), id("d")],
                            )),
                            Stmt::Break(None),
                        ]),
                    ],
                )],
            ),
            ret(id("result")),
        ],
    );
    let before = stmt_to_string_styled(&f, Style::Compact);
    shorten_locals_in(&mut f);
    let after = stmt_to_string_styled(&f, Style::Compact);
    assert!(!after.contains("switch"), "{after}");
    let script = format!(
        r#"
        const assert = require("node:assert/strict"), d = -0;
        const old = {before}, next = {after};
        let values, log;
        function read() {{ log.push("read"); if (!values.length) throw Error("loop"); return values.shift(); }}
        function test(n) {{ log.push(n); return n; }}
        function run(fn) {{
          values = [0, 0n, 1n, NaN, 1]; log = [];
          return [fn(42n), log];
        }}
        assert.deepEqual(run(next), run(old));
    "#
    );
    assert_jitless(&script);
}

#[test]
fn literal_pool_respects_imports_directives_keys_escapes_and_aliases() {
    let repeated = r#""a path with \"quotes\" \\ and 🦀\n""#;
    let header = format!("// {repeated}\nimport{{$a}}from{repeated};\n");
    let body = format!(
        r#"function read($b){{"use strict";let $c={repeated};return [{{{repeated}:$b}},$c,{repeated},{repeated},$a]}}
function adjacent(){{return{repeated}}}
"#
    );
    let output = pool_strings(format!("{header}{body}"));
    assert!(output.starts_with(&header));
    assert!(output.contains(&format!("const $d={repeated};")));
    assert!(output.contains(&format!("return{repeated}")));
    let next = &output[header.len()..];
    let script = format!(
        r#"
        const assert = require("node:assert/strict");
        const old = (()=>{{const $a=1;{body}return read}})();
        const next = (()=>{{const $a=1;{next}return read}})();
        for (const val of [NaN,-0,1n,undefined,()=>42]) assert.deepEqual(next(val), old(val));
        assert.notStrictEqual(next(0)[0],next(0)[0]);
    "#
    );
    assert_jitless(&script);
    for text in [
        "f(\"x\",\"x\",\"x\");",
        "f(\"unique payload\");",
        "eval(\"$a\");f(\"long repeated literal\",\"long repeated literal\");",
    ] {
        assert_eq!(pool_strings(text.into()), text);
    }
}

#[test]
fn named_view_methods_keep_receivers_growth_and_argument_order() {
    let source = concat!(
        "function run(a,b){return [",
        "__rt.DV.getUint32(a(),!0),__rt.DV.getUint32(0,!0),",
        "__rt.DV.getUint32(0,!0),__rt.DV.getUint32(0,!0),",
        "__rt.DV.setUint32(0,b(),!0),__rt.DV.setUint32(0,1,!0),",
        "__rt.DV.setUint32(0,2,!0),__rt.DV.setUint32(0,3,!0)]}\n"
    );
    let excluded = BTreeSet::from(["$".to_owned(), "$a".to_owned()]);
    let next = shorten_rt_helpers_with(source, &excluded, true);
    for method in [".getUint32(", ".setUint32("] {
        assert_eq!(next.matches(method).count(), 4, "{next}");
    }
    assert!(next.contains("._on_views("));
    assert_eq!(next, shorten_rt_helpers_with(source, &excluded, true));
    let script = format!(
        r#"
        const assert=require('node:assert/strict');
        const old=__rt=>{{{source}return run}}, next=__rt=>{{{next}return run}};
        function check(factory, fail){{
          const events=[], rt={{_on_views(fn){{this.refresh=fn}}}};
          function grow(n){{
            rt.DV={{n,get getUint32(){{
              events.push(["lookup", n]);
              if (fail===n) throw RangeError(n);
              return function(i,le){{return [this.n,i,le]}};
            }},setUint32(i,v,le){{events.push([this.n,i,v,le])}}}};
            rt.refresh?.(rt.DV);
            return n;
          }}
          const f=factory(rt);
          grow(1);
          try {{return [f(()=>grow(2),()=>grow(3)),events]}}
          catch(e) {{return [e.name,e.message,events]}}
        }}
        for (const fail of [0,1,2]) assert.deepEqual(check(next,fail),check(old,fail));
    "#
    );
    assert_jitless(&script);
}

#[test]
fn materialized_enum_tags_use_the_predicate_once_in_either_order() {
    use jsast::*;
    for (a, b) in [(0, 1), (1, 0)] {
        let mut f = function(
            "choose",
            vec!["source".into()],
            vec![
                switch(
                    cond(call(id("source"), vec![]), num(a), num(b)),
                    vec![
                        case(vec![num(0)], vec![ret(num(42))]),
                        case(vec![num(1)], vec![Stmt::Break(None)]),
                        default_case(vec![throw_error("impossible")]),
                    ],
                ),
                ret(num(7)),
            ],
        );
        let original = stmt_to_string_styled(&f, Style::Compact);
        shorten_locals_in(&mut f);
        let next = stmt_to_string_styled(&f, Style::Compact);
        assert!(!next.contains("switch") && !next.contains("impossible"), "{next}");
        assert_jitless(&format!(
            r#"
            const assert=require('node:assert/strict');
            const old={original}, next={next};
            for (const x of [-0,NaN,0n,1n,undefined,{{}},false,true]) {{
              let n=0;
              assert.equal(old(()=>x),next(()=>{{n++;return x}}));
              assert.equal(n,1);
            }}
            assert.throws(()=>next(()=>{{throw Error("tag")}}),/tag/);
        "#
        ));
    }
}

#[test]
fn joined_bindings_preserve_initialization_order_tdz_and_source_lines() {
    use crate::item::{ItemKind, write_program};
    let bindings = |init: &str| {
        let binding = |kind, name, js: &str| LinkItem { kind, ..item(name, js) };
        vec![
            binding(ItemKind::Const, "a", &format!("const a={init};\n")),
            binding(ItemKind::Const, "b", "const b=take(2);\n"),
            binding(ItemKind::Static, "c", "let c=b;\n"),
            binding(ItemKind::Static, "d", "let d=take(3);\n"),
            binding(ItemKind::Vtable, "v", "const v=[a,b,c,d];\n"),
        ]
    };
    for init in ["take(1)", "take(b)", "fail()"] {
        let items = bindings(init);
        let refs: Vec<_> = items.iter().collect();
        let (original, starts) = write_program("// program\n", &refs, false, true);
        assert_eq!(starts, [1, 2, 3, 4, 5]);
        let (joined, unmapped) = write_program("", &refs, true, false);
        assert!(unmapped.is_empty());
        assert_eq!(write_program("", &refs, false, true).1, [0, 1, 2, 3, 4]);
        let (banner, lines) = write_program("// program\n", &refs, true, true);
        assert_eq!(lines, [1, 1, 2, 2, 3]);
        assert_eq!(banner, format!("// program\n{joined}"));
        assert_eq!(
            joined,
            format!("const a={init},b=take(2);\nlet c=b,d=take(3);\nconst v=[a,b,c,d];\n")
        );
        assert_jitless(&format!(
            r#"
            const assert=require('node:assert/strict');
            const old=()=>{{{original}return v}}, next=()=>{{{joined}return v}};
            let trace;
            function take(v) {{ trace.push(v); return v }}
            function fail() {{ throw Error("stop") }}
            function run(fn) {{
              trace=[];
              try {{ return [fn(),trace] }} catch(e) {{ return [e.name,e.message,trace] }}
            }}
            assert.deepEqual(run(next),run(old));
        "#
        ));
    }
}

#[test]
fn independent_chunks_share_short_spellings_without_sharing_bindings() {
    let source = |method| {
        format!("export function read(x){{return {method}(64,x)+{method}(64,x)+{method}(64,x)}}\n")
    };
    let excluded = BTreeSet::new();
    let a = shorten_rt_helpers_with(&source("BigInt.asUintN"), &excluded, true);
    let b = shorten_rt_helpers_with(&source("BigInt.asIntN"), &excluded, true);
    for chunk in [&a, &b] {
        assert!(chunk.contains("const $=BigInt."), "{chunk}");
    }
    assert_jitless(&format!(
        r#"
        const assert=require('node:assert/strict');
        const load=code=>import("data:text/javascript,"+encodeURIComponent(code));
        Promise.all([load(`{a}`),load(`{b}`)]).then(([unsigned,signed])=>{{
            assert.equal(unsigned.read(-1n),3n*((1n<<64n)-1n));
            assert.equal(signed.read(-1n),-3n);
        }});
    "#
    ));
}

fn tag_dispatch(disc: Expr, base: i32) -> Stmt {
    use jsast::*;
    switch(
        disc,
        vec![
            case(vec![num(0)], vec![ret(num(base))]),
            case(vec![num(1)], vec![ret(num(base + 1))]),
            default_case(vec![ret(num(base + 2))]),
        ],
    )
}

#[test]
fn free_identifier_discriminants_still_read_global_getters_once() {
    use jsast::*;
    let mut f = function("choose", vec![], vec![tag_dispatch(id("tag"), 0)]);
    shorten_locals_in(&mut f);
    let source = stmt_to_string_styled(&f, Style::Compact);
    assert!(source.contains("let a=tag") && !source.contains("switch"), "{source}");
    assert_jitless(&format!(
        r#"
        let reads=0;
        Object.defineProperty(globalThis, "tag", {{get(){{return ++reads}}}});
        {source}
        if (choose()!==1 || reads!==1) throw Error("global getter");
    "#
    ));
}

#[test]
fn nested_switches_reuse_block_scratch_and_break_only_the_inner_dispatch() {
    use jsast::*;
    let inner = tag_dispatch(call(id("next"), vec![]), 10);
    let outer = switch(
        call(id("next"), vec![]),
        vec![
            case(vec![num(0)], vec![Stmt::Break(None)]),
            case(vec![num(1)], vec![inner, Stmt::Break(None)]),
            default_case(vec![ret(num(2))]),
        ],
    );
    let mut f = function(
        "choose",
        vec![],
        vec![while_(call(id("more"), vec![]), vec![outer]), ret(num(-1))],
    );
    let old = stmt_to_string_styled(&f, Style::Compact);
    shorten_locals_in(&mut f);
    let new = stmt_to_string_styled(&f, Style::Compact);
    assert_eq!(new.matches("let a=next()").count(), 2, "{new}");
    assert!(new.contains("if(a!==0)"), "{new}");
    assert_jitless(&format!(
        r#"
        const assert=require('node:assert/strict'), old={old}, nextFn={new};
        let values;
        const next=()=>values.shift(), more=()=>values.length;
        for (const input of [[0,1,1],[0,0,1,0],[1,NaN],[2],[0],[0n]]) {{
            values=input.slice(); const expected=old();
            values=input.slice(); assert.equal(nextFn(),expected);
        }}
    "#
    ));
}
