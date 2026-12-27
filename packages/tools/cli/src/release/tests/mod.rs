//! Shared test fixtures for `nv release` contract tests.

mod compliance;
mod pipeline;
mod remediation;
mod wave_d2;
mod wave_e2;
mod wave_f2;

use std::fs;
use std::path::Path;

use super::{sha256_file_hex, ReleasePackageArtifact};

pub(super) fn synthetic_binary(seed: u8, size: usize, edits: &[(usize, u8)]) -> Vec<u8> {
    let mut data = vec![0u8; size];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15 ^ u64::from(seed);
    for (i, b) in data.iter_mut().enumerate() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        *b = ((state >> 32) ^ (i as u64)) as u8;
    }
    for &(offset, val) in edits {
        if offset < data.len() {
            data[offset] = val;
        }
    }
    data
}

pub(super) fn minimal_valid_wasm(tag: u8) -> Vec<u8> {
    vec![0x00, b'a', b's', b'm', 0x01, 0x00, 0x00, 0x00, 0x00, 0x04, 0x02, b'n', b'v', tag]
}

pub(super) fn write_artifact(
    dir: &Path,
    filename: &str,
    format: &str,
    target: &str,
    arch: &str,
    bytes: &[u8],
) -> ReleasePackageArtifact {
    fs::create_dir_all(dir).expect("create dir");
    let path = dir.join(filename);
    fs::write(&path, bytes).expect("write artifact");
    let (sha256, size_bytes) = sha256_file_hex(&path).expect("sha256");
    ReleasePackageArtifact {
        format: format.to_owned(),
        target: target.to_owned(),
        arch: arch.to_owned(),
        path: Some(path),
        filename: filename.to_owned(),
        sha256,
        size_bytes,
        signed: false,
        signature_path: None,
        content_type: Some("application/octet-stream".to_owned()),
        msix_identity: None,
    }
}
