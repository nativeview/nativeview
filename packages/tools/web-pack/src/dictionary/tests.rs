use super::*;
use crate::cache::{BuildCache, CacheStats};
use crate::compress::compress_brotli;

/// Generates a deterministic pseudo-random binary resembling a compiled WASM payload so
/// standalone Brotli cannot trivially compress it via repetition, while a slightly modified
/// v2 version compresses dramatically smaller with v1 as an RFC 9842 dictionary.
fn synthetic_wasm_binary(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
    let mut state = seed;
    while out.len() < len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        out.push((state >> 56) as u8);
    }
    out
}

#[test]
fn dcb_round_trip_validates_rfc9842_header_and_achieves_large_delta_savings() {
    let v1 = synthetic_wasm_binary(64 * 1024, 0xA1B2_C3D4_E5F6_0708);
    let mut v2 = v1.clone();
    for (idx, b) in v2[20_000..21_024].iter_mut().enumerate() {
        *b = b.wrapping_add((idx as u8).wrapping_mul(17).wrapping_add(3));
    }

    let (dcb, dict_hex) = encode_dcb(&v2, &v1, 11).expect("encode dcb");
    assert_eq!(&dcb[..4], &DCB_MAGIC);
    assert_eq!(&dcb[4..36], &sha256_bytes(&v1));
    assert_eq!(dict_hex, sha256_hex(&v1));

    let decoded = decode_dcb(&dcb, &v1).expect("decode dcb");
    assert_eq!(decoded, v2, "RFC 9842 .dcb round-trip must be bit-exact");
    assert!(decode_dcb(&dcb, &v2).is_err());

    let standalone_br = compress_brotli(&v2, 11).expect("standalone br");
    assert!(
        dcb.len() * 5 < standalone_br.len(),
        "expected massive .dcb delta savings: dcb={} bytes vs standalone br={} bytes",
        dcb.len(),
        standalone_br.len()
    );
}

#[test]
fn available_dictionary_header_roundtrips_rfc8941_byte_sequence() {
    let dict = b"dictionary-bytes-v1";
    let header = available_dictionary_header(dict);
    assert!(header.starts_with(':') && header.ends_with(':'));
    let parsed = parse_available_dictionary_header(&header).expect("parse header");
    assert_eq!(parsed, sha256_hex(dict));
    assert_eq!(
        parse_available_dictionary_header(&sha256_hex(dict)),
        Some(sha256_hex(dict))
    );
    assert_eq!(
        parse_available_dictionary_header(&format!("{header};foo=bar;flag;q=\"a;b\"")),
        Some(sha256_hex(dict))
    );
    let inner = &header[1..header.len() - 1];
    assert!(parse_available_dictionary_header(&format!(": {inner}:")).is_none());
    assert!(parse_available_dictionary_header(&format!(":{inner} :")).is_none());
    assert!(
        parse_available_dictionary_header(&format!(":{} {}:", &inner[..4], &inner[4..])).is_none()
    );
    assert!(parse_available_dictionary_header(&format!("{header}, {header}")).is_none());
    assert!(parse_available_dictionary_header(&format!("{header} trailing")).is_none());
    assert!(parse_available_dictionary_header(":not-valid-base64:").is_none());
    assert_eq!(effective_dcb_lgwin(1024), 22);
    assert_eq!(effective_dcb_lgwin((1 << 22) - 16), 22);
    assert_eq!(effective_dcb_lgwin((1 << 22) + 1), 23);
    assert_eq!(effective_dcb_lgwin((1 << 23) + 1), 24);
    assert_eq!(effective_dcb_lgwin(64 * 1024 * 1024), 24);
}

#[test]
fn history_directory_generates_deltas_prunes_oldest_and_uses_step_cache() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let history_dir = tmp.path().join("history");
    let out_dir = tmp.path().join("dist");
    let cache = BuildCache::new(tmp.path().join("cache"));

    let opts = DictionaryOptions {
        history_dir: history_dir.clone(),
        max_history: 2,
        quality: 6,
    };

    let v1 = synthetic_wasm_binary(8192, 1);
    let mut v2 = v1.clone();
    v2[1000] ^= 0xff;
    let mut v3 = v2.clone();
    v3[2000] ^= 0xff;

    let mut stats = CacheStats::default();
    let mut build = |wasm: &[u8], hash: &str| {
        let mut writer =
            AssetWriter::new(&out_dir, "assets", true, false, Some(&cache), &mut stats);
        let history = DictionaryHistory::open(&opts).expect("history");
        let records = history.emit_deltas(wasm, "app", hash, &mut writer).expect("deltas");
        history.record(wasm).expect("record");
        records
    };
    assert!(build(&v1, "111111111111").is_empty());
    let r2 = build(&v2, "222222222222");
    assert_eq!(r2.len(), 1);
    assert_eq!(r2[0].dict_sha256, sha256_hex(&v1));
    let dcb_disk = fs::read(out_dir.join(&r2[0].dcb_path)).expect("read dcb");
    assert_eq!(decode_dcb(&dcb_disk, &v1).expect("decode"), v2);
    assert_eq!(build(&v2, "222222222222"), r2);
    assert_eq!(build(&v3, "333333333333").len(), 2);
    assert_eq!((stats.dcb_misses, stats.dcb_hits), (3, 1));
    let remaining_wasm = fs::read_dir(&history_dir)
        .expect("read history")
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("wasm"))
        .count();
    assert_eq!(remaining_wasm, 2, "history must be pruned to max_history=2");
}

#[test]
fn history_reads_nothing_for_a_missing_directory_and_reports_an_unusable_one() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let missing = DictionaryOptions::new(tmp.path().join("missing"));
    assert!(DictionaryHistory::open(&missing).expect("empty").entries.is_empty());
    assert!(!missing.history_dir.exists(), "only a recorded build creates the directory");

    let file = tmp.path().join("file");
    fs::write(&file, b"x").expect("file");
    assert!(DictionaryHistory::open(&DictionaryOptions::new(file.clone())).is_err());
    let blocked = DictionaryHistory { opts: DictionaryOptions::new(file), entries: Vec::new() };
    assert!(blocked.record(b"wasm").is_err());
}

#[test]
fn concurrent_builds_share_one_history() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let opts = DictionaryOptions { max_history: 2, ..DictionaryOptions::new(tmp.path().into()) };
    std::thread::scope(|scope| {
        for thread in 0..16u64 {
            let opts = &opts;
            scope.spawn(move || {
                for round in 0..20 {
                    let history = DictionaryHistory::open(opts).expect("open");
                    let wasm = synthetic_wasm_binary(256, thread * 100 + round);
                    history.record(&wasm).expect("record");
                }
            });
        }
    });
    let last = DictionaryHistory::open(&opts).expect("open");
    last.record(&synthetic_wasm_binary(256, 9999)).expect("record");
    assert_eq!(DictionaryHistory::open(&opts).expect("open").entries.len(), 2);
}
