//! `release homebrew`: renders `Formula/nativeview.rb` from a release `SHA256SUMS.txt`.

use std::collections::BTreeMap;
use std::path::Path;

use super::RELEASE_BASE_URL;
use crate::util::{fail, is_semver, parse_checksums, read, write_atomic, Res};

const TRIPLES: [&str; 4] =
    ["aarch64-apple-darwin", "x86_64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu"];

/// The CLI archive of a triple (`.tar.xz`, else `.tar.gz`) and its digest.
fn archive<'a>(sums: &'a BTreeMap<String, String>, version: &str, triple: &str) -> Option<(String, &'a str)> {
    [".tar.xz", ".tar.gz"].iter().find_map(|ext| {
        let name = format!("nv-v{version}-{triple}{ext}");
        sums.get(&name).map(|sha| (name, sha.as_str()))
    })
}

pub fn render(version: &str, sums: &BTreeMap<String, String>, base_url: &str) -> Res<String> {
    let mut resolved = Vec::new();
    let mut missing = Vec::new();
    for triple in TRIPLES {
        match archive(sums, version, triple) {
            Some(a) => resolved.push(a),
            None => missing.push(format!("nv-v{version}-{triple}.tar.{{xz,gz}}")),
        }
    }
    if !missing.is_empty() {
        return fail(format!("missing required CLI archive checksum(s) in SHA256SUMS.txt: {}", missing.join(", ")));
    }
    let base = base_url.trim_end_matches('/');
    let block = |i: usize| {
        let (file, sha) = &resolved[i];
        format!("      url \"{base}/v{version}/{file}\"\n      sha256 \"{sha}\"\n")
    };
    Ok(format!(
        r##"# typed: false
# frozen_string_literal: true

class Nativeview < Formula
  desc "NativeView CLI — build, preview, and package native cross-platform UI apps from Rust"
  homepage "https://github.com/nativeview/nativeview"
  version "{version}"
  license any_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
{}    end

    on_intel do
{}    end
  end

  on_linux do
    on_arm do
{}    end

    on_intel do
{}    end
  end

  def install
    bin.install "nv"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/nv --version")
  end
end
"##,
        block(0),
        block(1),
        block(2),
        block(3)
    ))
}

/// `release homebrew`: writes only when the rendered formula differs.
pub fn run(version: &str, checksums: &Path, out: &Path, base_url: Option<&str>) -> Res<()> {
    if !is_semver(version) {
        return fail(format!("invalid semver --version '{version}'"));
    }
    if !checksums.is_file() {
        return fail(format!("checksums file not found: {}", checksums.display()));
    }
    let sums = parse_checksums(&read(checksums)?, &checksums.display().to_string(), true)?;
    let rendered = render(version, &sums, base_url.unwrap_or(RELEASE_BASE_URL))?;
    let state = if read(out).is_ok_and(|cur| cur == rendered) {
        "up-to-date"
    } else {
        write_atomic(out, &rendered)?;
        "updated"
    };
    println!("Homebrew formula {} ({state}, v{version})", out.display());
    Ok(())
}
