//! Generated `<Table>Value` (`#[derive(NvTable)]`): `Default` equals the table's default words,
//! `write` round-trips every field kind, `PartialEq` is bitwise on floats, and inherited values
//! map `None` to "inherit" (explicit bit cleared).

use crate::{ChangeSet, FlatResource, NodeId, NodeStore, NvTable, Rgba, Str, TableValue, ValidatedWords, WordEnum};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Blob(Vec<u32>);

impl FlatResource for Blob {
    const KIND: nativeview_hash::Key64 = nativeview_hash::Key64::of("test.value.blob");
    type View<'a> = &'a [u32];
    fn write_words(&self, out: &mut Vec<u32>) -> bool {
        out.extend_from_slice(&self.0);
        true
    }
    fn validate(words: &[u32]) -> bool {
        !words.is_empty()
    }
    fn view(words: ValidatedWords<'_, Self>) -> &[u32] {
        words.as_slice()
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, WordEnum)]
enum Mode {
    #[default]
    A = 0,
    B = 1,
    C = 2,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.value.all", storage = "sparse")]
struct All {
    #[effect(paint)]
    #[default(7)]
    count: u8,
    #[effect(paint)]
    #[default(-3)]
    delta: i16,
    #[effect(paint)]
    #[default(0.5)]
    ratio: f32,
    #[effect(paint)]
    #[default(-9_000_000_000)]
    big: i64,
    #[effect(paint)]
    #[default(1.25)]
    precise: f64,
    #[effect(paint)]
    #[default(true)]
    flag: bool,
    #[effect(paint)]
    #[default(Mode::B)]
    mode: Mode,
    #[effect(paint)]
    #[default(Some(3))]
    narrow: Option<u8>,
    #[effect(paint)]
    #[default(Some(2.5))]
    wide: Option<f32>,
    #[effect(paint)]
    tint: Option<Rgba>,
    #[effect(semantics)]
    label: Str,
    #[effect(paint)]
    blob: crate::Res<Blob>,
}

#[allow(dead_code)]
#[derive(NvTable)]
#[nv_table(name = "test.value.inherited", storage = "sparse", inherited)]
struct Inh {
    #[effect(paint)]
    #[default(16.0)]
    size: f32,
    #[effect(paint)]
    family: Str,
}

/// Reads every field of `node`'s `All` row back into a value.
fn read(store: &NodeStore, node: NodeId) -> AllValue {
    let r = store.try_row::<All>(node).expect("all row");
    AllValue {
        count: r.count(),
        delta: r.delta(),
        ratio: r.ratio(),
        big: r.big(),
        precise: r.precise(),
        flag: r.flag(),
        mode: r.mode(),
        narrow: r.narrow(),
        wide: r.wide(),
        tint: r.tint(),
        label: r.label().to_owned(),
        blob: store.resource::<Blob>(r.blob()).map(|w| Blob(w.to_vec())),
    }
}

#[test]
fn default_value_matches_default_words_and_write_roundtrips_every_field_kind() {
    let defaults = AllValue::default();
    assert_eq!(
        defaults,
        AllValue {
            count: 7,
            delta: -3,
            ratio: 0.5,
            big: -9_000_000_000,
            precise: 1.25,
            flag: true,
            mode: Mode::B,
            narrow: Some(3),
            wide: Some(2.5),
            tint: None,
            label: String::new(),
            blob: None,
        }
    );

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (untouched, written) = {
        let mut tx = store.tx();
        let (a, b) = (tx.create(), tx.create());
        tx.set_children(NodeId::ROOT, &[a, b]);
        let _ = tx.edit::<All>(a);
        defaults.write(&mut tx, b);
        tx.commit_into(&mut changes);
        (a, b)
    };
    // A default value writes exactly the default words: same row as an untouched one.
    assert_eq!(read(&store, untouched), defaults);
    assert_eq!(read(&store, written), defaults);

    let authored = AllValue {
        count: 255,
        delta: i16::MIN,
        ratio: -0.0,
        big: i64::MAX,
        precise: f64::MIN_POSITIVE,
        flag: false,
        mode: Mode::C,
        narrow: None,
        wide: None,
        tint: Some(Rgba::rgb(1, 2, 3)),
        label: "héllo".to_owned(),
        blob: Some(Blob(vec![1, 2, 3])),
    };
    {
        let mut tx = store.tx();
        TableValue::write(&authored, &mut tx, written);
        tx.commit_into(&mut changes);
    }
    assert_eq!(read(&store, written), authored);
    assert_eq!(store.resources().live(), 1);

    // Writing the default back restores the default row and releases the resource.
    {
        let mut tx = store.tx();
        defaults.write(&mut tx, written);
        tx.commit_into(&mut changes);
    }
    assert_eq!(read(&store, written), defaults);
    assert_eq!(store.resources().live(), 0);
}

#[test]
fn value_eq_is_bitwise_on_floats_and_clone_preserves_it() {
    let nan = AllValue { ratio: f32::NAN, precise: f64::NAN, wide: Some(f32::NAN), ..AllValue::default() };
    assert_eq!(nan, nan.clone(), "identical NaN values must compare equal (reactive diffing)");
    assert_ne!(AllValue { ratio: 0.0, ..AllValue::default() }, AllValue { ratio: -0.0, ..AllValue::default() });
    assert_ne!(AllValue { wide: None, ..AllValue::default() }, AllValue { wide: Some(0.0), ..AllValue::default() });
    assert_ne!(AllValue::default(), AllValue { label: "x".into(), ..AllValue::default() });
    assert_ne!(AllValue::default(), AllValue { blob: Some(Blob(vec![1])), ..AllValue::default() });
    fn assert_eq_impl<T: Eq>() {}
    assert_eq_impl::<AllValue>();
    assert_eq_impl::<InhValue>();
}

#[test]
fn inherited_value_writes_some_explicitly_and_none_inherits() {
    assert_eq!(InhValue::default(), InhValue { size: None, family: None });
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let n = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        InhValue { size: Some(20.0), family: None }.write(&mut tx, n);
        tx.commit_into(&mut changes);
        n
    };
    let r = store.try_row::<Inh>(n).expect("inherited row");
    assert!(r.is_size_explicit() && !r.is_family_explicit());
    assert_eq!(r.size(), 20.0);
    {
        let mut tx = store.tx();
        InhValue { size: None, family: Some("Inter".into()) }.write(&mut tx, n);
        tx.commit_into(&mut changes);
    }
    let r = store.try_row::<Inh>(n).expect("inherited row");
    assert!(!r.is_size_explicit() && r.is_family_explicit());
    assert_eq!((r.size(), r.family()), (16.0, "Inter"));
}
