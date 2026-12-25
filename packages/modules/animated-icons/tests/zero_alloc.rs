//! Zero-allocation proofs (`CountingAlloc`) and adversarial validation tests for
//! `nativeview-animated-icons` (`NVAP` v1).

use nativeview_abi::MemoryPressureLevel;
use nativeview_animated_icons::{
    detect_animated_icon_flags, icon_key, AnimatedIconDef, AnimatedIconFlags, AnimatedIconPack,
    AnimatedIconPackBuildError, AnimatedIconPackBuilder, AnimatedIconPackError,
    AnimatedIconRegistry, OwnedAnimatedIconPack, StaticAnimatedIconPack,
};
use nativeview_lottie::{Lottie, LottieAsset};
use nativeview_store::{ChangeSet, NodeId, NodeStore, ResourceStore};
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

const HEART_JSON: &str = r#"{
  "v": "5.12.0", "fr": 60, "ip": 0, "op": 60, "w": 24, "h": 24,
  "markers": [
    { "cm": "rest", "tm": 0, "dr": 0 },
    { "cm": "select", "tm": 0, "dr": 30 },
    { "cm": "active", "tm": 30, "dr": 0 },
    { "cm": "deselect", "tm": 30, "dr": 30 }
  ],
  "slots": {
    "color.primary": { "p": { "a": 0, "k": [0.95, 0.2, 0.35, 1] } },
    "style.solid": { "p": { "a": 0, "k": 0 } }
  },
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 60,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{"ty":"gr","it":[
      {"ty":"el","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[16,16]}},
      {"ty":"fl","c":{"sid":"color.primary","a":0,"k":[0,0,0,1]},"o":{"a":0,"k":100},"r":1},
      {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
    ]}]
  }]
}"#;

const ARROW_JSON: &str = r#"{
  "v": "5.12.0", "fr": 60, "ip": 0, "op": 30, "w": 24, "h": 24,
  "markers": [
    { "cm": "action", "tm": 0, "dr": 30 }
  ],
  "layers": [{
    "ty": 4, "ind": 1, "ip": 0, "op": 30,
    "ks": {"a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[12,12]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}},
    "shapes": [{"ty":"gr","it":[
      {"ty":"rc","p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[14,4]},"r":{"a":0,"k":2}},
      {"ty":"fl","c":{"a":0,"k":[0.1,0.1,0.1,1]},"o":{"a":0,"k":100},"r":1},
      {"ty":"tr","a":{"a":0,"k":[0,0]},"p":{"a":0,"k":[0,0]},"s":{"a":0,"k":[100,100]},"r":{"a":0,"k":0},"o":{"a":0,"k":100}}
    ]}]
  }]
}"#;

fn build_sample_pack() -> Vec<u8> {
    let heart = LottieAsset::from_json(HEART_JSON).expect("heart lottie");
    let arrow = LottieAsset::from_json(ARROW_JSON).expect("arrow lottie");

    let heart_flags = detect_animated_icon_flags("heart", &heart, false);
    assert!(heart_flags.has_slots());
    assert!(heart_flags.stateful());
    assert!(!heart_flags.mirror_rtl());

    let arrow_flags = detect_animated_icon_flags("arrow-right", &arrow, false);
    assert!(arrow_flags.mirror_rtl());
    assert!(!arrow_flags.has_slots());
    assert!(!arrow_flags.stateful());

    let mut builder = AnimatedIconPackBuilder::new("signature")
        .license_spdx("MIT")
        .author("NativeView")
        .version("1.0.0");
    builder
        .add_icon("heart", &heart, heart_flags)
        .expect("add heart");
    // Alias sharing identical LottieAsset must deduplicate into one blob slice.
    builder
        .add_icon("favorite", &heart, heart_flags)
        .expect("add favorite alias");
    builder
        .add_icon("arrow-right", &arrow, arrow_flags)
        .expect("add arrow");
    builder.build().expect("build NVAP pack")
}

#[test]
fn nvap_roundtrip_dedup_suggestions_and_corrupt_pack_rejection() {
    let bytes = build_sample_pack();
    let pack = AnimatedIconPack::parse(&bytes).expect("parse NVAP");
    assert_eq!(pack.prefix(), "signature");
    assert_eq!(pack.info().license_spdx, "MIT");
    assert_eq!(pack.info().author, "NativeView");
    assert_eq!(pack.info().version, "1.0.0");
    assert_eq!(pack.len(), 3);

    // Content-hash blob deduplication: `heart` and `favorite` share exact blob slice.
    let e_heart = pack.lookup_name("heart").expect("heart entry");
    let e_fav = pack.lookup_name("favorite").expect("favorite entry");
    assert_eq!(
        (e_heart.word_offset, e_heart.word_len),
        (e_fav.word_offset, e_fav.word_len),
        "identical LottieAssets must deduplicate to a single blob slice"
    );
    assert!(e_heart.flags.has_slots());
    assert!(e_heart.flags.stateful());

    let resolved_arrow = pack.get("signature:arrow-right").expect("arrow");
    assert!(resolved_arrow.mirror_rtl());
    assert_eq!(
        resolved_arrow.asset,
        LottieAsset::from_json(ARROW_JSON).expect("arrow json")
    );

    // Levenshtein typo suggestions.
    assert_eq!(pack.suggest("hert", 3), vec!["heart"]);
    assert_eq!(pack.suggest("arow-right", 3), vec!["arrow-right"]);

    // Duplicate icon rejected by builder.
    let heart = LottieAsset::from_json(HEART_JSON).expect("heart");
    let mut dup = AnimatedIconPackBuilder::new("signature");
    dup.add_icon("heart", &heart, AnimatedIconFlags::NONE)
        .expect("first");
    dup.add_icon("heart", &heart, AnimatedIconFlags::NONE)
        .expect("second");
    assert!(matches!(
        dup.build(),
        Err(AnimatedIconPackBuildError::DuplicateIcon(_))
    ));

    // Tampered payload fails integrity hash.
    let mut tampered = bytes.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    assert_eq!(
        AnimatedIconPack::parse(&tampered).unwrap_err(),
        AnimatedIconPackError::HashMismatch
    );

    // Truncated header & unaligned length fail cleanly.
    assert_eq!(
        AnimatedIconPack::parse(&bytes[..20]).unwrap_err(),
        AnimatedIconPackError::TooShort
    );
    assert_eq!(
        AnimatedIconPack::parse(&bytes[..bytes.len() - 1]).unwrap_err(),
        AnimatedIconPackError::UnalignedLength
    );

    // Bad magic fails cleanly.
    let mut bad_magic = bytes.clone();
    bad_magic[0] = b'X';
    assert!(matches!(
        AnimatedIconPack::parse(&bad_magic),
        Err(AnimatedIconPackError::BadMagic(_))
    ));

    // Re-sealed pack containing a corrupted NVLT blob must fail `InvalidLottieBlob`.
    let mut bad_blob = bytes.clone();
    let blobs_off = pack.header().blobs_offset as usize;
    bad_blob[blobs_off] ^= 0xFF;
    // Recompute pack hash so only `validate_lottie_words` catches the corrupted blob!
    let mut h = nativeview_hash::Xxh64Hasher::new(0);
    h.update(&bad_blob[..48]);
    h.update(&bad_blob[56..]);
    let digest = h.digest();
    bad_blob[48..52].copy_from_slice(&(digest as u32).to_le_bytes());
    bad_blob[52..56].copy_from_slice(&((digest >> 32) as u32).to_le_bytes());
    assert_eq!(
        AnimatedIconPack::parse(&bad_blob).unwrap_err(),
        AnimatedIconPackError::InvalidLottieBlob
    );
}

#[test]
fn static_animated_icon_pack_and_def_are_strictly_zero_alloc() {
    // Positive probe verifying CountingAlloc observes allocations.
    let (_, probe) = measure_allocs(|| std::hint::black_box(vec![1u8; 32]));
    assert!(probe.allocs >= 1, "CountingAlloc must be active");

    let bytes = build_sample_pack();
    let words = AnimatedIconPack::parse(&bytes).expect("parse").to_words();
    let static_words = Box::leak(words.into_boxed_slice());
    let static_pack =
        StaticAnimatedIconPack::from_static_words(static_words, "signature").expect("static pack");

    // Extract one icon's static words to build a compile-time style `AnimatedIconDef`.
    let (heart_words, heart_flags) = static_pack
        .get_words(icon_key("signature:heart"))
        .expect("heart words");
    let def = AnimatedIconDef::from_static_words("signature:heart", heart_words, heart_flags)
        .expect("static def");
    assert!(def.has_slots());
    assert!(def.stateful());
    assert_eq!(def.view().header().slot_count, 2);

    // Warm ResourceStore + NodeStore so internal tables are pre-sized.
    let mut resources = ResourceStore::default();
    let warm_asset = def.to_asset();
    let first_id = resources.intern(&warm_asset);
    assert!(!first_id.is_none());
    let dup = resources.intern(&warm_asset);
    resources.release(dup);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Lottie>(n).asset(Some(&warm_asset));
        tx.commit_into(&mut changes);
        n
    };
    {
        let mut tx = store.tx();
        tx.edit::<Lottie>(node).asset(Some(&warm_asset));
        tx.commit_into(&mut changes);
    }

    // 1. Static `AnimatedIconDef` copy, resolve, view, warm intern, NodeStore commit = 0 allocs.
    let (_, def_stats) = measure_allocs(|| {
        let d2 = def;
        let resolved = d2.resolve();
        assert!(resolved.asset.as_static_words().is_some());
        assert_eq!(d2.view().slot_count(), 2);
        let id = resources.intern(&resolved.asset);
        assert_eq!(id, first_id);
        resources.release(id);

        let mut tx = store.tx();
        tx.edit::<Lottie>(node).asset(Some(&resolved.asset));
        tx.commit_into(&mut changes);
    });
    assert_eq!(
        (def_stats.allocs, def_stats.bytes),
        (0, 0),
        "static AnimatedIconDef lookup/resolve/warm intern/commit must perform 0 heap allocations"
    );

    // 2. Dynamic `StaticAnimatedIconPack` lookup -> static LottieAsset -> warm intern = 0 allocs.
    let (_, pack_stats) = measure_allocs(|| {
        let resolved = static_pack.get("signature:heart").expect("hit");
        assert!(resolved.asset.as_static_words().is_some());
        let id = resources.intern(&resolved.asset);
        assert_eq!(id, first_id);
        resources.release(id);
    });
    assert_eq!(
        (pack_stats.allocs, pack_stats.bytes),
        (0, 0),
        "StaticAnimatedIconPack dynamic lookup + warm intern must perform 0 heap allocations"
    );

    // 3. Borrowed `AnimatedIconPack` lookup + read_words_into with scratch buffer = 0 allocs.
    let borrowed = AnimatedIconPack::parse(&bytes).expect("parse");
    let mut scratch = Vec::with_capacity(256);
    let (_, borrowed_stats) = measure_allocs(|| {
        let entry = borrowed.lookup_id("signature:arrow-right").expect("entry");
        assert!(borrowed.read_words_into(entry, &mut scratch));
        assert!(!scratch.is_empty());
    });
    assert_eq!(
        (borrowed_stats.allocs, borrowed_stats.bytes),
        (0, 0),
        "AnimatedIconPack lookup_id + read_words_into with scratch buffer must perform 0 allocs"
    );

    // 4. `AnimatedIconRegistry` precedence (static def > static pack > owned pack) & memory trim.
    let reg = AnimatedIconRegistry::new();
    reg.mount_pack(OwnedAnimatedIconPack::from_bytes(bytes).expect("owned"));
    assert_eq!(reg.list_pack_names("signature").len(), 3);
    assert_eq!(reg.suggest("signature", "hert", 2), vec!["heart"]);
    assert!(reg.resolve("signature:arrow-right").is_some());

    // Mount static pack -> takes precedence over owned pack (static words!).
    reg.mount_static_pack(static_pack);
    assert!(reg
        .resolve("signature:heart")
        .expect("static pack hit")
        .asset
        .as_static_words()
        .is_some());

    // Register static def with custom flag -> takes highest precedence over static pack.
    let custom_def = AnimatedIconDef::from_static_words(
        "signature:heart",
        heart_words,
        AnimatedIconFlags::MULTICOLOR,
    )
    .expect("custom def");
    reg.register_def(custom_def);
    let hit = reg.resolve("signature:heart").expect("static def hit");
    assert!(hit.multicolor());
    assert!(!hit.stateful());

    // Moderate pressure keeps owned packs; Critical evicts owned packs while keeping static ones.
    let mod_trim = reg.trim_memory(MemoryPressureLevel::Moderate);
    assert_eq!(mod_trim.entries_evicted, 0);
    let crit_trim = reg.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(crit_trim.entries_evicted, 1);
    assert!(crit_trim.bytes_freed > 0);
    assert!(reg.resolve("signature:heart").is_some());
    assert!(reg.resolve("signature:arrow-right").is_some());

    // Static packs also power `list_pack_names` and `suggest` even after owned packs are evicted!
    let static_names = reg.list_pack_names("signature");
    assert_eq!(static_names.len(), 3);
    assert!(static_names.iter().any(|n| n == "heart"));
    assert_eq!(reg.suggest("signature", "hert", 2), vec!["heart"]);

    // `from_static_words_const` accepts matching prefix and rejects mismatched prefix.
    let const_pack = StaticAnimatedIconPack::from_static_words_const(static_words, "signature");
    assert_eq!(const_pack.prefix(), "signature");
    assert!(const_pack.get("signature:heart").is_some());
    let mismatch = std::panic::catch_unwind(|| {
        let _ = StaticAnimatedIconPack::from_static_words_const(static_words, "wrong");
    });
    assert!(mismatch.is_err(), "mismatched prefix must panic in from_static_words_const");
}
