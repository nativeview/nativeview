//! Real `swiftc` verification for generated Nitro UI 0.6.1 Swift (`export_nitro_ui`),
//! modeling `LayoutNode: ~Copyable` ownership and exercising zero-width, wrapping, exact,
//! bounded, and undefined constraint measurement combinations against real `Bin.swift`.

use std::process::Command;

use nativeview_codegen::{export_nitro_ui, parse_hybrid_rust_spec};

use super::export_native_compile::{RICH_VIEW_SPEC, repo_root, temp_dir};

/// Shared NitroUI 0.6.1 Swift stub modeling `LayoutNode: ~Copyable`, `View.invalidateLayout()`,
/// and `RCTNvComponentView.measureNvSurface(withMinWidth:minHeight:maxWidth:maxHeight:outSize:)`.
const NITRO_UI_061_SHARED_STUBS: &str = r#"import Foundation
import CoreGraphics

open class UIView { public init(frame: CGRect) {} }
public struct NLNodeRef {}
public struct NLConstraintMode: Equatable {
    public let rawValue: Int32
    public init(rawValue: Int32) { self.rawValue = rawValue }
}
public let NLMeasureUndefined = NLConstraintMode(rawValue: 0)
public let NLMeasureExactly = NLConstraintMode(rawValue: 1)
public let NLMeasureAtMost = NLConstraintMode(rawValue: 2)
public struct NLSize: Equatable {
    public let width: Float
    public let height: Float
    public init(width: Float, height: Float) { self.width = width; self.height = height }
}
public struct LayoutNode: ~Copyable {
    public typealias MeasureFunction = (_ width: Float, _ widthMode: NLConstraintMode, _ height: Float, _ heightMode: NLConstraintMode) -> NLSize
    public let ref = NLNodeRef()
    public let measureFn: MeasureFunction?
    public init() { self.measureFn = nil }
    public init(measure: @escaping MeasureFunction) { self.measureFn = measure }
    public func markDirty() {}
}
public protocol HybridObject: AnyObject { func dispose() }
extension HybridObject { public func dispose() {} }
public protocol HybridViewSpec_protocol: HybridObject {
    var parentReference: (any HybridViewSpec)? { get set }
}
open class HybridViewSpec_base {
    public var invalidations = 0
    public init() throws {}
    public func invalidateLayout() { invalidations += 1 }
}
public typealias HybridViewSpec = HybridViewSpec_protocol & HybridViewSpec_base
public protocol HybridGestureRecognizerSpec: AnyObject {}
public protocol Callback<Arguments, Return> {
    associatedtype Arguments
    associatedtype Return
    func callAndForget(_ arguments: Arguments)
}
public struct ArrayBuffer {
    public static func allocate(size: Int) -> ArrayBuffer { ArrayBuffer() }
    public static func copy(data: Data) -> ArrayBuffer { ArrayBuffer() }
    public func toData(copyIfNeeded: Bool) -> Data { Data() }
}
public final class RCTNvComponentView: UIView {
    public var nvSurfaceId: UInt32 { 1 }
    public var onNvEventBytes: ((String, Data) -> Void)?
    public var onNvIntrinsicSizeInvalidated: (() -> Void)?
    public var lastMinW: CGFloat = -1
    public var lastMinH: CGFloat = -1
    public var lastMaxW: CGFloat = -1
    public var lastMaxH: CGFloat = -1
    public func attachNvInterface(_ getInterface: (@convention(c) (UInt32) -> UnsafeRawPointer?)?, surfaceId: UInt32) -> Bool { true }
    public func teardownNvSession() {}
    public func measureNvSurface(withMinWidth minWidth: CGFloat, minHeight: CGFloat, maxWidth: CGFloat, maxHeight: CGFloat, outSize: UnsafeMutablePointer<CGSize>) -> Bool {
        lastMinW = minWidth; lastMinH = minHeight; lastMaxW = maxWidth; lastMaxH = maxHeight
        // Simulate a 200x40 wrapping surface whose height doubles when width < 100.
        let naturalW: CGFloat = min(200, maxWidth.isFinite ? maxWidth : 200)
        let w = max(minWidth, naturalW)
        let naturalH: CGFloat = w < 100 ? 80 : 40
        let h = max(minHeight, min(naturalH, maxHeight.isFinite ? maxHeight : naturalH))
        outSize.pointee = CGSize(width: w, height: h)
        return true
    }
    public func measureNvSurface(withMaxWidth maxWidth: CGFloat, maxHeight: CGFloat) -> CGSize { .zero }
    public func dispatchNvCustomEvent(_ eventName: String, payloadBytes: Data?) {}
    public func connectPairedEndpoint(_ uri: String, token: String, surfaceId: UInt32) throws {}
    public func applyNvPropsBytes(_ data: Data) -> Bool { true }
}
"#;

fn strip_nitro_imports(src: &str) -> String {
    src.replace("internal import Foundation\n", "import Foundation\n")
        .replace("internal import UIKit\n", "")
        .replace("internal import NitroLayout\n", "")
        .replace("internal import NitroModules\n", "")
        .replace("internal import NitroUIRenderer\n", "")
        .replace("internal import NativeViewAppleHost\n", "")
        .replace("internal import NativeViewHost\n", "")
}

#[test]
fn real_swiftc_verifies_nitro_ui_061_noncopyable_layout_node_and_measure_modes() {
    if !cfg!(target_os = "macos") {
        nativeview_test_support::skip("macos", "Nitro UI Swift compile test requires macOS");
        return;
    }
    if !Command::new("swiftc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        nativeview_test_support::skip("swiftc", "`swiftc` not found");
        return;
    }

    let root = repo_root();
    let bin_codec_swift = root.join("packages/core/host-swift/Sources/NativeViewHost/codec/Bin.swift");
    let dir = temp_dir("nitro_061_swift");

    // 1. RichCard: compile AND run a Swift driver testing zero-width, wrapping/at-most, exact,
    //    and undefined measurement combinations + `invalidateLayout()` (`NLLayoutIfNeeded`).
    let file = parse_hybrid_rust_spec(RICH_VIEW_SPEC).expect("parse rich view spec");
    let nitro = export_nitro_ui(&file, &file.views[0]).expect("export_nitro_ui");
    let rich_dir = dir.join("rich");
    std::fs::create_dir_all(&rich_dir).unwrap();
    let rich_gen = rich_dir.join("HybridNativeRichCard.swift");
    std::fs::write(&rich_gen, strip_nitro_imports(&nitro.ios_hybrid_swift.content)).unwrap();
    let rich_stubs = rich_dir.join("RichStubs.swift");
    std::fs::write(
        &rich_stubs,
        format!(
            r#"{NITRO_UI_061_SHARED_STUBS}
@_cdecl("nv_export_interface_rich_card")
public func nv_export_interface_rich_card_stub() -> (@convention(c) (UInt32) -> UnsafeRawPointer?) {{
    return {{ _ in nil }}
}}
public enum CardTone: Int32 {{ case neutral = 0, accent = 1, danger = 2 }}
public struct CardBadge {{
    public let badgeLabel: String
    public let badgeColor: Double
    public let tone: CardTone
    public let rawBytes: ArrayBuffer
    public let extra: ArrayBuffer
}}
public struct RichCardUpdateEvent {{
    public let count: Double
    public let tintRgba: Double
    public let tone: CardTone?
    public let badge: CardBadge
    public let badges: [CardBadge]
    public let optNums: [Double?]
    public let rawIcon: ArrayBuffer
    public let payload: ArrayBuffer
}}
public protocol HybridNativeRichCardSpec_protocol: HybridViewSpec_protocol {{}}
open class HybridNativeRichCardSpec_base: HybridViewSpec_base {{}}
public typealias HybridNativeRichCardSpec = HybridNativeRichCardSpec_protocol & HybridNativeRichCardSpec_base
"#
        ),
    )
    .unwrap();
    let driver = rich_dir.join("main.swift");
    std::fs::write(
        &driver,
        r#"import Foundation
func check(_ cond: Bool, _ msg: String) {
    if !cond {
        FileHandle.standardError.write(Data("FAIL: \(msg)\n".utf8))
        exit(1)
    }
}
let card = try HybridNativeRichCard()
let surface = card.view as! RCTNvComponentView
let measure = card.layoutNode.measureFn!

// Undefined: min=0, max=inf -> natural 200x40
let sUndef = measure(999, NLMeasureUndefined, 999, NLMeasureUndefined)
check(surface.lastMinW == 0 && surface.lastMaxW == .infinity, "undefined width passes [0, inf]")
check(sUndef == NLSize(width: 200, height: 40), "undefined natural size: \(sUndef)")

// Zero-width AtMost: min=0, max=0 (NOT infinity!) -> width=0, height wraps to 80
let sZero = measure(0, NLMeasureAtMost, 999, NLMeasureUndefined)
check(surface.lastMinW == 0 && surface.lastMaxW == 0, "zero-width AtMost preserves maxW=0, got \(surface.lastMaxW)")
check(sZero == NLSize(width: 0, height: 80), "zero-width wrapping size: \(sZero)")

// Bounded AtMost width=80 -> wraps to 80x80
let sWrap = measure(80, NLMeasureAtMost, 500, NLMeasureAtMost)
check(surface.lastMinW == 0 && surface.lastMaxW == 80, "at-most width passes [0, 80]")
check(sWrap == NLSize(width: 80, height: 80), "wrapping bounded size: \(sWrap)")

// Exact constraint: min=max=120x60
let sExact = measure(120, NLMeasureExactly, 60, NLMeasureExactly)
check(surface.lastMinW == 120 && surface.lastMaxW == 120, "exact width passes [120, 120]")
check(surface.lastMinH == 60 && surface.lastMaxH == 60, "exact height passes [60, 60]")
check(sExact == NLSize(width: 120, height: 60), "exact size: \(sExact)")

// Non-finite (NaN / +/-Inf) and negative incoming constraints must never propagate NaN/Inf.
let sNan = measure(.nan, NLMeasureExactly, -.infinity, NLMeasureAtMost)
check(surface.lastMinW == 0 && surface.lastMaxW == .infinity, "NaN width clamps minW=0, maxW=inf")
check(surface.lastMinH == 0 && surface.lastMaxH == .infinity, "-Inf height clamps minH=0, maxH=inf")
check(sNan.width.isFinite && sNan.height.isFinite, "non-finite constraints produce finite size: \(sNan)")

let sInf = measure(.infinity, NLMeasureExactly, -10, NLMeasureAtMost)
check(surface.lastMinW == 0 && surface.lastMaxW == .infinity, "+Inf width clamps minW=0, maxW=inf")
check(surface.lastMinH == 0 && surface.lastMaxH == 0, "negative height clamps maxH=0")
check(sInf.width.isFinite && sInf.height.isFinite, "Inf/negative constraints produce finite size: \(sInf)")

// Self-initiated relayout invokes invalidateLayout() (NLLayoutIfNeeded)
surface.onNvIntrinsicSizeInvalidated?()
check(card.invalidations == 1, "onNvIntrinsicSizeInvalidated must invoke invalidateLayout()")
"#,
    )
    .unwrap();
    let rich_bin = rich_dir.join("nitro_measure_test");
    let out1 = Command::new("swiftc")
        .arg(&bin_codec_swift)
        .arg(&rich_stubs)
        .arg(&rich_gen)
        .arg(&driver)
        .arg("-o")
        .arg(&rich_bin)
        .output()
        .expect("compile Nitro UI 0.6.1 Swift driver");
    assert!(
        out1.status.success(),
        "Nitro UI 0.6.1 Swift compile failed:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out1.stderr),
        nitro.ios_hybrid_swift.content
    );
    let run1 = Command::new(&rich_bin).output().expect("run Nitro UI 0.6.1 Swift driver");
    assert!(
        run1.status.success(),
        "Nitro UI 0.6.1 Swift measure test failed:\n{}",
        String::from_utf8_lossy(&run1.stderr)
    );

    // 2. Keyword fields & event params typecheck against the same deduplicated ~Copyable stub.
    let kw_spec = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.demo")]
pub mod kw_card {
    #[nv_hybrid_struct]
    pub struct KwItem { pub var: i32, pub default: String, pub class: bool }

    #[nv_hybrid_view(name = "KwCard", symbol = "nv_get_interface_kw_card")]
    pub trait KwCardSpec {
        #[prop(default = 0)]
        fn count(&self) -> i32;
        #[event]
        fn on_pick(&self, var: i32, default: String, class: KwItem);
    }
}
"#,
    )
    .expect("parse keyword spec");
    let kw_nitro = export_nitro_ui(&kw_spec, &kw_spec.views[0]).expect("export kw nitro");
    let kw_dir = dir.join("kw");
    std::fs::create_dir_all(&kw_dir).unwrap();
    let kw_gen = kw_dir.join("HybridNativeKwCard.swift");
    std::fs::write(&kw_gen, strip_nitro_imports(&kw_nitro.ios_hybrid_swift.content)).unwrap();
    let kw_stubs = kw_dir.join("KwStubs.swift");
    std::fs::write(
        &kw_stubs,
        format!(
            r#"{NITRO_UI_061_SHARED_STUBS}
public struct KwItem {{
    public let `var`: Double
    public let `default`: String
    public let `class`: Bool
}}
public struct KwCardPickEvent {{
    public let `var`: Double
    public let `default`: String
    public let `class`: KwItem
}}
public protocol HybridNativeKwCardSpec_protocol: HybridViewSpec_protocol {{}}
open class HybridNativeKwCardSpec_base: HybridViewSpec_base {{}}
public typealias HybridNativeKwCardSpec = HybridNativeKwCardSpec_protocol & HybridNativeKwCardSpec_base
"#
        ),
    )
    .unwrap();
    let out2 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(&bin_codec_swift)
        .arg(&kw_stubs)
        .arg(&kw_gen)
        .output()
        .expect("typecheck Nitro UI keyword Swift");
    assert!(
        out2.status.success(),
        "Nitro UI keyword Swift typecheck failed:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out2.stderr),
        kw_nitro.ios_hybrid_swift.content
    );

    // 3. Generated Kotlin guards non-finite constraints and gates markDirty() on setPropsBytes().
    let kt = &nitro.android_hybrid_kt.content;
    assert!(kt.contains("val finiteW = if (width.isFinite()) maxOf(0f, width) else 0f"), "{kt}");
    assert!(kt.contains("val finiteH = if (height.isFinite()) maxOf(0f, height) else 0f"), "{kt}");
    assert!(
        kt.contains("if (surfaceView.setPropsBytes(propsWriter.toByteArray())) {\n            nativeState.layoutNode.markDirty()\n        }"),
        "Kotlin syncProps must gate markDirty() on setPropsBytes():\n{kt}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
