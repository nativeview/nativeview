//! A packed bundle shaped like a real `nv build --release -t web` output.

use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord, DictionaryRecord};

fn record(path: &str, hash: &str, raw: u64, br: u64) -> AssetRecord {
    AssetRecord {
        path: path.to_owned(),
        hash: hash.to_owned(),
        raw_bytes: raw,
        gz_bytes: Some(br + br / 4),
        br_bytes: Some(br),
        integrity: None,
    }
}

pub fn bundle() -> AssetManifest {
    AssetManifest {
        chunks: vec![
            record("assets/router.77889900aabb.js", "77889900aabb", 9_000, 2_800),
            record("assets/docs.0011aabbccdd.js", "0011aabbccdd", 14_000, 4_100),
        ],
        wasm: Some(record("assets/app.aabbccddeeff.wasm", "aabbccddeeff", 1_900_000, 520_000)),
        dictionaries: (0..4u8)
            .map(|i| DictionaryRecord {
                dict_sha256: format!("{i:x}").repeat(64),
                dcb_path: format!("assets/app.aabbccddeeff.{i:x}{i:x}{i:x}{i:x}.dcb"),
                dcb_bytes: 40_000,
            })
            .collect(),
        ..AssetManifest::new(record("assets/app.112233445566.js", "112233445566", 48_000, 12_000))
    }
}
