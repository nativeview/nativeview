//! Release-cohort pinning, README install-snippet parity, and offline staged-registry
//! sibling-skew verification (R1).

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;
use std::sync::Arc;
use std::thread;

use flate2::write::GzEncoder;
use flate2::Compression;
use nativeview_repo_tools::release::{crates, manifests};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::common::{get, nv_repo, put, repo_root, script, tmp, NV_REPO};

struct StagedCrate {
    name: String,
    vers: String,
    deps: Vec<Value>,
    tarball: Vec<u8>,
    cksum: String,
}

fn package_crate(name: &str, vers: &str, cargo_toml: &str, lib_rs: &str, deps: Vec<Value>) -> StagedCrate {
    let prefix = format!("{name}-{vers}");
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    {
        let mut tar = tar::Builder::new(&mut gz);
        for (rel, body) in [("Cargo.toml", cargo_toml), ("src/lib.rs", lib_rs)] {
            let bytes = body.as_bytes();
            let mut header = tar::Header::new_gnu();
            header.set_size(bytes.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, format!("{prefix}/{rel}"), bytes)
                .expect("append tarball entry");
        }
        tar.finish().expect("finish tarball");
    }
    let tarball = gz.finish().expect("finish gzip");
    let cksum: String = Sha256::digest(&tarball)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    StagedCrate {
        name: name.to_owned(),
        vers: vers.to_owned(),
        deps,
        tarball,
        cksum,
    }
}

fn sparse_index_rel(name: &str) -> String {
    let mut lower = name.to_owned();
    lower.make_ascii_lowercase();
    match lower.len() {
        1 => format!("1/{lower}"),
        2 => format!("2/{lower}"),
        3 => format!("3/{}/{lower}", &lower[..1]),
        _ => format!("{}/{}/{lower}", &lower[..2], &lower[2..4]),
    }
}

/// Minimal in-process Cargo sparse registry HTTP server (zero external network access).
struct StagedRegistry {
    port: u16,
}

impl StagedRegistry {
    fn start(crates_list: Vec<StagedCrate>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind localhost registry");
        let port = listener.local_addr().expect("local_addr").port();

        let mut routes: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::new();
        let config = json!({
            "dl": format!("http://127.0.0.1:{port}/dl/{{crate}}/{{version}}/download")
        })
        .to_string();
        routes.insert("/index/config.json".to_owned(), ("application/json".to_owned(), config.into_bytes()));

        let mut index_lines: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for c in crates_list {
            let line = json!({
                "name": c.name,
                "vers": c.vers,
                "deps": c.deps,
                "cksum": c.cksum,
                "features": {},
                "yanked": false,
            })
            .to_string();
            index_lines
                .entry(format!("/index/{}", sparse_index_rel(&c.name)))
                .or_default()
                .push(line);
            routes.insert(
                format!("/dl/{}/{}/download", c.name, c.vers),
                ("application/octet-stream".to_owned(), c.tarball),
            );
        }
        for (path, lines) in index_lines {
            let body = format!("{}\n", lines.join("\n"));
            routes.insert(path, ("text/plain".to_owned(), body.into_bytes()));
        }

        let routes = Arc::new(routes);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let routes = Arc::clone(&routes);
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).is_err() {
                        return;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("").to_owned();
                    loop {
                        let mut hdr = String::new();
                        if reader.read_line(&mut hdr).is_err() || hdr.trim().is_empty() {
                            break;
                        }
                    }
                    let mut out = reader.into_inner();
                    if let Some((ct, body)) = routes.get(&path) {
                        let _ = write!(
                            out,
                            "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = out.write_all(body);
                    } else {
                        let _ = write!(
                            out,
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                });
            }
        });
        Self { port }
    }

    fn sparse_url(&self) -> String {
        format!("sparse+http://127.0.0.1:{}/index/", self.port)
    }
}

fn index_dep(name: &str, req: &str) -> Value {
    json!({
        "name": name,
        "req": req,
        "features": [],
        "optional": false,
        "default_features": true,
        "target": null,
        "kind": "normal",
    })
}

#[test]
fn live_workspace_internal_edges_use_exact_cohort_pins() {
    let root = repo_root();
    let ws_ver = manifests::cargo_workspace_version(&get(&root, "Cargo.toml")).expect("workspace version");
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(&root)
        .output()
        .expect("cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta = String::from_utf8(out.stdout).expect("utf8 metadata");
    let checked = crates::check_exact_internal_pins(&meta, Some(&ws_ver))
        .expect("all publishable internal edges must pin exact =version");
    assert!(
        checked > 200,
        "expected >200 verified publishable internal cohort edges, got {checked}"
    );
}

#[test]
fn live_workspace_publish_layers_succeed_without_unpublishable_dependencies() {
    let root = repo_root();
    let ws_ver = manifests::cargo_workspace_version(&get(&root, "Cargo.toml")).expect("workspace version");
    let out = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(&root)
        .output()
        .expect("cargo metadata");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta = String::from_utf8(out.stdout).expect("utf8 metadata");
    let layers = crates::layers(&meta, Some(&ws_ver))
        .expect("publishable workspace crate graph must be acyclic, exact-pinned, and free of publish = false deps");
    assert!(!layers.is_empty(), "expected non-empty publish layers");
    let all_crates: std::collections::BTreeSet<&str> =
        layers.iter().flat_map(|layer| layer.iter().map(String::as_str)).collect();
    for expected in [
        "nativeview",
        "nativeview-hybrid-web",
        "nativeview-accessibility-web",
        "nativeview-image-web",
        "nativeview-linking-web",
        "nativeview-motion-web",
        "nativeview-svg-web",
        "nativeview-svg-macros",
    ] {
        assert!(
            all_crates.contains(expected),
            "expected {expected} to appear in publishable crate layers"
        );
    }
}

#[test]
fn readme_install_snippets_and_smoke_dry_run_match_workspace_version() {
    let root = repo_root();
    let ws_ver = manifests::cargo_workspace_version(&get(&root, "Cargo.toml")).expect("workspace version");

    for rel in manifests::README_SNIPPET_FILES {
        let text = get(&root, rel);
        let parsed = manifests::readme_install_version(&text);
        assert_eq!(
            parsed.as_deref(),
            Some(ws_ver.as_str()),
            "{rel} must pin exact `nativeview = {{ version = \"={ws_ver}\", ... }}`, got {parsed:?}"
        );
    }

    let check = nv_repo(
        &[
            "release",
            "check-versions",
            "--version",
            &ws_ver,
            "--repo-root",
            root.to_str().expect("utf8"),
            "--strict",
        ],
        None,
    );
    assert_eq!(check.code, 0, "strict check-versions failed:\n{}", check.all());

    let smoke = script(
        "scripts/smoke-release.sh",
        &["--version", &ws_ver, "--channel", "crates", "--dry-run"],
        &[("NV_REPO_TOOL", NV_REPO)],
    );
    assert_eq!(smoke.code, 0, "smoke-release dry-run failed:\n{}", smoke.all());
    assert!(
        smoke.stdout.contains(&format!("={ws_ver}")),
        "smoke-release dry-run should reference exact pin ={ws_ver}:\n{}",
        smoke.stdout
    );
}

#[test]
fn staged_sparse_registry_blocks_sibling_skew_with_exact_pins_and_reproduces_loose_pin_failure() {
    // Models the exact R1 failure mode:
    // - `nv-demo-tables 0.1.0-rc.1` has `VisualSnapshot { pub alpha: f32 }`
    // - `nv-demo-tables 0.1.0` adds a breaking field `pub blur_radius: f32`
    // - `nv-demo-motion-pinned 0.1.0-rc.1` pins `nv-demo-tables = "=0.1.0-rc.1"` -> compiles cleanly
    // - `nv-demo-motion-loose 0.1.0-rc.1` uses loose `nv-demo-tables = "0.1.0-rc.1"` -> resolves 0.1.0 & fails E0063
    let tables_rc = package_crate(
        "nv-demo-tables",
        "0.1.0-rc.1",
        "[package]\nname = \"nv-demo-tables\"\nversion = \"0.1.0-rc.1\"\nedition = \"2024\"\n",
        "pub struct VisualSnapshot { pub alpha: f32 }\n",
        vec![],
    );
    let tables_newer = package_crate(
        "nv-demo-tables",
        "0.1.0",
        "[package]\nname = \"nv-demo-tables\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
        "pub struct VisualSnapshot { pub alpha: f32, pub blur_radius: f32 }\n",
        vec![],
    );
    let motion_lib = "pub fn snap() -> nv_demo_tables::VisualSnapshot { nv_demo_tables::VisualSnapshot { alpha: 1.0 } }\n";
    let motion_pinned = package_crate(
        "nv-demo-motion-pinned",
        "0.1.0-rc.1",
        "[package]\nname = \"nv-demo-motion-pinned\"\nversion = \"0.1.0-rc.1\"\nedition = \"2024\"\n[dependencies]\nnv-demo-tables = { version = \"=0.1.0-rc.1\", registry = \"staged\" }\n",
        motion_lib,
        vec![index_dep("nv-demo-tables", "=0.1.0-rc.1")],
    );
    let motion_loose = package_crate(
        "nv-demo-motion-loose",
        "0.1.0-rc.1",
        "[package]\nname = \"nv-demo-motion-loose\"\nversion = \"0.1.0-rc.1\"\nedition = \"2024\"\n[dependencies]\nnv-demo-tables = { version = \"0.1.0-rc.1\", registry = \"staged\" }\n",
        motion_lib,
        vec![index_dep("nv-demo-tables", "^0.1.0-rc.1")],
    );
    let facade_pinned = package_crate(
        "nv-demo-facade",
        "0.1.0-rc.1",
        "[package]\nname = \"nv-demo-facade\"\nversion = \"0.1.0-rc.1\"\nedition = \"2024\"\n[dependencies]\nnv-demo-motion-pinned = { version = \"=0.1.0-rc.1\", registry = \"staged\" }\n",
        "pub fn alpha() -> f32 { nv_demo_motion_pinned::snap().alpha }\n",
        vec![index_dep("nv-demo-motion-pinned", "=0.1.0-rc.1")],
    );

    let registry = StagedRegistry::start(vec![
        tables_rc,
        tables_newer,
        motion_pinned,
        motion_loose,
        facade_pinned,
    ]);
    let cargo_home = tmp();

    let run_consumer = |name: &str, dep_crate: &str, main_rs: &str| {
        let dir = tmp();
        put(
            dir.path(),
            ".cargo/config.toml",
            format!(
                "[registries.staged]\nindex = \"{}\"\n",
                registry.sparse_url()
            ),
        );
        put(
            dir.path(),
            "Cargo.toml",
            format!(
                "[workspace]\n\n[package]\nname = \"{name}\"\nversion = \"0.0.1\"\nedition = \"2024\"\n\n[dependencies]\n{dep_crate} = {{ version = \"=0.1.0-rc.1\", registry = \"staged\" }}\n"
            ),
        );
        put(dir.path(), "src/main.rs", main_rs);
        let out = Command::new(env!("CARGO"))
            .arg("check")
            .current_dir(dir.path())
            .env("CARGO_HOME", cargo_home.path())
            .output()
            .expect("spawn cargo check");
        let lock = std::fs::read_to_string(dir.path().join("Cargo.lock")).unwrap_or_default();
        (out, lock)
    };

    // 1. Exact cohort pins resolve `nv-demo-tables 0.1.0-rc.1` even with `0.1.0` published in the
    //    same registry, and compile cleanly from an empty consumer with no seeded Cargo.lock.
    let (pinned_out, pinned_lock) = run_consumer(
        "consumer-pinned",
        "nv-demo-facade",
        "fn main() { let _ = nv_demo_facade::alpha(); }\n",
    );
    assert!(
        pinned_out.status.success(),
        "exact-pinned cohort must compile cleanly despite newer sibling 0.1.0:\n{}\nlock:\n{pinned_lock}",
        String::from_utf8_lossy(&pinned_out.stderr)
    );
    assert!(
        pinned_lock.contains("name = \"nv-demo-tables\"\nversion = \"0.1.0-rc.1\""),
        "exact pin must lock nv-demo-tables to 0.1.0-rc.1:\n{pinned_lock}"
    );
    assert!(
        !pinned_lock.contains("name = \"nv-demo-tables\"\nversion = \"0.1.0\""),
        "exact pin must not resolve newer sibling 0.1.0:\n{pinned_lock}"
    );

    // 2. Control: a loose prerelease requirement on the internal edge resolves `nv-demo-tables 0.1.0`
    //    and reproduces the exact E0063 field-mismatch failure from R1.
    let (loose_out, loose_lock) = run_consumer(
        "consumer-loose",
        "nv-demo-motion-loose",
        "fn main() { let _ = nv_demo_motion_loose::snap(); }\n",
    );
    assert!(
        !loose_out.status.success(),
        "control negative case with loose internal req must fail under sibling skew"
    );
    assert!(
        loose_lock.contains("name = \"nv-demo-tables\"\nversion = \"0.1.0\""),
        "control case should demonstrate Cargo selecting newer sibling 0.1.0:\n{loose_lock}"
    );
    let loose_err = String::from_utf8_lossy(&loose_out.stderr);
    assert!(
        loose_err.contains("E0063") && loose_err.contains("blur_radius"),
        "expected E0063 missing field `blur_radius`, got:\n{loose_err}"
    );
}
