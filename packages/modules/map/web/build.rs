//! Package MapLibre as a lazy same-origin wasm-bindgen resource.
//! Download only on a WebAssembly build and verify the npm archive before extracting any member.
use sha2::{Digest, Sha256};
use std::{env, fs, path::PathBuf, process::Command};

const ARCHIVE: &str = "https://registry.npmjs.org/maplibre-gl/-/maplibre-gl-5.15.0.tgz";
const DIGEST: &str = "e57623fcb06d604112727518ec8ed8bfd9f882f867481145e52249f4ffbba701";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MAPLIBRE_GL_ARCHIVE");
    if env::var("TARGET").unwrap() != "wasm32-unknown-unknown" {
        return;
    }
    println!("cargo:rerun-if-env-changed=PMTILES_ARCHIVE");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let member = archive(ARCHIVE, DIGEST, "MAPLIBRE_GL_ARCHIVE");
    let pm = archive(
        "https://registry.npmjs.org/pmtiles/-/pmtiles-4.5.0.tgz",
        "23ae7c575578ad24cd579377d69c46550631da219e6f179997ec2cf3b8c937e5",
        "PMTILES_ARCHIVE",
    );
    let reader = pm("dist/pmtiles.js");
    let notices = include_str!("THIRD_PARTY.txt");
    println!("cargo:rerun-if-changed=THIRD_PARTY.txt");
    let license = member("LICENSE.txt");
    let css = member("dist/maplibre-gl.css");
    let js = member("dist/maplibre-gl.js");
    for (name, script) in [
        (
            "renderer",
            format!("/*{license}*/\n{js}\nglobalThis.maplibregl.nvStyle={css:?};"),
        ),
        ("reader", format!("/*{notices}*/\n{reader}")),
    ] {
        fs::write(
            out.join(format!("{name}.rs")),
            format!("wasm_bindgen::link_to!(inline_js={script:?})"),
        )
        .unwrap();
    }
}

fn archive(url: &str, digest_hex: &str, variable: &str) -> impl Fn(&str) -> String {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let path = if let Some(source) = env::var_os(variable) {
        let path = PathBuf::from(source);
        println!("cargo:rerun-if-changed={}", path.display());
        path
    } else {
        let file = out.join(digest_hex);
        if !file.exists() {
            let download = out.join("download.tgz");
            let status = Command::new("curl")
                .args(["--fail", "--silent", "--show-error", "--retry", "3", "-o"])
                .arg(&download)
                .arg(url)
                .status()
                .expect("curl is needed to retrieve MapLibre");
            assert!(
                status.success(),
                "Could not fetch MapLibre. Supply {variable} for an offline build."
            );
            fs::rename(download, &file).unwrap();
        }
        file
    };
    let digest = Sha256::digest(fs::read(&path).unwrap());
    assert_eq!(
        digest
            .iter()
            .fold(String::with_capacity(64), |mut output, byte| {
                use std::fmt::Write;
                write!(output, "{byte:02x}").unwrap();
                output
            }),
        digest_hex,
        "Unexpected MapLibre GL JS archive"
    );
    move |name: &str| {
        let output = Command::new("tar")
            .arg("-xOzf")
            .arg(&path)
            .arg(format!("package/{name}"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "Missing {name} in MapLibre archive"
        );
        String::from_utf8(output.stdout).unwrap()
    }
}
