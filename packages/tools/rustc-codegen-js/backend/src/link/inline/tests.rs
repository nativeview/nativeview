use super::*;
use crate::item::{ItemMap, Linkage};

fn make_fn(name: &str, body: &str, refs: &[&str], linkage: Linkage) -> LinkItem {
    LinkItem {
        name: JsName::new(name.to_owned()),
        kind: ItemKind::Fn,
        js: format!("function {name}{body}\n"),
        refs: refs.iter().map(|r| JsName::new((*r).to_owned())).collect(),
        zombies: Vec::new(),
        seeds: Vec::new(),
        ir: None,
        linkage,
        debug_path: name.to_owned(),
        map: ItemMap::default(),
        dts: None,
    }
}

#[test]
fn inlines_tail_call_wrappers_identity_and_empty_noops_and_preserves_fn_ptrs() {
    let mut table = BTreeMap::new();
    for item in [
        make_fn("noop$h0", "(){}", &[], Linkage::internal()),
        make_fn("id$h1", "(a){return a}", &[], Linkage::internal()),
        make_fn("wrap$h2", "(a){return target$h3(a,24,8)}", &["target$h3"], Linkage::internal()),
        make_fn("voidw$h4", "(a){target$h3(a,16,4)}", &["target$h3"], Linkage::internal()),
        make_fn("target$h3", "(a,b,c){let d=a+b+c;return d*2}", &[], Linkage::internal()),
        make_fn("kept_ptr$h5", "(a){return a+1}", &[], Linkage::internal()),
        make_fn(
            "entry",
            "(a){noop$h0();voidw$h4(a);let b=kept_ptr$h5;return id$h1(wrap$h2(a))+b(1)}",
            &["noop$h0", "voidw$h4", "kept_ptr$h5", "id$h1", "wrap$h2"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let mut reachable: Vec<JsName> = table.keys().cloned().collect();
    let removed = inline_tiny_functions(&mut table, &mut reachable);
    assert_eq!(removed, 4);
    assert!(!table.contains_key(&JsName::new("noop$h0".into())));
    assert!(!table.contains_key(&JsName::new("id$h1".into())));
    assert!(!table.contains_key(&JsName::new("wrap$h2".into())));
    assert!(!table.contains_key(&JsName::new("voidw$h4".into())));
    assert!(table.contains_key(&JsName::new("kept_ptr$h5".into())));
    assert_eq!(
        table[&JsName::new("entry".into())].js,
        "function entry(a){target$h3(a,16,4);let b=kept_ptr$h5;return target$h3(a,24,8)+b(1)}\n"
    );
}

#[test]
fn refuses_reordered_or_conditional_inline_on_effectful_args() {
    let mut table = BTreeMap::new();
    for item in [
        make_fn("swap$h0", "(a,b){return b-a}", &[], Linkage::internal()),
        make_fn("side$h1", "(){return -1}", &[], Linkage::internal()),
        make_fn(
            "entry",
            "(x){return x-side$h1()+swap$h0(side$h1(),x)+swap$h0(1,2)}",
            &["swap$h0", "side$h1"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let mut reachable: Vec<JsName> = table.keys().cloned().collect();
    let _ = inline_tiny_functions(&mut table, &mut reachable);
    // `side$h1()` -> `-1` keeps parens after `-` (`x-(-1)`) and after `b-` (`x-(-1)`).
    assert_eq!(
        table[&JsName::new("entry".into())].js,
        "function entry(x){return x-(-1)+(x-(-1))+(2-1)}\n"
    );
}

#[test]
fn inlines_object_literals_member_chains_parameterized_noops_and_blocks_prefix_call_reorder() {
    let mut table = BTreeMap::new();
    for item in [
        make_fn("mk_slice$h0", "(a,b){return {buf:a,off:0,len:b}}", &[], Linkage::internal()),
        make_fn("get_len$h1", "(a){return a.len}", &[], Linkage::internal()),
        make_fn("drop_noop$h2", "(a,b){}", &[], Linkage::internal()),
        make_fn("prefix_call$h3", "(a){return sink$h4(first$h5(),a)}", &["sink$h4", "first$h5"], Linkage::internal()),
        make_fn("sink$h4", "(x,y){let z=x+y;console.log(z);return z}", &[], Linkage::internal()),
        make_fn("first$h5", "(){console.log(1);return 1}", &[], Linkage::internal()),
        make_fn("second$h6", "(){console.log(2);return 2}", &[], Linkage::internal()),
        make_fn(
            "entry",
            "(x,y){drop_noop$h2(x,1);drop_noop$h2(first$h5(),y);let s=mk_slice$h0(x,y);return (get_len$h1(s)|0)+prefix_call$h3(second$h6())}",
            &["drop_noop$h2", "first$h5", "mk_slice$h0", "get_len$h1", "prefix_call$h3", "second$h6"],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }
    let mut reachable: Vec<JsName> = table.keys().cloned().collect();
    let _ = inline_tiny_functions(&mut table, &mut reachable);
    let entry_js = &table[&JsName::new("entry".into())].js;
    // Pure-arg `drop_noop$h2(x,1)` removed; impure-arg `drop_noop$h2(first$h5(),y)` preserved!
    assert!(!entry_js.contains("drop_noop$h2(x,1)"), "{entry_js}");
    assert!(entry_js.contains("drop_noop$h2(first$h5(),y)"), "{entry_js}");
    // Object literal `{buf:x,off:0,len:y}` inlined directly!
    assert!(entry_js.contains("let s={buf:x,off:0,len:y};"), "{entry_js}");
    // Member chain `s.len` inlined without redundant outer parens (`s.len|0`).
    assert!(entry_js.contains("(s.len|0)"), "{entry_js}");
    // `prefix_call$h3(second$h6())` MUST NOT reorder `first$h5()` ahead of `second$h6()`!
    assert!(entry_js.contains("prefix_call$h3(second$h6())"), "{entry_js}");
}

#[test]
fn comparison_object_unary_and_mutable_prefix_inlining_matches_node_jitless() {
    use std::process::Command;

    let mut table = BTreeMap::new();
    for item in [
        // P0 #3: comparison operators (`===`, `!==`, `==`, `!=`, `<=`, `>=`) must parenthesize.
        make_fn("mask$h0", "(y){return y|0}", &[], Linkage::internal()),
        make_fn("pick$h1", "(a,b,c){return a?b:c}", &[], Linkage::internal()),
        // P0 #4: object literals after `case:`/`default:`/`L0:` and non-closed `{...}||b` / `{...},b`.
        make_fn("obj$h2", "(a){return {v:a}}", &[], Linkage::internal()),
        make_fn("obj_or$h3", "(a,b){return {v:a}||b}", &[], Linkage::internal()),
        make_fn("obj_seq$h4", "(a,b){return {v:a},b}", &[], Linkage::internal()),
        // P0 #5: unary-form atoms (`-1`, `!0`, `void 0`) and numeric literals before `.`/`[`/`(`/`**`.
        make_fn("neg1$h5", "(){return -1}", &[], Linkage::internal()),
        make_fn("tru$h6", "(){return !0}", &[], Linkage::internal()),
        make_fn("undef$h7", "(){return void 0}", &[], Linkage::internal()),
        make_fn("one$h8", "(){return 1}", &[], Linkage::internal()),
        make_fn("to_str$h9", "(a){return a.toString()}", &[], Linkage::internal()),
        make_fn("idx0$h10", "(a){return a[0]}", &[], Linkage::internal()),
        // P0 #6: mutable reads (`arr[0]`, `a.x`, `__rt.U8[0]`, `__rt.sp`, `__rt.DV.setUint32`)
        // before a later parameter MUST NOT inline on effectful args.
        make_fn("read_arr$h11", "(a){return ARR[0]+a}", &[], Linkage::internal()),
        make_fn("read_prop$h12", "(a,b){return a.x+b}", &[], Linkage::internal()),
        make_fn("read_u8$h13", "(a){return __rt.U8[0]+a}", &[], Linkage::internal()),
        make_fn("read_sp$h14", "(a){return __rt.sp+a}", &[], Linkage::internal()),
        make_fn("write_dv$h15", "(a,b){__rt.DV.setUint32(a,b,!0)}", &[], Linkage::internal()),
        make_fn("bump$h16", "(){ARR[0]=10;BOX.x=20;__rt.U8[0]=30;__rt.sp=40;return 1}", &[], Linkage::internal()),
        make_fn(
            "entry",
            concat!(
                "(x,y,k){",
                "let c1=x===mask$h0(y),c2=x!==mask$h0(y),c3=x==mask$h0(y),c4=x!=mask$h0(y);",
                "let c5=x<=pick$h1(0,10,20),c6=x>=pick$h1(1,5,20);",
                "let sw=0;switch(k){case 0:obj$h2(x);sw=1;break;default:obj$h2(y);sw=2}",
                "L0:obj$h2(x);",
                "let o1=obj_or$h3(x,y).v,o2=obj_seq$h4(x,99)+1;",
                "let u1=neg1$h5().toString(),u2=tru$h6()[0],u3=one$h8().toString(),u4=neg1$h5()**2;",
                "let u5=to_str$h9(-1),u6=idx0$h10(!0),u7=to_str$h9(1);",
                "let u8=undef$h7();",
                "ARR[0]=0;BOX.x=0;__rt.U8[0]=0;__rt.sp=0;",
                "let r1=read_arr$h11(bump$h16());",
                "BOX.x=0;let r2=read_prop$h12(BOX,bump$h16());",
                "__rt.U8[0]=0;let r3=read_u8$h13(bump$h16());",
                "__rt.sp=0;let r4=read_sp$h14(bump$h16());",
                "write_dv$h15(0,bump$h16());",
                "return [c1,c2,c3,c4,c5,c6,sw,o1,o2,u1,u2,u3,u4,u5,u6,u7,u8,r1,r2,r3,r4]",
                "}",
            ),
            &[
                "mask$h0", "pick$h1", "obj$h2", "obj_or$h3", "obj_seq$h4",
                "neg1$h5", "tru$h6", "undef$h7", "one$h8", "to_str$h9", "idx0$h10",
                "read_arr$h11", "read_prop$h12", "read_u8$h13", "read_sp$h14", "write_dv$h15",
                "bump$h16",
            ],
            Linkage::exported("entry".into()),
        ),
    ] {
        table.insert(item.name.clone(), item);
    }

    let orig_program: String = table.values().map(|it| it.js.as_str()).collect();
    let mut reachable: Vec<JsName> = table.keys().cloned().collect();
    let _ = inline_tiny_functions(&mut table, &mut reachable);
    let entry_js = &table[&JsName::new("entry".into())].js;

    // P0 #3 assertions
    assert!(entry_js.contains("x===(y|0)"), "{entry_js}");
    assert!(entry_js.contains("x!==(y|0)"), "{entry_js}");
    assert!(entry_js.contains("x<=(0?10:20)"), "{entry_js}");
    assert!(entry_js.contains("x>=(1?5:20)"), "{entry_js}");
    // P0 #4 assertions
    assert!(entry_js.contains("case 0:({v:x})"), "{entry_js}");
    assert!(entry_js.contains("default:({v:y})"), "{entry_js}");
    assert!(entry_js.contains("L0:({v:x})"), "{entry_js}");
    // P0 #5 assertions
    assert!(entry_js.contains("(-1).toString()"), "{entry_js}");
    assert!(entry_js.contains("(!0)[0]"), "{entry_js}");
    assert!(entry_js.contains("(1).toString()"), "{entry_js}");
    assert!(entry_js.contains("(-1)**2"), "{entry_js}");
    // P0 #6 assertions: none of the mutable-prefix readers may inline around `bump$h16()`.
    assert!(entry_js.contains("read_arr$h11(bump$h16())"), "{entry_js}");
    assert!(entry_js.contains("read_prop$h12(BOX,bump$h16())"), "{entry_js}");
    assert!(entry_js.contains("read_u8$h13(bump$h16())"), "{entry_js}");
    assert!(entry_js.contains("read_sp$h14(bump$h16())"), "{entry_js}");
    assert!(entry_js.contains("write_dv$h15(0,bump$h16())"), "{entry_js}");

    // Verify exact runtime equivalence in `node --jitless`!
    let check_node = Command::new("node").arg("--jitless").arg("-e").arg("1").output();
    if !matches!(check_node, Ok(out) if out.status.success()) {
        return;
    }
    let inlined_program: String = table.values().map(|it| it.js.as_str()).collect();
    let run_js = |prog: &str| {
        let script = format!(
            "const ARR=[0],BOX={{x:0}},__rt={{U8:new Uint8Array(8),DV:new DataView(new ArrayBuffer(8)),sp:0}};\n\
             {prog}\n\
             console.log(JSON.stringify([entry(5,5,0),entry(5,6,1),entry(15,15,0)]));"
        );
        let out = Command::new("node")
            .arg("--jitless")
            .arg("-e")
            .arg(&script)
            .output()
            .expect("spawn node --jitless");
        assert!(
            out.status.success(),
            "node --jitless failed:\n{}\nprogram:\n{prog}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let expected = run_js(&orig_program);
    let actual = run_js(&inlined_program);
    assert_eq!(actual, expected, "inlined output diverged:\n{inlined_program}");
}
