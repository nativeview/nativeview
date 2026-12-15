//! Version parity, crates.io layering / OIDC / pacing, npm tarball hygiene and kit staging, pub.dev
//! helpers and the release smoke script.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::common::{get, nv_repo, put, script, tmp, Run, NV_REPO};
use nativeview_repo_tools::release::manifests;
use serde_json::{json, Value};

fn s(p: &Path) -> &str {
    p.to_str().expect("utf8")
}

// ---------------------------------------------------------------- check-versions

fn versions_repo(root: &Path, v: &str) {
    put(root, "Cargo.toml", format!("[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"{v}\"\n"));
    for rel in manifests::WAVE1_NPM_MANIFESTS {
        put(root, rel, json!({ "name": "@nativeview/test", "version": v }).to_string());
    }
    put(root, "gradle/gradle.properties", format!("nativeviewVersion={v}\n"));
    for rel in manifests::WAVE1_PUB_MANIFESTS {
        put(root, rel, format!("name: nativeview_test\nversion: {v}\n"));
    }
    for rel in manifests::PODSPEC_MANIFESTS {
        put(root, rel, format!("Pod::Spec.new do |s|\n  s.version = '{v}'\nend\n"));
    }
}

fn check_versions(root: Option<&Path>, v: &str, strict: bool) -> Run {
    let mut a = vec!["release", "check-versions", "--version", v];
    if let Some(r) = root {
        a.extend(["--repo-root", s(r)]);
    }
    if strict {
        a.push("--strict");
    }
    nv_repo(&a, None)
}

#[test]
fn check_versions_passes_on_matching_fixture() {
    let d = tmp();
    versions_repo(d.path(), "0.1.0-rc.1");
    let r = check_versions(Some(d.path()), "0.1.0-rc.1", true);
    assert_eq!(r.code, 0, "{}", r.all());
    assert!(r.stdout.contains("PASSED"));
}

#[test]
fn check_versions_catches_mismatches_with_diff_table() {
    let d = tmp();
    let root = d.path();
    versions_repo(root, "0.1.0");
    put(root, "hosts/web-kit/package.json", json!({ "name": "@nativeview/web", "version": "0.0.9" }).to_string());
    put(root, "gradle/gradle.properties", "nativeviewVersion=0.2.0\n");
    put(root, "packages/core/host-dart/pubspec.yaml", "name: nativeview_host\nversion: 0.1.1\n");
    put(root, manifests::PODSPEC_MANIFESTS[0], "Pod::Spec.new do |s|\n  s.version = '0.9.9'\nend\n");
    let r = check_versions(Some(root), "0.1.0", false);
    assert_eq!(r.code, 1);
    for needle in [
        "MISMATCH",
        "hosts/web-kit/package.json",
        "gradle/gradle.properties",
        "packages/core/host-dart/pubspec.yaml",
        manifests::PODSPEC_MANIFESTS[0],
    ] {
        assert!(r.stderr.contains(needle), "{needle} not in:\n{}", r.stderr);
    }
}

#[test]
fn check_versions_rejects_invalid_semver() {
    for bad in ["v0.1.0", "0.1", "01.2.3", "not-a-version"] {
        assert_eq!(check_versions(None, bad, false).code, 2, "expected exit 2 for {bad:?}");
    }
}

#[test]
fn check_versions_strict_fails_on_missing_wave1_manifests() {
    let d = tmp();
    put(d.path(), "Cargo.toml", "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.1.0\"\n");
    let r = check_versions(Some(d.path()), "0.1.0", true);
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("MISSING"), "{}", r.stderr);
}

#[test]
fn check_versions_validates_gradle_property_get_or_else() {
    let d = tmp();
    let root = d.path();
    versions_repo(root, "0.1.0");
    put(root, "gradle/publish-settings.gradle.kts", "val wave1Artifacts = linkedMapOf(\n    \"nativeview-svg-android\" to \"packages/modules/svg/android\",\n)\n");
    put(root, "gradle/publish-build.gradle.kts", "val nvVersion = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"0.1.0\")\n");
    let svg = "packages/modules/svg/android/build.gradle.kts";
    put(root, svg, "version = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"0.1.0\")\n");
    let ok = check_versions(Some(root), "0.1.0", true);
    assert_eq!(ok.code, 0, "{}", ok.all());
    assert!(ok.stdout.contains(svg));
    put(root, svg, "version = providers.gradleProperty(\"nativeviewVersion\").getOrElse(\"0.0.9\")\n");
    let bad = check_versions(Some(root), "0.1.0", true);
    assert_eq!(bad.code, 1);
    assert!(bad.stderr.contains(svg));
}

// ---------------------------------------------------------------- crates.io

fn pkg(id: &str, publish: Value, deps: Value) -> Value {
    json!({ "id": format!("id-{id}"), "name": format!("nativeview-{id}"), "version": "0.1.0", "publish": publish, "dependencies": deps })
}

fn metadata(pkgs: Vec<Value>) -> String {
    let members: Vec<Value> = pkgs.iter().map(|p| p["id"].clone()).collect();
    json!({ "workspace_members": members, "packages": pkgs }).to_string()
}

fn layers(meta: &str, version: Option<&str>) -> Run {
    let mut a = vec!["crates", "layers"];
    if let Some(v) = version {
        a.extend(["--version", v]);
    }
    nv_repo(&a, Some(meta))
}

#[test]
fn crates_layers_diamond_ignores_path_only_dev_deps_and_unpublished_crates() {
    let meta = metadata(vec![
        // Path-only dev-deps (stripped on publish) may cycle back or point at unpublished crates.
        pkg(
            "a",
            Value::Null,
            json!([{ "name": "nativeview-d", "kind": "dev", "req": "*" }, { "name": "nativeview-internal", "kind": "dev", "req": "*" }]),
        ),
        pkg("b", json!(["crates-io"]), json!([{ "name": "nativeview-a", "kind": null, "req": "=0.1.0" }])),
        pkg("c", Value::Null, json!([{ "name": "nativeview-a", "kind": "build", "req": "=0.1.0" }])),
        pkg("d", Value::Null, json!([{ "name": "nativeview-b", "kind": null, "req": "=0.1.0" }, { "name": "nativeview-c", "kind": null, "req": "=0.1.0" }])),
        pkg("internal", json!([]), json!([{ "name": "nativeview-d", "kind": null, "req": "=0.1.0" }])),
    ]);
    let r = layers(&meta, Some("0.1.0"));
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, "nativeview-a\nnativeview-b nativeview-c\nnativeview-d\n");
}

#[test]
fn crates_layers_versioned_dev_dep_is_published_first() {
    // A `{ version, path }` dev-dependency stays in the published manifest.
    let meta = metadata(vec![
        pkg("m", Value::Null, json!([{ "name": "nativeview-e", "kind": "dev", "req": "=0.1.0" }])),
        pkg("e", Value::Null, json!([])),
    ]);
    let r = layers(&meta, None);
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert_eq!(r.stdout, "nativeview-e\nnativeview-m\n");
}

#[test]
fn crates_layers_rejects_unpinned_internal_edges() {
    let meta = metadata(vec![
        pkg("a", Value::Null, json!([])),
        pkg("b", Value::Null, json!([{ "name": "nativeview-a", "kind": null, "req": "^0.1.0" }])),
    ]);
    let r = layers(&meta, Some("0.1.0"));
    assert_eq!(r.code, 1);
    assert!(
        r.stderr.contains("non-exact internal dependency")
            && r.stderr.contains("nativeview-b --(normal)--> nativeview-a")
            && r.stderr.contains("=0.1.0"),
        "{}",
        r.stderr
    );
}

#[test]
fn crates_layers_versioned_dev_dep_on_unpublished_crate_fails() {
    let meta = metadata(vec![
        pkg("m", Value::Null, json!([{ "name": "nativeview-internal", "kind": "dev", "req": "^0.1.0" }])),
        pkg("internal", json!([]), json!([])),
    ]);
    let r = layers(&meta, None);
    assert_ne!(r.code, 0);
    assert!(r.stderr.contains("nativeview-m --(dev)--> nativeview-internal"), "{}", r.stderr);
}

#[test]
fn crates_layers_detect_dependency_cycle() {
    let meta = metadata(vec![
        pkg("x", Value::Null, json!([{ "name": "nativeview-y", "kind": null, "req": "=0.1.0" }])),
        pkg("y", Value::Null, json!([{ "name": "nativeview-x", "kind": null, "req": "=0.1.0" }])),
    ]);
    let r = layers(&meta, None);
    assert_ne!(r.code, 0);
    assert!(r.stderr.to_lowercase().contains("cycle"), "{}", r.stderr);
}

#[test]
fn crates_layers_reject_version_mismatch() {
    let meta = metadata(vec![pkg("a", Value::Null, json!([]))]);
    let r = layers(&meta, Some("0.2.0"));
    assert_eq!(r.code, 1);
    assert!(r.stderr.contains("nativeview-a"), "{}", r.stderr);
}

#[test]
fn crates_index_has_and_retry_after() {
    let index = "{\"name\":\"nativeview\",\"vers\":\"0.1.0\"}\n{\"name\":\"nativeview\",\"vers\":\"0.2.0-rc.1\"}\n";
    assert_eq!(nv_repo(&["crates", "index-has", "0.2.0-rc.1"], Some(index)).code, 0);
    assert_eq!(nv_repo(&["crates", "index-has", "0.2.0"], Some(index)).code, 1);
    assert_eq!(nv_repo(&["crates", "index-has", "0.1.0"], Some("")).code, 1);
    let d = tmp();
    let log = d.path().join("publish.log");
    std::fs::write(&log, "error: 429 Too Many Requests. Please try again after Thu, 01 Jan 2099 00:00:00 GMT\n").expect("log");
    // A far-future date is capped at 900 s.
    let far = nv_repo(&["crates", "retry-after", s(&log)], None);
    assert_eq!(far.code, 0, "{}", far.stderr);
    assert_eq!(far.stdout, "900\n");
    // A Retry-After header waits its seconds + 5.
    std::fs::write(&log, "HTTP/2 429\nretry-after: 30\n").expect("log");
    assert_eq!(nv_repo(&["crates", "retry-after", s(&log)], None).stdout, "35\n");
    // A past date falls through to nothing.
    std::fs::write(&log, "Please try again after Thu, 01 Jan 1970 00:00:00 GMT\n").expect("log");
    assert_eq!(nv_repo(&["crates", "retry-after", s(&log)], None).stdout, "");
    std::fs::write(&log, "error: 500 internal\n").expect("log");
    assert_eq!(nv_repo(&["crates", "retry-after", s(&log)], None).stdout, "");
}

#[test]
fn crates_sparse_index_url_rules() {
    for (c, want) in [
        ("a", "https://index.crates.io/1/a"),
        ("ab", "https://index.crates.io/2/ab"),
        ("abc", "https://index.crates.io/3/a/abc"),
        ("nativeview", "https://index.crates.io/na/ti/nativeview"),
    ] {
        let r = script("scripts/publish-crates.sh", &["--sparse-url", c], &[]);
        assert_eq!(r.code, 0, "{}", r.stderr);
        assert_eq!(r.stdout.trim(), want);
    }
}

/// A one-thread HTTP stub for the GitHub OIDC + crates.io token exchange: records every request
/// as `METHOD path` and answers GET with `{"value": jwt}`, POST with `{"token": token}` (403 /
/// 400 on a wrong bearer token or JWT).
struct OidcStub {
    port: u16,
    seen: Arc<Mutex<Vec<String>>>,
}

impl OidcStub {
    fn start(bearer: &'static str, jwt: &'static str, token: &'static str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut r = BufReader::new(stream);
                let mut line = String::new();
                if r.read_line(&mut line).is_err() {
                    continue;
                }
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                let (mut len, mut auth) = (0usize, String::new());
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).is_err() || h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    } else if lower.starts_with("authorization:") {
                        auth = h["authorization:".len()..].trim().to_string();
                    }
                }
                let mut body = vec![0; len];
                let _ = r.read_exact(&mut body);
                log.lock().expect("lock").push(format!("{method} {path}"));
                let (status, reply) = match method.as_str() {
                    "GET" if auth == format!("bearer {bearer}") => (200, json!({ "value": jwt }).to_string()),
                    "POST" if serde_json::from_slice::<Value>(&body).is_ok_and(|v| v["jwt"] == jwt) => {
                        (200, json!({ "token": token }).to_string())
                    }
                    "GET" => (403, String::new()),
                    _ => (400, String::new()),
                };
                let mut out = r.into_inner();
                let _ = write!(
                    out,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        OidcStub { port, seen }
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.seen.lock().expect("lock"))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).expect("clock").as_secs()
}

#[test]
fn crates_oidc_token_refresh_honors_interval_and_bootstrap_override() {
    let stub = OidcStub::start("mock-actions-token", "mock-oidc-jwt", "fresh-crates-token");
    let oidc = format!("http://127.0.0.1:{}/oidc?run=1", stub.port);
    let tokens = format!("http://127.0.0.1:{}/api/v1/trusted_publishing/tokens", stub.port);
    let stale = (now() - 1300).to_string();
    let fresh = now().to_string();
    let env = |minted: &str, bootstrap: &str| -> Run {
        script(
            "scripts/publish-crates.sh",
            &["--refresh-oidc-once"],
            &[
                ("ACTIONS_ID_TOKEN_REQUEST_URL", oidc.as_str()),
                ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "mock-actions-token"),
                ("NV_CRATES_OIDC_TOKEN_URL", tokens.as_str()),
                ("NV_OIDC_REFRESH_SECONDS", "1200"),
                ("CARGO_REGISTRY_TOKEN", "old-token"),
                ("CRATES_IO_BOOTSTRAP_TOKEN", bootstrap),
                ("NV_OIDC_MINTED_AT", minted),
            ],
        )
    };
    // A stale token (>= 1200 s) refreshes without printing the new token.
    let r = env(&stale, "");
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.contains("REFRESHED=true"), "{}", r.all());
    assert!(!r.all().contains("fresh-crates-token"));
    let seen = stub.take();
    assert!(seen.contains(&"GET /oidc?run=1&audience=crates.io".to_string()), "{seen:?}");
    assert!(seen.contains(&"POST /api/v1/trusted_publishing/tokens".to_string()), "{seen:?}");
    // A fresh token does not.
    let r = env(&fresh, "");
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.contains("REFRESHED=false"));
    assert!(stub.take().is_empty());
    // A bootstrap token skips OIDC even when stale.
    let r = env(&stale, "bootstrap-secret");
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(r.stdout.contains("REFRESHED=false"));
    assert!(stub.take().is_empty());
}

#[test]
fn crates_pace_seconds_cli_parsing_and_behavior() {
    for (args, env) in [
        (&["--version", "0.1.0", "--pace-seconds", "-5"][..], &[][..]),
        (&["--version", "0.1.0", "--pace-seconds", "abc"][..], &[][..]),
        (&["--version", "0.1.0"][..], &[("NV_CRATES_PACE_SECONDS", "not-an-int")][..]),
    ] {
        let r = script("scripts/publish-crates.sh", args, env);
        assert_eq!(r.code, 2, "expected exit 2 for {args:?} / {env:?}");
        assert!(r.stderr.contains("pace-seconds"), "{}", r.stderr);
    }

    let stub = OidcStub::start("mock-actions-token", "mock-jwt", "refreshed-token");
    let d = tmp();
    let t = d.path();
    let bin = t.join("bin");
    let events = t.join("events.log");
    let state = t.join("published");
    std::fs::create_dir_all(&state).expect("state");
    let meta = t.join("meta.json");
    std::fs::write(
        &meta,
        metadata(vec![
            pkg("a", Value::Null, json!([])),
            pkg("b", Value::Null, json!([])),
            pkg("r", Value::Null, json!([])),
            pkg("c", Value::Null, json!([{ "name": "nativeview-a", "kind": null, "req": "=0.1.0" }])),
        ]),
    )
    .expect("meta");
    // cargo: metadata, publish (nativeview-r races: already exists) and package.
    put(
        &bin,
        "cargo",
        format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
sub="${{1:-}}"
if [ "$sub" = "metadata" ]; then cat "{meta}"; exit 0; fi
if [ "$sub" = "package" ]; then
  if [ "${{2:-}}" = "--help" ]; then echo "--no-verify"; exit 0; fi
  echo "package $*" >> "{events}"; exit 0
fi
if [ "$sub" = "publish" ]; then
  crate=""
  while [ $# -gt 0 ]; do
    if [ "$1" = "-p" ]; then crate="$2"; shift 2; continue; fi
    shift
  done
  if [ "$crate" = "nativeview-r" ]; then
    echo "error: crate version \`0.1.0\` already exists on crates.io index" >&2
    exit 101
  fi
  echo "publish $crate" >> "{events}"
  touch "{state}/$crate"
  exit 0
fi
exit 0
"#,
            meta = s(&meta),
            events = s(&events),
            state = s(&state)
        ),
    );
    // curl: answers index.crates.io from the state dir, forwards everything else.
    put(
        &bin,
        "curl",
        format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
url=""
for arg in "$@"; do
  case "$arg" in http://*|https://*) url="$arg" ;; esac
done
if [[ "$url" == https://index.crates.io/* ]]; then
  crate="${{url##*/}}"
  if [ -f "{state}/$crate" ]; then printf '{{"name":"%s","vers":"0.1.0"}}\n' "$crate"; fi
  exit 0
fi
exec /usr/bin/curl "$@"
"#,
            state = s(&state)
        ),
    );
    put(&bin, "sleep", format!("#!/usr/bin/env bash\necho \"sleep $*\" >> \"{}\"\nexit 0\n", s(&events)));
    for f in ["cargo", "curl", "sleep"] {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(bin.join(f), std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    std::fs::write(state.join("nativeview-b"), "").expect("pre-indexed");

    let path = format!("{}:{}", s(&bin), std::env::var("PATH").unwrap_or_default());
    let oidc = format!("http://127.0.0.1:{}/oidc", stub.port);
    let tokens = format!("http://127.0.0.1:{}/tokens", stub.port);
    let minted = (now() - 10).to_string();
    let run = |args: &[&str], pace_env: Option<&str>| -> Run {
        let mut env = vec![
            ("PATH", path.as_str()),
            ("ACTIONS_ID_TOKEN_REQUEST_URL", oidc.as_str()),
            ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "mock-actions-token"),
            ("NV_CRATES_OIDC_TOKEN_URL", tokens.as_str()),
            ("NV_OIDC_REFRESH_SECONDS", "0"),
            ("NV_OIDC_MINTED_AT", minted.as_str()),
            ("CARGO_REGISTRY_TOKEN", "initial-token"),
            ("CRATES_IO_BOOTSTRAP_TOKEN", ""),
            ("NV_REPO_TOOL", NV_REPO),
        ];
        if let Some(p) = pace_env {
            env.push(("NV_CRATES_PACE_SECONDS", p));
        }
        script("scripts/publish-crates.sh", args, &env)
    };
    let events_lines = || get(t, "events.log").lines().map(str::to_string).collect::<Vec<_>>();
    let reset = || {
        let _ = std::fs::remove_file(&events);
        for c in ["nativeview-a", "nativeview-c"] {
            let _ = std::fs::remove_file(state.join(c));
        }
    };

    // a published -> sleep 17 + OIDC refresh; b already indexed; r race-skipped; c last -> no sleep.
    let r = run(&["--version", "0.1.0", "--pace-seconds", "17"], None);
    assert_eq!(r.code, 0, "{}", r.all());
    assert!(r.stdout.contains("[indexed] nativeview-c@0.1.0 is visible in crates.io sparse index."), "{}", r.stdout);
    assert_eq!(events_lines(), ["publish nativeview-a", "sleep 17", "publish nativeview-c"]);
    assert!(stub.take().iter().filter(|c| c.starts_with("POST")).count() >= 3);

    reset();
    let r = run(&["--version", "0.1.0"], Some("23"));
    assert_eq!(r.code, 0, "{}", r.all());
    assert_eq!(events_lines(), ["publish nativeview-a", "sleep 23", "publish nativeview-c"]);

    reset();
    let r = run(&["--version", "0.1.0", "--pace-seconds", "0"], Some("23"));
    assert_eq!(r.code, 0, "{}", r.all());
    assert_eq!(events_lines(), ["publish nativeview-a", "publish nativeview-c"]);

    let _ = std::fs::remove_file(&events);
    let r = run(&["--version", "0.1.0", "--dry-run", "--pace-seconds", "17"], None);
    assert_eq!(r.code, 0, "{}", r.all());
    assert!(!events_lines().iter().any(|e| e.starts_with("sleep ")));
}
