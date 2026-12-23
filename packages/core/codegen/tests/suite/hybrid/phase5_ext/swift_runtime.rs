//! Real Swift 6 (`-swift-version 6 -warnings-as-errors`) runtime test exercising EXT-2, EXT-3,
//! EXT-4, and EXT-5 against the live Rust `phase5_ext` staticlib.

use std::process::Command;

use crate::common;
use crate::common::rustc::Rustc;
use crate::common::swift::{SWIFT_STRICT, build_host_swift};
use nativeview_codegen::{HybridTarget, generate_hybrid_target, parse_hybrid_rust_spec};

use super::{NATIVE_RUST_PROVIDER_SRC, PHASE5_EXT_SPEC, temp_test_dir};

const SWIFT_BRIDGE_H: &str = r#"
#include <stdint.h>
#include <stddef.h>
#include "Phase5ExtHybridAbi.generated.h"

typedef void (*NvTestDoneFn)(void*, uint64_t, int32_t, const uint8_t*, size_t);
typedef int32_t (*NvTestEventSinkFn)(void*, NvSurfaceToken, uint32_t, uint32_t, uint32_t, const uint8_t*, size_t);

uint64_t nv_test_phase5_last_cancelled(void);
void nv_test_phase5_set_event_sink(NvTestEventSinkFn sink, void* ctx);
int32_t nv_test_phase5_wire_sync(uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvTestDoneFn on_done, void* ctx);
int32_t nv_test_phase5_wire_async(uint64_t request_id, uint32_t method_id, const uint8_t* req_ptr, size_t req_len, NvTestDoneFn on_done, void* ctx);
"#;

const SWIFT_DRIVER_SRC: &str = r#"
import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi

private final class SyncBox: @unchecked Sendable {
    var status: Int32 = 0
    var bytes: [UInt8] = []
}

private final class AsyncBox: @unchecked Sendable {
    let cont: CheckedContinuation<[UInt8], Error>
    init(_ cont: CheckedContinuation<[UInt8], Error>) { self.cont = cont }
}

private final class LiveRustWireTransport: NvServiceTransport, @unchecked Sendable {
    private let state = NvLockedState<(UInt64, [UInt64: AsyncStream<NvRawHostEvent>.Continuation])>((1, [:]))

    init() {
        let selfPtr = Unmanaged.passUnretained(self).toOpaque()
        nv_test_phase5_set_event_sink({ ctx, _, serviceId, eventId, flags, ptr, len in
            guard let ctx else { return 0 }
            let tx = Unmanaged<LiveRustWireTransport>.fromOpaque(ctx).takeUnretainedValue()
            let payload: [UInt8] = (ptr != nil && len > 0)
                ? Array(UnsafeBufferPointer(start: ptr, count: len))
                : []
            let ev = NvRawHostEvent(serviceId: serviceId, eventId: eventId, flags: flags, payload: payload)
            let conts = tx.state.withLock { Array($0.1.values) }
            for c in conts { c.yield(ev) }
            return 0
        }, selfPtr)
    }

    deinit {
        nv_test_phase5_set_event_sink(nil, nil)
    }

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == Phase5ExtDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let box = SyncBox()
        let boxPtr = Unmanaged.passUnretained(box).toOpaque()
        request.withUnsafeBufferPointer { buf in
            _ = nv_test_phase5_wire_sync(methodId, buf.baseAddress, buf.count, { raw, _, st, p, n in
                guard let raw else { return }
                let b = Unmanaged<SyncBox>.fromOpaque(raw).takeUnretainedValue()
                b.status = st
                if let p, n > 0 {
                    b.bytes = Array(UnsafeBufferPointer(start: p, count: n))
                }
            }, boxPtr)
        }
        if box.status != ModStatus.ok.rawValue {
            throw DirectError.status(box.status)
        }
        return box.bytes
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        guard serviceId == Phase5ExtDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        let reqId = state.withLock { s -> UInt64 in
            let id = s.0
            s.0 += 1
            return id
        }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { cont in
                let boxPtr = Unmanaged.passRetained(AsyncBox(cont)).toOpaque()
                request.withUnsafeBufferPointer { buf in
                    _ = nv_test_phase5_wire_async(reqId, methodId, buf.baseAddress, buf.count, { raw, _, st, p, n in
                        guard let raw else { return }
                        let box = Unmanaged<AsyncBox>.fromOpaque(raw).takeRetainedValue()
                        if st != ModStatus.ok.rawValue {
                            box.cont.resume(throwing: DirectError.status(st))
                        } else {
                            let bytes: [UInt8] = (p != nil && n > 0)
                                ? Array(UnsafeBufferPointer(start: p, count: n))
                                : []
                            box.cont.resume(returning: bytes)
                        }
                    }, boxPtr)
                }
            }
        } onCancel: {
            var le = reqId.littleEndian
            withUnsafeBytes(of: &le) { raw in
                let p = raw.bindMemory(to: UInt8.self).baseAddress
                _ = nv_test_phase5_wire_async(0, 0, p, 8, { _, _, _, _, _ in }, nil)
            }
        }
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { cont in
            let id = state.withLock { s -> UInt64 in
                let next = s.0
                s.0 += 1
                s.1[next] = cont
                return next
            }
            cont.onTermination = { [weak self] _ in
                self?.state.withLock { _ = $0.1.removeValue(forKey: id) }
            }
        }
    }
}

private func assertEqual<T: Equatable>(_ a: T, _ b: T, _ msg: String) {
    if a != b {
        fputs("FAIL: \(msg): \(a) != \(b)\n", stderr)
        exit(1)
    }
}

private func runScopedHandle(_ client: Phase5ExtClient) throws {
    let scoped = try client.openDoc(title: "raii-swift", root: .empty)
    assertEqual(try client.liveHandleCount(), 1, "1 live handle inside scope")
    _ = scoped
}

@main
struct Phase5ExtSwiftMain {
    static func main() async throws {
        let tx = LiveRustWireTransport()
        let client = Phase5ExtClient(transport: tx)

        // 1. EXT-5: Nested + recursive indirect enum (all 5 variants).
        let root: AstNode = .paragraph(id: 7, children: [
            .empty,
            .text("swift-hello"),
            .span(10, 20),
            .link(href: "https://nativeview.org", body: .link(href: "inner", body: .text("leaf"))),
        ])

        // 2. EXT-3: Start subscribing to push events on a task.
        let updatedEvents = NvLockedState<[Phase5ExtOnDocUpdatedEvent]>([])
        let statusEvents = NvLockedState<[Phase5ExtOnLastStatusEvent]>([])
        let t1 = Task {
            for try await ev in client.docUpdated {
                updatedEvents.withLock { $0.append(ev) }
                break
            }
        }
        let t2 = Task {
            for try await ev in client.lastStatus {
                statusEvents.withLock { $0.append(ev) }
                break
            }
        }
        try await Task.sleep(nanoseconds: 10_000_000)

        // 3. EXT-4 + EXT-5 + EXT-3 + EXT-2 full lifecycle.
        let doc = try client.openDoc(title: "swift-doc", root: root)
        assertEqual(try client.liveHandleCount(), 1, "1 live handle")
        let readBack = try client.readDoc(doc)
        assertEqual(readBack, root, "recursive AstNode round-trip")

        let nextAst: AstNode = .span(3, 9)
        let rev = try client.updateDoc(doc: doc, root: nextAst)
        assertEqual(rev, 2, "revision 2")
        try await t1.value
        try await t2.value
        assertEqual(updatedEvents.withLock { $0.count }, 1, "received onDocUpdated")
        assertEqual(updatedEvents.withLock { $0[0].node }, nextAst, "event payload matched")
        assertEqual(statusEvents.withLock { $0.first?.status }, "doc:1:rev:2", "retained status matched")

        // EXT-2: async summarize_async.
        let summary = try await client.summarizeAsync(doc: doc, delayMs: 5)
        assertEqual(summary, "swift-doc:r2:span(3,9)", "EXT-2 async summarize")

        // EXT-4: explicit close -> double-close + use-after-close throw NullHandle.
        try doc.close()
        assertEqual(try client.liveHandleCount(), 0, "0 handles after close")

        var doubleClosed = false
        do { try doc.close() } catch DirectError.status(let c) where c == ModStatus.nullHandle.rawValue {
            doubleClosed = true
        }
        assertEqual(doubleClosed, true, "double close rejected with NullHandle")

        var useAfterClosed = false
        do { _ = try client.readDoc(doc) } catch DirectError.status(let c) where c == ModStatus.nullHandle.rawValue {
            useAfterClosed = true
        }
        assertEqual(useAfterClosed, true, "use-after-close rejected with NullHandle")

        // EXT-4: ARC deinit auto-closes handle on scope exit.
        try runScopedHandle(client)
        assertEqual(try client.liveHandleCount(), 0, "deinit auto-closed handle in Rust")

        // EXT-4: explicit client.closeDoc(h) + double close.
        let doc2 = try client.openDoc(title: "explicit-close", root: .empty)
        try client.closeDoc(doc2)
        var doubleClientClose = false
        do { try client.closeDoc(doc2) } catch DirectError.status(let c) where c == ModStatus.nullHandle.rawValue {
            doubleClientClose = true
        }
        assertEqual(doubleClientClose, true, "double client.closeDoc rejected")

        // 4. Malformed-wire rejection (unknown tag, truncated, trailing bytes, depth > 64).
        do {
            var r = WireReader([0xFF])
            _ = try AstNode.decodeWire(from: &r)
            fputs("FAIL: unknown tag not rejected\n", stderr); exit(1)
        } catch {}
        do {
            var r = WireReader([1])
            _ = try AstNode.decodeWire(from: &r)
            fputs("FAIL: truncated variant not rejected\n", stderr); exit(1)
        } catch {}
        do {
            var r = WireReader([0, 0xAA])
            _ = try AstNode.decodeWire(from: &r)
            try r.requireEnd()
            fputs("FAIL: trailing bytes not rejected\n", stderr); exit(1)
        } catch {}
        do {
            var deep: [UInt8] = []
            for _ in 0..<80 {
                deep.append(4)
                deep.append(contentsOf: [1, 0, 0, 0, UInt8(ascii: "x")])
            }
            deep.append(0)
            var r = WireReader(deep)
            _ = try AstNode.decodeWire(from: &r)
            fputs("FAIL: deep recursion not rejected\n", stderr); exit(1)
        } catch {}

        print("PHASE5_EXT_SWIFT_OK")
    }
}
"#;

#[test]
fn swift6_ext2_ext3_ext4_ext5_real_runtime() {
    if !cfg!(target_os = "macos") || !common::require_tool("swiftc") {
        return;
    }
    let dir = temp_test_dir("swift");
    let spec = parse_hybrid_rust_spec(PHASE5_EXT_SPEC).expect("parse phase5_ext");
    for target in [HybridTarget::Cpp, HybridTarget::Swift] {
        generate_hybrid_target(&spec, target)
            .expect("generate target")
            .write_to_dir(&dir)
            .expect("write target");
    }

    let host = build_host_swift(&dir, &[]);
    let rustc = Rustc::locate();
    let rlib = rustc.build_hybrid_spec_lib(&dir, "phase5_ext", PHASE5_EXT_SPEC);
    let provider_rs = dir.join("provider.rs");
    std::fs::write(&provider_rs, NATIVE_RUST_PROVIDER_SRC).expect("write provider");
    let staticlib = dir.join("libphase5_ext_provider.a");
    rustc.build(
        &dir,
        &["--crate-type=staticlib"],
        &[("phase5_ext", rlib.as_path())],
        &provider_rs,
        &staticlib,
    );

    let bridge_h = dir.join("bridge.h");
    std::fs::write(&bridge_h, SWIFT_BRIDGE_H).expect("write bridge.h");
    let main_swift = dir.join("main.swift");
    std::fs::write(&main_swift, SWIFT_DRIVER_SRC).expect("write main.swift");
    let exe = dir.join("phase5_ext_swift");

    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .arg("-parse-as-library")
        .arg("-import-objc-header")
        .arg(&bridge_h)
        .arg("-I")
        .arg(&dir);
    host.search_args(&mut cmd);
    cmd.arg(dir.join("Phase5ExtHybridSpec.generated.swift"))
        .arg(&main_swift)
        .arg(&staticlib);
    host.lib_args(&mut cmd);
    cmd.arg("-o").arg(&exe);

    let build = cmd.output().expect("compile Swift 6 phase5_ext");
    assert!(
        build.status.success(),
        "Swift 6 phase5_ext compile failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run Swift 6 phase5_ext");
    let stdout = String::from_utf8_lossy(&run.stdout);
    assert!(
        run.status.success() && stdout.contains("PHASE5_EXT_SWIFT_OK"),
        "Swift 6 phase5_ext run failed:\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
