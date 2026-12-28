//! Verifies generated struct field defaults for `HttpRequest`, `HttpSessionConfig`, and
//! `DownloadRequest` (from `packages/modules/http/src/spec.rs`) across Dart (`dart analyze
//! --fatal-infos` + Dart VM execution) and TypeScript (strict `tsc --noEmit` with
//! `exactOptionalPropertyTypes` + Node execution), matching Swift, Kotlin, and C++ defaults.

use std::path::PathBuf;
use std::process::Command;

use nativeview_codegen::{
    HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec, parse_hybrid_rust_spec_file,
};

use crate::common;

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv_struct_defaults_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

const DART_DEFAULTS_DRIVER: &str = r#"
import 'dart:typed_data';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nv_http_defaults_test/http_hybrid.generated.dart';

void expect(bool cond, String msg) {
  if (!cond) throw StateError('FAIL: $msg');
}

void main() {
  // 1. HttpRequest: every field defaults identically to Swift/Kotlin/C++.
  final emptyReq = HttpRequest();
  expect(emptyReq.method == HttpMethod.getValue, 'default method is Get');
  expect(emptyReq.url == '', 'default url is empty');
  expect(emptyReq.headers.isEmpty, 'default headers empty');
  expect(emptyReq.body.isEmpty, 'default body empty');
  expect(emptyReq.timeoutMs == 0, 'default timeoutMs == 0');
  expect(emptyReq.maxResponseBytes == 0, 'default maxResponseBytes == 0');
  expect(emptyReq.followRedirects == false, 'default followRedirects == false');
  expect(emptyReq.sessionId == 0, 'default sessionId == 0');
  expect(emptyReq.customMethod == null, 'default customMethod == null');
  expect(emptyReq.bodySource == null, 'default bodySource == null');
  expect(emptyReq.connectTimeoutMs == 0, 'default connectTimeoutMs == 0');
  expect(emptyReq.readTimeoutMs == 0, 'default readTimeoutMs == 0');
  expect(emptyReq.redirectPolicyOverride == null, 'default redirectPolicyOverride == null');
  expect(emptyReq.cachePolicyOverride == null, 'default cachePolicyOverride == null');
  expect(emptyReq.webOptions == null, 'default webOptions == null');

  final getReq = HttpRequest(url: 'https://example.com/profile');
  expect(getReq.url == 'https://example.com/profile', 'explicit url preserved');
  expect(getReq.method == HttpMethod.getValue, 'omitted method defaulted');
  final wReq = WireWriter();
  getReq.encodeWire(wReq);
  final rReq = WireReader(wReq.toBytes());
  final rtReq = HttpRequest.decodeWire(rReq);
  rReq.requireEnd();
  expect(rtReq.url == 'https://example.com/profile', 'round-trip url');
  expect(rtReq.method == HttpMethod.getValue, 'round-trip method');
  expect(rtReq.body.isEmpty, 'round-trip empty body');

  // 2. HttpSessionConfig: const-constructible with only TaggedEnum fields required.
  const cfg = HttpSessionConfig(
    proxy: HttpProxyConfigSystem(),
    redirectPolicy: HttpRedirectPolicyFollow(maxHops: 5),
  );
  expect(cfg.engine == HttpEngine.platform, 'default engine == Platform');
  expect(cfg.ssrfPolicy == HttpSsrfPolicy.allowAll, 'default ssrfPolicy == AllowAll');
  expect(cfg.schemePolicy == HttpSchemePolicy.httpsOnly, 'default schemePolicy == HttpsOnly');
  expect(cfg.tls.minVersion == HttpTlsVersion.tls12, 'default tls.minVersion == Tls12');
  expect(cfg.tls.maxVersion == HttpTlsVersion.tls12, 'default tls.maxVersion == Tls12');
  expect(cfg.tls.spkiSha256Pins.isEmpty, 'default tls pins empty');
  expect(cfg.tls.extraCaPem.isEmpty, 'default tls extraCaPem empty');
  expect(cfg.tls.clientIdentity == null, 'default tls clientIdentity == null');
  expect(cfg.cache.policy == HttpCachePolicy.useProtocol, 'default cache.policy == UseProtocol');
  expect(cfg.cache.memoryCapacityBytes == 0, 'default cache.memoryCapacityBytes == 0');
  expect(cfg.cookies.mode == HttpCookieMode.disabled, 'default cookies.mode == Disabled');
  expect(cfg.constraints.allowsCellular == false, 'default constraints.allowsCellular == false');
  expect(cfg.defaultHeaders.isEmpty, 'default defaultHeaders empty');
  expect(cfg.userAgent == null, 'default userAgent == null');
  expect(cfg.tracePropagation == HttpTracePropagation.disabled, 'default tracePropagation == Disabled');
  expect(cfg.backgroundSessionId == null, 'default backgroundSessionId == null');

  final wCfg = WireWriter();
  cfg.encodeWire(wCfg);
  final rCfg = WireReader(wCfg.toBytes());
  final rtCfg = HttpSessionConfig.decodeWire(rCfg);
  rCfg.requireEnd();
  expect(rtCfg.proxy == const HttpProxyConfigSystem(), 'round-trip proxy');
  expect(rtCfg.redirectPolicy == const HttpRedirectPolicyFollow(maxHops: 5), 'round-trip redirectPolicy');

  // 3. DownloadRequest: const-constructible with only TaggedEnum mode required.
  const dl = DownloadRequest(
    url: 'https://example.com/archive.tar.zst',
    destPath: '/tmp/archive.tar.zst',
    mode: HttpTransferModeForeground(),
  );
  expect(dl.transferId == null, 'default transferId == null');
  expect(dl.method == HttpMethod.getValue, 'default method == Get');
  expect(dl.headers.isEmpty, 'default headers empty');
  expect(dl.conflictPolicy == HttpConflictPolicy.overwrite, 'default conflictPolicy == Overwrite');
  expect(dl.expectedSha256 == null, 'default expectedSha256 == null');
  expect(dl.constraints == null, 'default constraints == null');
  expect(dl.timeoutMs == 0, 'default timeoutMs == 0');

  final wDl = WireWriter();
  dl.encodeWire(wDl);
  final rDl = WireReader(wDl.toBytes());
  final rtDl = DownloadRequest.decodeWire(rDl);
  rDl.requireEnd();
  expect(rtDl.url == 'https://example.com/archive.tar.zst', 'round-trip dl url');
  expect(rtDl.destPath == '/tmp/archive.tar.zst', 'round-trip dl destPath');
  expect(rtDl.mode == const HttpTransferModeForeground(), 'round-trip dl mode');

  // Explicit Bytes override works alongside defaults.
  final postReq = HttpRequest(
    method: HttpMethod.post,
    url: 'https://example.com/upload',
    body: Uint8List.fromList(<int>[1, 2, 3]),
  );
  expect(postReq.body.length == 3, 'explicit body length');

  // Tagged-enum struct variants default const-defaultable fields (e.g. bypassHosts, parts, maxHops).
  const manualProxy = HttpProxyConfigManual(url: 'http://proxy.internal:8080');
  expect(manualProxy.bypassHosts.isEmpty, 'default manualProxy.bypassHosts empty');
  const mpBody = HttpBodySourceMultipart();
  expect(mpBody.boundary == null && mpBody.parts.isEmpty, 'default multipart body');
  const bgDl = DownloadRequest(
    url: 'https://example.com/bg.bin',
    destPath: '/tmp/bg.bin',
    mode: HttpTransferModeBackground(BackgroundTransferOptions(notificationTitle: 'Sync')),
  );
  expect(bgDl.mode is HttpTransferModeBackground, 'nested default BackgroundTransferOptions');

  print('DART_HTTP_STRUCT_DEFAULTS_OK');
}
"#;

const TS_DEFAULTS_DRIVER: &str = r#"
import * as _nv from '@nativeview/host';
import {
  HttpCachePolicy,
  HttpClient,
  HttpConflictPolicy,
  HttpCookieMode,
  HttpEngine,
  HttpMethod,
  HttpSchemePolicy,
  HttpSsrfPolicy,
  HttpTlsVersion,
  HttpTracePropagation,
  createDownloadRequest,
  createHttpRequest,
  createHttpSessionConfig,
  decodeDownloadRequestWire,
  decodeHttpRequestWire,
  decodeHttpSessionConfigWire,
  encodeDownloadRequestWire,
  encodeHttpRequestWire,
  encodeHttpSessionConfigWire,
  type DownloadRequest,
  type HttpRequest,
  type HttpSessionConfig,
} from './http_hybrid.generated.ts';

function assertEq<T>(actual: T, expected: T, msg: string): void {
  if (actual !== expected) {
    throw new Error(`FAIL (${msg}): expected ${String(expected)}, got ${String(actual)}`);
  }
}

function assertBytesEq(actual: Uint8Array, expected: Uint8Array, msg: string): void {
  assertEq(actual.byteLength, expected.byteLength, `${msg} length`);
  for (let i = 0; i < actual.byteLength; i += 1) {
    if (actual[i] !== expected[i]) {
      throw new Error(`FAIL (${msg}): byte ${i} expected ${String(expected[i])}, got ${String(actual[i])}`);
    }
  }
}

// 1. HttpRequest: zero-arg and partial creation + direct partial wire encoding.
const emptyReq: HttpRequest = createHttpRequest();
assertEq(emptyReq.method, HttpMethod.Get, 'emptyReq.method');
assertEq(emptyReq.url, '', 'emptyReq.url');
assertEq(emptyReq.headers.length, 0, 'emptyReq.headers');
assertEq(emptyReq.body.byteLength, 0, 'emptyReq.body');
assertEq(emptyReq.timeoutMs, 0, 'emptyReq.timeoutMs');
assertEq(emptyReq.maxResponseBytes, 0, 'emptyReq.maxResponseBytes');
assertEq(emptyReq.followRedirects, false, 'emptyReq.followRedirects');
assertEq(emptyReq.sessionId, 0n, 'emptyReq.sessionId');
assertEq(emptyReq.customMethod, null, 'emptyReq.customMethod');
assertEq(emptyReq.bodySource, null, 'emptyReq.bodySource');
assertEq(emptyReq.connectTimeoutMs, 0, 'emptyReq.connectTimeoutMs');
assertEq(emptyReq.readTimeoutMs, 0, 'emptyReq.readTimeoutMs');
assertEq(emptyReq.redirectPolicyOverride, null, 'emptyReq.redirectPolicyOverride');
assertEq(emptyReq.cachePolicyOverride, null, 'emptyReq.cachePolicyOverride');
assertEq(emptyReq.webOptions, null, 'emptyReq.webOptions');

const wPartialReq = new _nv.WireWriter();
encodeHttpRequestWire(wPartialReq, { url: 'https://example.com/profile' });
const wFullReq = new _nv.WireWriter();
encodeHttpRequestWire(wFullReq, createHttpRequest({ url: 'https://example.com/profile' }));
assertBytesEq(wPartialReq.toBytes(), wFullReq.toBytes(), 'HttpRequest partial vs full wire');

const rReq = new _nv.WireReader(wPartialReq.toBytes());
const decReq = decodeHttpRequestWire(rReq);
rReq.requireEnd();
assertEq(decReq.url, 'https://example.com/profile', 'decReq.url');
assertEq(decReq.method, HttpMethod.Get, 'decReq.method');
assertEq(decReq.body.byteLength, 0, 'decReq.body');

// 2. HttpSessionConfig: only TaggedEnum fields (`proxy`, `redirectPolicy`) are required;
//    nested structs (`tls`, `cache`, `cookies`, `constraints`) accept partial inputs or omit cleanly.
const cfg: HttpSessionConfig = createHttpSessionConfig({
  proxy: { tag: 'System' },
  redirectPolicy: { tag: 'Follow', maxHops: 5 },
  tls: { minVersion: HttpTlsVersion.Tls13 },
});
assertEq(cfg.engine, HttpEngine.Platform, 'cfg.engine');
assertEq(cfg.ssrfPolicy, HttpSsrfPolicy.AllowAll, 'cfg.ssrfPolicy');
assertEq(cfg.schemePolicy, HttpSchemePolicy.HttpsOnly, 'cfg.schemePolicy');
assertEq(cfg.tls.minVersion, HttpTlsVersion.Tls13, 'cfg.tls.minVersion');
assertEq(cfg.tls.maxVersion, HttpTlsVersion.Tls12, 'cfg.tls.maxVersion');
assertEq(cfg.tls.spkiSha256Pins.length, 0, 'cfg.tls.spkiSha256Pins');
assertEq(cfg.tls.extraCaPem.length, 0, 'cfg.tls.extraCaPem');
assertEq(cfg.tls.clientIdentity, null, 'cfg.tls.clientIdentity');
assertEq(cfg.cache.policy, HttpCachePolicy.UseProtocol, 'cfg.cache.policy');
assertEq(cfg.cache.memoryCapacityBytes, 0n, 'cfg.cache.memoryCapacityBytes');
assertEq(cfg.cookies.mode, HttpCookieMode.Disabled, 'cfg.cookies.mode');
assertEq(cfg.constraints.allowsCellular, false, 'cfg.constraints.allowsCellular');
assertEq(cfg.defaultHeaders.length, 0, 'cfg.defaultHeaders');
assertEq(cfg.userAgent, null, 'cfg.userAgent');
assertEq(cfg.tracePropagation, HttpTracePropagation.Disabled, 'cfg.tracePropagation');
assertEq(cfg.backgroundSessionId, null, 'cfg.backgroundSessionId');

const wPartialCfg = new _nv.WireWriter();
encodeHttpSessionConfigWire(wPartialCfg, {
  proxy: { tag: 'System' },
  redirectPolicy: { tag: 'Follow', maxHops: 5 },
  tls: { minVersion: HttpTlsVersion.Tls13 },
});
const wFullCfg = new _nv.WireWriter();
encodeHttpSessionConfigWire(wFullCfg, cfg);
assertBytesEq(wPartialCfg.toBytes(), wFullCfg.toBytes(), 'HttpSessionConfig partial vs full wire');

const rCfg = new _nv.WireReader(wPartialCfg.toBytes());
const decCfg = decodeHttpSessionConfigWire(rCfg);
rCfg.requireEnd();
assertEq(decCfg.proxy.tag, 'System', 'decCfg.proxy.tag');
assertEq(decCfg.redirectPolicy.tag, 'Follow', 'decCfg.redirectPolicy.tag');
if (decCfg.redirectPolicy.tag === 'Follow') {
  assertEq(decCfg.redirectPolicy.maxHops, 5, 'decCfg.redirectPolicy.maxHops');
}
assertEq(decCfg.tls.minVersion, HttpTlsVersion.Tls13, 'decCfg.tls.minVersion');

// 3. DownloadRequest: only TaggedEnum `mode` is required.
const dl: DownloadRequest = createDownloadRequest({
  url: 'https://example.com/archive.tar.zst',
  destPath: '/tmp/archive.tar.zst',
  mode: { tag: 'Foreground' },
});
assertEq(dl.transferId, null, 'dl.transferId');
assertEq(dl.method, HttpMethod.Get, 'dl.method');
assertEq(dl.headers.length, 0, 'dl.headers');
assertEq(dl.conflictPolicy, HttpConflictPolicy.Overwrite, 'dl.conflictPolicy');
assertEq(dl.expectedSha256, null, 'dl.expectedSha256');
assertEq(dl.constraints, null, 'dl.constraints');
assertEq(dl.timeoutMs, 0, 'dl.timeoutMs');

const wPartialDl = new _nv.WireWriter();
encodeDownloadRequestWire(wPartialDl, {
  url: 'https://example.com/archive.tar.zst',
  destPath: '/tmp/archive.tar.zst',
  mode: { tag: 'Foreground' },
});
const wFullDl = new _nv.WireWriter();
encodeDownloadRequestWire(wFullDl, dl);
assertBytesEq(wPartialDl.toBytes(), wFullDl.toBytes(), 'DownloadRequest partial vs full wire');

const rDl = new _nv.WireReader(wPartialDl.toBytes());
const decDl = decodeDownloadRequestWire(rDl);
rDl.requireEnd();
assertEq(decDl.url, 'https://example.com/archive.tar.zst', 'decDl.url');
assertEq(decDl.destPath, '/tmp/archive.tar.zst', 'decDl.destPath');
assertEq(decDl.mode.tag, 'Foreground', 'decDl.mode.tag');

// 4. Nested tagged-enum payloads accept partial structs & omitted struct-variant fields.
const bgDl: DownloadRequest = createDownloadRequest({
  url: 'https://example.com/bg.bin',
  destPath: '/tmp/bg.bin',
  mode: { tag: 'Background', value: { notificationTitle: 'Sync' } },
});
assertEq(bgDl.mode.tag, 'Background', 'bgDl.mode.tag');
if (bgDl.mode.tag === 'Background') {
  assertEq(bgDl.mode.value.notificationTitle, 'Sync', 'bgDl.mode.value.notificationTitle');
  assertEq(bgDl.mode.value.discretionary, false, 'bgDl.mode.value.discretionary');
  assertEq(bgDl.mode.value.requiresUnmetered, false, 'bgDl.mode.value.requiresUnmetered');
}

const wNested = new _nv.WireWriter();
encodeHttpRequestWire(wNested, {
  url: 'https://example.com/upload',
  bodySource: {
    tag: 'Multipart',
    parts: [{ name: 'doc', source: { tag: 'Bytes', value: new Uint8Array([1, 2]) } }],
  },
});
const rNested = new _nv.WireReader(wNested.toBytes());
const decNested = decodeHttpRequestWire(rNested);
rNested.requireEnd();
assertEq(decNested.bodySource?.tag, 'Multipart', 'decNested.bodySource.tag');
if (decNested.bodySource?.tag === 'Multipart') {
  assertEq(decNested.bodySource.boundary, null, 'decNested.bodySource.boundary');
  assertEq(decNested.bodySource.parts.length, 1, 'decNested.bodySource.parts.length');
  assertEq(decNested.bodySource.parts[0]?.name, 'doc', 'decNested.bodySource.parts[0].name');
  assertEq(decNested.bodySource.parts[0]?.filename, null, 'decNested.bodySource.parts[0].filename');
}

// 5. Verify HttpClient method signatures accept minimal partial objects directly (type-checked by tsc).
const _typeCheckClientCalls = (client: HttpClient): void => {
  void client.send({ url: 'https://example.com' });
  void client.send({
    url: 'https://example.com/upload',
    bodySource: {
      tag: 'Multipart',
      parts: [{ name: 'file', source: { tag: 'Bytes', value: new Uint8Array(0) } }],
    },
  });
  void client.send(emptyReq); // full HttpRequest remains assignable
  const sid = client.createSession({
    proxy: { tag: 'Manual', url: 'http://proxy.internal:8080' },
    redirectPolicy: { tag: 'Manual' },
  });
  client.startDownload(sid, {
    url: 'https://example.com/file.bin',
    destPath: 'file.bin',
    mode: { tag: 'Background', value: { notificationTitle: 'Sync' } },
  });
};
void _typeCheckClientCalls;

console.log('TS_HTTP_STRUCT_DEFAULTS_OK');
"#;

#[test]
fn http_struct_defaults_compile_and_run_in_dart() {
    let spec_path = common::workspace_root().join("packages/modules/http/src/spec.rs");
    let spec = parse_hybrid_rust_spec_file(&spec_path).expect("parse http spec");
    let out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart http");
    let dart_src = out
        .files
        .iter()
        .find(|f| f.relative_path == "http_hybrid.generated.dart")
        .expect("http_hybrid.generated.dart");

    assert!(
        dart_src.content.contains("HttpRequest({this.method = HttpMethod.getValue, this.url = ''"),
        "Dart HttpRequest must default scalar/enum/list/bytes fields"
    );
    assert!(
        dart_src
            .content
            .contains("const HttpSessionConfig({this.engine = HttpEngine.platform"),
        "Dart HttpSessionConfig must remain const with defaulted fields"
    );
    assert!(
        dart_src
            .content
            .contains("const DownloadRequest({this.transferId, this.url = ''"),
        "Dart DownloadRequest must remain const with defaulted fields"
    );

    if !common::require_tool("dart") {
        return;
    }
    let dir = temp_test_dir("http_struct_defaults_dart");
    common::dart::setup_offline_dart_pkg(&dir, "nv_http_defaults_test");
    out.write_to_dir(&dir.join("lib")).expect("write Dart generated files");
    let driver = dir.join("bin/driver.dart");
    std::fs::create_dir_all(driver.parent().expect("bin dir")).expect("mkdir bin");
    std::fs::write(&driver, DART_DEFAULTS_DRIVER).expect("write Dart driver");

    let analyze = Command::new("dart")
        .args(["analyze", "--fatal-infos"])
        .arg(dir.join("lib"))
        .arg(dir.join("bin"))
        .output()
        .expect("run dart analyze");
    assert!(
        analyze.status.success(),
        "`dart analyze --fatal-infos` on generated lib/bin failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&analyze.stdout),
        String::from_utf8_lossy(&analyze.stderr)
    );
    let stdout = common::dart::run(&dir, &driver, &[]);
    assert!(
        stdout.contains("DART_HTTP_STRUCT_DEFAULTS_OK"),
        "unexpected Dart output:\n{stdout}"
    );
}

#[test]
fn http_struct_defaults_compile_and_run_in_typescript() {
    let spec_path = common::workspace_root().join("packages/modules/http/src/spec.rs");
    let spec = parse_hybrid_rust_spec_file(&spec_path).expect("parse http spec");
    let out =
        generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS http");
    let ts_src = out
        .files
        .iter()
        .find(|f| f.relative_path == "http_hybrid.generated.ts")
        .expect("http_hybrid.generated.ts");

    assert!(
        ts_src.content.contains("export interface HttpRequestInput {"),
        "TS must emit HttpRequestInput with optional defaulted fields"
    );
    assert!(
        ts_src
            .content
            .contains("export function createHttpRequest(init: HttpRequestInput = {}): HttpRequest"),
        "TS must emit createHttpRequest factory with defaults"
    );
    assert!(
        ts_src
            .content
            .contains("export function createHttpSessionConfig(init: HttpSessionConfigInput): HttpSessionConfig"),
        "TS must emit createHttpSessionConfig factory"
    );
    assert!(
        ts_src
            .content
            .contains("export function createDownloadRequest(init: DownloadRequestInput): DownloadRequest"),
        "TS must emit createDownloadRequest factory"
    );

    if !common::require_tool("node") {
        return;
    }
    let dir = temp_test_dir("http_struct_defaults_ts");
    let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
    out.write_to_dir(&dir).expect("write TS generated files");
    let driver = dir.join("defaults_driver.ts");
    std::fs::write(&driver, TS_DEFAULTS_DRIVER).expect("write TS driver");
    let tsconfig = dir.join("tsconfig.json");
    std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig.json");

    common::ts::run_tsc_no_emit(&tsconfig);
    let stdout = common::ts::run_node(&hook, &driver);
    assert!(
        stdout.contains("TS_HTTP_STRUCT_DEFAULTS_OK"),
        "unexpected Node output:\n{stdout}"
    );
}

const RECURSIVE_AND_BOX_OPT_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "rec_defaults")]
pub mod ffi {
    #[nv_hybrid_struct]
    pub struct Loop {
        pub next: Box<Loop>,
    }

    #[nv_hybrid_struct]
    pub struct Tree {
        pub label: String,
        pub child: Option<Box<Tree>>,
    }

    #[nv_hybrid_struct]
    pub struct BoxOpt {
        pub maybe: Box<Option<u32>>,
        pub coords: [u32; 3],
        pub matrix: [[u16; 2]; 2],
    }

    #[nv_hybrid_module(name = "RecDefaults", binding = "direct", impl = "rust")]
    pub trait RecDefaultsSpec {
        fn echo_tree(&self, tree: Tree) -> Result<Tree, NvModStatus>;
        fn echo_box_opt(&self, item: BoxOpt) -> Result<BoxOpt, NvModStatus>;
    }
}
"#;

#[test]
fn recursive_box_cycle_box_option_and_fixed_array_defaults_in_dart_and_ts() {
    let spec = parse_hybrid_rust_spec(RECURSIVE_AND_BOX_OPT_SPEC).expect("parse recursive spec");

    // 1. Dart: Loop.next is required (no infinite recursion), Tree & BoxOpt default cleanly,
    //    Box<Option<u32>> emits `this.maybe,` (never `this.maybe = null,` -> passes avoid_init_to_null).
    let dart_out = generate_hybrid_target(&spec, HybridTarget::Dart).expect("generate Dart");
    let dart_src = dart_out
        .files
        .iter()
        .find(|f| f.relative_path == "rec_defaults_hybrid.generated.dart")
        .expect("rec_defaults_hybrid.generated.dart");
    assert!(
        dart_src.content.contains("const Loop({required this.next, });"),
        "Dart Loop.next must remain required to break Box<Self> cycle:\n{}",
        dart_src.content
    );
    assert!(
        dart_src
            .content
            .contains("const Tree({this.label = '', this.child, });"),
        "Dart Tree must default label + child"
    );
    assert!(
        dart_src.content.contains("const BoxOpt({this.maybe, this.coords = const <int>[0, 0, 0]"),
        "Dart Box<Option<u32>> must omit `= null` (avoid_init_to_null)"
    );
    assert!(
        !dart_src.content.contains("this.maybe = null"),
        "Dart must never emit `= null` initializer"
    );

    if common::require_tool("dart") {
        let dir = temp_test_dir("rec_box_opt_dart");
        common::dart::setup_offline_dart_pkg(&dir, "nv_rec_defaults_test");
        dart_out.write_to_dir(&dir.join("lib")).expect("write Dart files");
        let driver = dir.join("bin/driver.dart");
        std::fs::create_dir_all(driver.parent().expect("bin dir")).expect("mkdir bin");
        std::fs::write(
            &driver,
            r#"
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nv_rec_defaults_test/rec_defaults_hybrid.generated.dart';

void main() {
  const t = Tree();
  if (t.label != '' || t.child != null) throw StateError('bad Tree defaults');
  const b = BoxOpt();
  if (b.maybe != null || b.coords.length != 3 || b.matrix.length != 2) {
    throw StateError('bad BoxOpt defaults');
  }
  final w = WireWriter();
  b.encodeWire(w);
  final r = WireReader(w.toBytes());
  final dec = BoxOpt.decodeWire(r);
  r.requireEnd();
  if (dec.maybe != null || dec.coords[2] != 0 || dec.matrix[1][1] != 0) {
    throw StateError('bad BoxOpt wire round-trip');
  }
  print('DART_REC_DEFAULTS_OK');
}
"#,
        )
        .expect("write Dart driver");
        let analyze = Command::new("dart")
            .args(["analyze", "--fatal-infos"])
            .arg(dir.join("lib"))
            .arg(dir.join("bin"))
            .output()
            .expect("run dart analyze");
        assert!(
            analyze.status.success(),
            "`dart analyze --fatal-infos` failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&analyze.stdout),
            String::from_utf8_lossy(&analyze.stderr)
        );
        let stdout = common::dart::run(&dir, &driver, &[]);
        assert!(stdout.contains("DART_REC_DEFAULTS_OK"), "{stdout}");
    }

    // 2. TypeScript: LoopInput requires `next`, TreeInput & BoxOptInput default cleanly,
    //    and omitted FixedArray wire encoding uses direct loops (zero `Array.from`).
    let ts_out = generate_hybrid_target(&spec, HybridTarget::TypeScript).expect("generate TS");
    let ts_src = ts_out
        .files
        .iter()
        .find(|f| f.relative_path == "rec_defaults_hybrid.generated.ts")
        .expect("rec_defaults_hybrid.generated.ts");
    assert!(
        ts_src.content.contains("export interface LoopInput {\n  next: LoopInput;\n}"),
        "TS LoopInput.next must remain required to break Box<Self> cycle"
    );
    assert!(
        ts_src.content.contains("export function createTree(init: TreeInput = {}): Tree"),
        "TS Tree must support zero-arg default construction"
    );
    let wire_fn_start = ts_src
        .content
        .find("export function encodeBoxOptWire(")
        .expect("encodeBoxOptWire");
    let wire_fn_end = ts_src.content[wire_fn_start..]
        .find("\nexport function decodeBoxOptWire(")
        .expect("decodeBoxOptWire");
    let wire_fn = &ts_src.content[wire_fn_start..wire_fn_start + wire_fn_end];
    assert!(
        !wire_fn.contains("Array.from"),
        "omitted FixedArray wire encoding must loop without Array.from:\n{wire_fn}"
    );

    if common::require_tool("node") {
        let dir = temp_test_dir("rec_box_opt_ts");
        let hook = common::ts::prepare_offline_host_ts_pkg(&dir);
        ts_out.write_to_dir(&dir).expect("write TS files");
        let driver = dir.join("driver.ts");
        std::fs::write(
            &driver,
            r#"
import * as _nv from '@nativeview/host';
import {
  createBoxOpt,
  createTree,
  decodeBoxOptWire,
  decodeTreeWire,
  encodeBoxOptWire,
  encodeTreeWire,
} from './rec_defaults_hybrid.generated.ts';

const t = createTree();
if (t.label !== '' || t.child !== null) throw new Error('bad Tree defaults');
const wt = new _nv.WireWriter();
encodeTreeWire(wt, { child: { label: 'leaf' } });
const rt = new _nv.WireReader(wt.toBytes());
const dt = decodeTreeWire(rt);
rt.requireEnd();
if (dt.label !== '' || dt.child?.label !== 'leaf' || dt.child?.child !== null) {
  throw new Error('bad nested Tree wire round-trip');
}

const b = createBoxOpt();
if (b.maybe !== null || b.coords.length !== 3 || b.matrix.length !== 2) {
  throw new Error('bad BoxOpt defaults');
}
const wb = new _nv.WireWriter();
encodeBoxOptWire(wb, {});
const rb = new _nv.WireReader(wb.toBytes());
const db = decodeBoxOptWire(rb);
rb.requireEnd();
if (db.maybe !== null || db.coords[2] !== 0 || db.matrix[1]?.[1] !== 0) {
  throw new Error('bad BoxOpt omitted FixedArray wire round-trip');
}
console.log('TS_REC_DEFAULTS_OK');
"#,
        )
        .expect("write TS driver");
        let tsconfig = dir.join("tsconfig.json");
        std::fs::write(&tsconfig, common::ts::STRICT_TSCONFIG).expect("write tsconfig.json");
        common::ts::run_tsc_no_emit(&tsconfig);
        let stdout = common::ts::run_node(&hook, &driver);
        assert!(stdout.contains("TS_REC_DEFAULTS_OK"), "{stdout}");
    }
}
