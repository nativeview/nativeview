//! Zero-allocation proofs (`CountingAlloc`) and adversarial validation tests for `nativeview-icons`.

use nativeview_icons::{
    icon_key, IconDef, IconFlags, IconPack, IconPackBuilder, IconPackError, IconRegistry,
    OwnedIconPack, StaticIconPack,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceStore};
use nativeview_svg::{Svg, SvgPicture};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/></svg>"#;
const ARROW_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="butt" stroke-linejoin="miter"><path d="M5 12h14"/><path d="m12 5 7 7-7 7"/></svg>"#;
const DUOTONE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M2 2h20v20H2z" fill="currentColor" opacity="0.2"/><path d="M6 6h12v12H6z" fill="currentColor"/></svg>"#;

fn build_sample_pack() -> Vec<u8> {
    let search = SvgPicture::from_markup(SEARCH_SVG).expect("search svg");
    let arrow = SvgPicture::from_markup(ARROW_SVG).expect("arrow svg");
    let duotone = SvgPicture::from_markup(DUOTONE_SVG).expect("duotone svg");

    let mut b = IconPackBuilder::new("lucide")
        .license_spdx("ISC")
        .author("Lucide Contributors")
        .version("0.460.0");
    b.add_icon("search", &search, IconFlags::NONE).expect("search");
    // Alias sharing identical geometry must deduplicate its blob slice.
    b.add_icon("magnifying-glass", &search, IconFlags::NONE)
        .expect("alias");
    b.add_icon("arrow-right", &arrow, IconFlags::MIRROR_RTL)
        .expect("arrow");
    b.add_icon("duotone-box", &duotone, IconFlags::NONE)
        .expect("duotone");
    b.build().expect("build pack")
}

#[test]
fn nvip_roundtrip_alias_dedup_suggestions_and_tamper_rejection() {
    let bytes = build_sample_pack();
    let pack = IconPack::parse(&bytes).expect("parse");
    assert_eq!(pack.prefix(), "lucide");
    assert_eq!(pack.info().license_spdx, "ISC");
    assert_eq!(pack.info().author, "Lucide Contributors");
    assert_eq!(pack.info().version, "0.460.0");
    assert_eq!(pack.len(), 4);

    // Alias blob deduplication: `search` and `magnifying-glass` share exact (word_offset, word_len).
    let e_search = pack.lookup_name("search").expect("search entry");
    let e_alias = pack.lookup_name("magnifying-glass").expect("alias entry");
    assert_eq!(
        (e_search.word_offset, e_search.word_len),
        (e_alias.word_offset, e_alias.word_len),
        "aliases with identical geometry must share one blob slice"
    );

    let resolved_arrow = pack.get("lucide:arrow-right").expect("arrow");
    assert!(resolved_arrow.mirror_rtl());
    assert_eq!(
        resolved_arrow.picture,
        SvgPicture::from_markup(ARROW_SVG).expect("arrow svg")
    );

    // Levenshtein typo suggestions.
    assert_eq!(pack.suggest("serch", 3), vec!["search"]);
    assert_eq!(pack.suggest("arow-right", 3), vec!["arrow-right"]);

    // Tampered payload fails integrity hash.
    let mut tampered = bytes.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert_eq!(IconPack::parse(&tampered).unwrap_err(), IconPackError::HashMismatch);

    // Truncated header fails cleanly.
    assert_eq!(IconPack::parse(&bytes[..20]).unwrap_err(), IconPackError::TooShort);

    // Bad magic fails cleanly.
    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert!(matches!(IconPack::parse(&bad_magic), Err(IconPackError::BadMagic(_))));
}

#[test]
fn static_icon_pack_and_icon_def_are_strictly_zero_alloc() {
    // Positive probe verifying CountingAlloc observes allocations.
    let (_, probe) = measure_allocs(|| std::hint::black_box(vec![1u8; 32]));
    assert!(probe.allocs >= 1, "CountingAlloc must be active");

    let bytes = build_sample_pack();
    let words_vec: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    let static_words: &'static [u32] = Box::leak(words_vec.into_boxed_slice());
    let static_pack = StaticIconPack::from_static_words(static_words, "lucide").expect("static pack");

    // Extract one icon's static words to build a compile-time style `IconDef`.
    let (search_words, search_flags) = static_pack
        .get_words(icon_key("lucide:search"))
        .expect("search words");
    let static_pic: &'static SvgPicture =
        Box::leak(Box::new(SvgPicture::from_static_words_const(search_words)));
    let def = IconDef::new("lucide:search", static_pic, search_flags);

    // Warm ResourceStore + NodeStore so internal tables are pre-sized.
    let mut resources = ResourceStore::default();
    let first_id = resources.intern(def.picture());
    assert!(!first_id.is_none());
    let dup = resources.intern(def.picture());
    resources.release(dup);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Svg>(n).picture(Some(def.picture()));
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        tx.edit::<Svg>(node).picture(Some(def.picture()));
        tx.commit_into(&mut changes);
    }

    // 1. Static `IconDef` copy, resolve, warm intern, and steady-state NodeStore commit = 0 allocs.
    let (_, def_stats) = measure_allocs(|| {
        let d2 = def;
        let resolved = d2.resolve();
        assert!(resolved.picture.as_static_words().is_some());
        let id = resources.intern(&resolved.picture);
        assert_eq!(id, first_id);
        resources.release(id);

        let mut tx = store.tx();
        tx.edit::<Svg>(node)
            .picture(Some(d2.picture()))
            .mirror_directional(d2.mirror_rtl());
        tx.commit_into(&mut changes);
    });
    assert_eq!(
        (def_stats.allocs, def_stats.bytes),
        (0, 0),
        "static IconDef lookup/resolve/warm intern/commit must perform 0 heap allocations"
    );

    // 2. Dynamic `StaticIconPack` string lookup -> static SvgPicture -> warm intern = 0 allocs.
    let (_, pack_stats) = measure_allocs(|| {
        let resolved = static_pack.get("lucide:search").expect("hit");
        assert!(resolved.picture.as_static_words().is_some());
        let id = resources.intern(&resolved.picture);
        assert_eq!(id, first_id);
        resources.release(id);
    });
    assert_eq!(
        (pack_stats.allocs, pack_stats.bytes),
        (0, 0),
        "StaticIconPack dynamic string lookup + warm intern must perform 0 heap allocations"
    );

    // 3. Borrowed `IconPack` lookup + word read into reusable scratch buffer = 0 allocs.
    let borrowed = IconPack::parse(&bytes).expect("parse");
    let mut scratch = Vec::with_capacity(64);
    let (_, borrowed_stats) = measure_allocs(|| {
        let entry = borrowed.lookup_id("lucide:arrow-right").expect("entry");
        assert!(borrowed.read_words_into(entry, &mut scratch));
        assert!(!scratch.is_empty());
    });
    assert_eq!(
        (borrowed_stats.allocs, borrowed_stats.bytes),
        (0, 0),
        "IconPack::lookup_id + read_words_into with scratch buffer must perform 0 heap allocations"
    );

    // 4. `IconRegistry` resolves static defs, static packs, and owned packs cleanly.
    let reg = IconRegistry::new();
    reg.mount_pack(OwnedIconPack::from_bytes(bytes).expect("owned"));
    assert!(reg.resolve("lucide:duotone-box").is_some());
    reg.mount_static_pack(static_pack);
    assert!(reg
        .resolve("lucide:search")
        .expect("static pack hit")
        .picture
        .as_static_words()
        .is_some());
    let trim = reg.trim_memory(nativeview_abi::MemoryPressureLevel::Critical);
    assert_eq!(trim.entries_evicted, 1);
    assert!(trim.bytes_freed > 0);
    // Static pack survives memory pressure trim!
    assert!(reg.resolve("lucide:search").is_some());
}
