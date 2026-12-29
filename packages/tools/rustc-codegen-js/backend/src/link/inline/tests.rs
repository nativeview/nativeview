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
