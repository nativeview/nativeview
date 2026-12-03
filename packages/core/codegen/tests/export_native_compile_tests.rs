//! Real native compiler verification for generated view export targets:
//! 1. `clang++ -DNVE_WITH_RN_FABRIC=1 -std=c++20 -fobjc-arc -Wall -Wextra -Werror` on generated
//!    iOS Fabric `<Name>ComponentView.generated.mm` against minimal Fabric stub headers + real
//!    `hosts/ios-shell`, `packages/backends/apple`, and `packages/core/host-cxx/include`.
//! 2. `swiftc -typecheck` on generated SwiftUI (`export_swiftui`) and Nitro UI
//!    (`export_nitro_ui`) Swift files against real `NveHost/BinCodec.swift` and minimal framework
//!    stubs, catching definite-initialization, `Data`/`UnsafeRawBufferPointer`, and API drift.

use std::path::{Path, PathBuf};
use std::process::Command;

use nve_codegen::{export_nitro_ui, export_rn, export_swiftui, parse_hybrid_rust_spec};

const RICH_VIEW_SPEC: &str = r#"
#[nve_hybrid_spec(namespace = "dev.nve.demo")]
pub mod rich_card {
    #[nve_hybrid_enum]
    #[repr(u32)]
    pub enum CardTone {
        Neutral = 0,
        Accent = 1,
        Danger = 2,
    }

    #[nve_hybrid_struct]
    pub struct CardBadge {
        pub badge_label: String,
        pub badge_color: u32,
        pub tone: CardTone,
        pub raw_bytes: Vec<u8>,
        pub extra: NveValue,
    }

    #[nve_hybrid_view(name = "RichCard", symbol = "nve_get_interface_rich_card")]
    pub trait RichCardSpec {
        #[prop(default = 0)]
        fn count(&self) -> i32;
        #[prop(default = 0xFF112233)]
        fn tint_rgba(&self) -> u32;
        #[prop(default = 3)]
        fn opt_limit(&self) -> Option<i32>;
        #[prop(default = CardTone::Neutral)]
        fn tone(&self) -> CardTone;
        #[prop]
        fn badge(&self) -> Option<CardBadge>;
        #[prop]
        fn tags(&self) -> Vec<String>;
        #[prop]
        fn raw_icon(&self) -> Vec<u8>;
        #[prop]
        fn payload(&self) -> NveValue;

        #[event]
        fn on_update(
            &self,
            count: i32,
            tint_rgba: u32,
            tone: Option<CardTone>,
            badge: CardBadge,
            badges: Vec<CardBadge>,
            opt_nums: Vec<Option<i32>>,
            raw_icon: Vec<u8>,
            payload: NveValue,
        );
        #[event]
        fn on_reset(&self);

        fn apply_state(&self, count: i32, badge: CardBadge, icon: Vec<u8>, extra: NveValue);
        fn reset(&self);
    }
}
"#;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nve_export_native_compile_{tag}_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn real_clang_compiles_rn_ios_with_fabric_enabled() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let probe = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--find", "clang++"])
        .output();
    if !probe.is_ok_and(|o| o.status.success()) {
        return;
    }

    let root = repo_root();
    let gen_hdr = root.join("packages/core/host-cxx/include/nve/generated/nve_runtime_abi.generated.h");
    if !gen_hdr.is_file() {
        return;
    }

    let file = parse_hybrid_rust_spec(RICH_VIEW_SPEC).expect("parse rich view spec");
    let rn = export_rn(&file, &file.views[0]).expect("export_rn");
    let dir = temp_dir("rn_fabric_ios");

    // Separate include roots for `React/` vs `react/` (case-insensitive APFS on macOS).
    let stubs_react = dir.join("stubs_react");
    let stubs_fabric = dir.join("stubs_fabric");
    let react_dir = stubs_react.join("React");
    let comp_dir = stubs_fabric.join("react/renderer/components").join(nve_codegen::rn_codegen_spec_name(&file));
    let core_dir = stubs_fabric.join("react/renderer/core");
    let folly_dir = stubs_fabric.join("folly");
    std::fs::create_dir_all(&react_dir).unwrap();
    std::fs::create_dir_all(&comp_dir).unwrap();
    std::fs::create_dir_all(&core_dir).unwrap();
    std::fs::create_dir_all(&folly_dir).unwrap();

    std::fs::write(
        folly_dir.join("dynamic.h"),
        r#"#pragma once
#include <cstdint>
#include <map>
#include <string>
#include <vector>
namespace folly {
struct dynamic {
  static constexpr struct ArrayTag {} array{};
  static constexpr struct ObjectTag {} object{};
  dynamic() = default;
  dynamic(std::nullptr_t) {}
  dynamic(bool) {}
  dynamic(int) {}
  dynamic(int64_t) {}
  dynamic(double) {}
  dynamic(std::string) {}
  dynamic(ArrayTag) {}
  dynamic(ObjectTag) {}
  bool isNull() const { return true; }
  bool isBool() const { return false; }
  bool isInt() const { return false; }
  bool isDouble() const { return false; }
  bool isString() const { return false; }
  bool isArray() const { return false; }
  bool isObject() const { return false; }
  bool asBool() const { return false; }
  int64_t asInt() const { return 0; }
  double asDouble() const { return 0.0; }
  const std::string &getString() const { static std::string s; return s; }
  std::string asString() const { return {}; }
  size_t size() const { return 0; }
  void push_back(dynamic) {}
  const dynamic *begin() const { return nullptr; }
  const dynamic *end() const { return nullptr; }
  std::vector<std::pair<dynamic, dynamic>> items() const { return {}; }
  dynamic &operator[](std::string) { static dynamic d; return d; }
};
}
"#,
    )
    .unwrap();

    std::fs::write(
        react_dir.join("RCTViewComponentView.h"),
        r#"#pragma once
#import <UIKit/UIKit.h>
#include <memory>
namespace facebook::react {
using Float = float;
struct Size { Float width{0}; Float height{0}; };
struct Rect { Size size{}; };
struct LayoutMetrics { Rect frame{}; Float pointScaleFactor{2.0f}; };
struct LayoutContext {};
struct LayoutConstraints;
struct Props { using Shared = std::shared_ptr<const Props>; };
struct EventEmitter { using Shared = std::shared_ptr<const EventEmitter>; };
struct ShadowNodeTraits {
  enum Trait { LeafYogaNode = 1, MeasurableYogaNode = 2 };
  void set(Trait) {}
};
struct ComponentDescriptorProvider {};
template <typename T> ComponentDescriptorProvider concreteComponentDescriptorProvider() { return {}; }
}
@protocol RCTComponentViewProtocol <NSObject>
@end
@interface RCTViewComponentView : UIView <RCTComponentViewProtocol> {
 @protected
  facebook::react::Props::Shared _props;
  facebook::react::EventEmitter::Shared _eventEmitter;
}
- (void)updateProps:(facebook::react::Props::Shared const &)props oldProps:(facebook::react::Props::Shared const &)oldProps;
- (void)updateLayoutMetrics:(const facebook::react::LayoutMetrics &)layoutMetrics oldLayoutMetrics:(const facebook::react::LayoutMetrics &)oldLayoutMetrics;
- (void)prepareForRecycle;
@end
"#,
    )
    .unwrap();
    std::fs::write(react_dir.join("RCTConversions.h"), "#pragma once\n").unwrap();
    std::fs::write(
        core_dir.join("LayoutConstraints.h"),
        r#"#pragma once
#import <React/RCTViewComponentView.h>
namespace facebook::react {
struct LayoutConstraints {
  Size minimumSize{};
  Size maximumSize{};
  Size clamp(Size s) const { return s; }
};
}
"#,
    )
    .unwrap();

    std::fs::write(
        comp_dir.join("Props.h"),
        r#"#pragma once
#include <folly/dynamic.h>
#include <optional>
#include <string>
#include <vector>
#include <React/RCTViewComponentView.h>
namespace facebook::react {
struct RichCardBadgeStruct {
  std::string badgeLabel{};
  int badgeColor{0};
  int tone{0};
  std::vector<int> rawBytes{};
  folly::dynamic extra{};
};
struct RichCardProps final : public Props {
  int count{0};
  int tintRgba{0};
  std::optional<int> optLimit{3};
  int tone{0};
  std::optional<RichCardBadgeStruct> badge{};
  std::vector<std::string> tags{};
  std::vector<int> rawIcon{};
  folly::dynamic payload{};
  std::string pairUrl{};
  std::string pairToken{};
};
}
"#,
    )
    .unwrap();
    std::fs::write(
        comp_dir.join("EventEmitters.h"),
        r#"#pragma once
#include "Props.h"
namespace facebook::react {
struct RichCardEventEmitter : public EventEmitter {
  struct OnUpdate {
    int count{0};
    int tintRgba{0};
    std::optional<int> tone{};
    RichCardBadgeStruct badge{};
    std::vector<RichCardBadgeStruct> badges{};
    std::vector<std::optional<int>> optNums{};
    std::vector<int> rawIcon{};
    folly::dynamic payload{};
  };
  struct OnReset {};
  void onUpdate(OnUpdate) const {}
  void onReset(OnReset) const {}
};
}
"#,
    )
    .unwrap();
    std::fs::write(
        comp_dir.join("ShadowNodes.h"),
        r#"#pragma once
#include "Props.h"
namespace facebook::react {
class RichCardShadowNode {
 public:
  virtual ~RichCardShadowNode() = default;
  static ShadowNodeTraits BaseTraits() { return {}; }
  const RichCardProps &getConcreteProps() const { static RichCardProps p; return p; }
  virtual Size measureContent(const LayoutContext &, const LayoutConstraints &) const { return {}; }
};
}
"#,
    )
    .unwrap();
    std::fs::write(
        comp_dir.join("ComponentDescriptors.h"),
        r#"#pragma once
namespace facebook::react {
template <typename ShadowNodeT> class ConcreteComponentDescriptor {};
}
"#,
    )
    .unwrap();
    std::fs::write(comp_dir.join("RCTComponentViewHelpers.h"), "#pragma once\n").unwrap();

    let mm_path = dir.join(&rn.ios_component_view_mm.relative_path);
    std::fs::write(&mm_path, &rn.ios_component_view_mm.content).unwrap();

    let obj_path = dir.join("RichCardComponentView.o");
    let out = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "clang++"])
        .args(["-std=c++20", "-fobjc-arc", "-Wall", "-Wextra", "-Werror"])
        .arg("-DNVE_WITH_RN_FABRIC=1")
        .arg(format!("-I{}", stubs_react.display()))
        .arg(format!("-I{}", stubs_fabric.display()))
        .arg(format!("-I{}", root.join("hosts/ios-shell").display()))
        .arg(format!("-I{}", root.join("packages/backends/apple").display()))
        .arg(format!(
            "-I{}",
            root.join("packages/core/host-cxx/include").display()
        ))
        .arg("-c")
        .arg(&mm_path)
        .arg("-o")
        .arg(&obj_path)
        .output()
        .expect("invoke xcrun clang++");

    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "Generated iOS Fabric ObjC++ failed to compile with -DNVE_WITH_RN_FABRIC=1:\n{stderr}\n--- source ---\n{}",
        rn.ios_component_view_mm.content
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn real_swiftc_typechecks_generated_swiftui_and_nitro_ui() {
    if !cfg!(target_os = "macos") {
        return;
    }
    let probe = Command::new("swiftc").arg("--version").output();
    if !probe.is_ok_and(|o| o.status.success()) {
        return;
    }

    let root = repo_root();
    let file = parse_hybrid_rust_spec(RICH_VIEW_SPEC).expect("parse rich view spec");
    let sw = export_swiftui(&file, &file.views[0]).expect("export_swiftui");
    let nitro = export_nitro_ui(&file, &file.views[0]).expect("export_nitro_ui");
    let dir = temp_dir("swift_typecheck");

    // 1. SwiftUI typecheck with minimal NveSwiftUI stubs matching real signatures.
    let swiftui_dir = dir.join("swiftui");
    std::fs::create_dir_all(&swiftui_dir).unwrap();
    let swiftui_gen = swiftui_dir.join(&sw.swift_view.relative_path);
    // Strip `import NveSwiftUI` / `import SwiftUI` when compiling single-module with local stubs.
    let swiftui_src = sw
        .swift_view
        .content
        .replace("import SwiftUI\n", "")
        .replace("import NveSwiftUI\n", "");
    std::fs::write(&swiftui_gen, &swiftui_src).unwrap();
    let swiftui_stubs = swiftui_dir.join("Stubs.swift");
    std::fs::write(
        &swiftui_stubs,
        r#"import Foundation
public protocol View { associatedtype Body: View; var body: Self.Body { get } }
extension Never: View { public var body: Never { fatalError() } }
public struct NveValue: Sendable {}
public final class NveDirectArena {
    public func writeValue(_ v: NveBinValue) throws -> NveValue { NveValue() }
}
public struct NveDirectPropsBuilder {
    public let arena = NveDirectArena()
    public mutating func write(_ key: StaticString, value: NveValue) {}
    public mutating func writeNull(_ key: StaticString) {}
    public mutating func write(_ key: StaticString, _ value: Bool) {}
    public mutating func write<I: SignedInteger>(_ key: StaticString, _ value: I) {}
    public mutating func write<U: UnsignedInteger>(_ key: StaticString, _ value: U) {}
    public mutating func write<F: BinaryFloatingPoint>(_ key: StaticString, _ value: F) {}
    public mutating func write(_ key: StaticString, _ value: String) {}
    public mutating func write(_ key: StaticString, _ value: Data) {}
    public mutating func write<P: NveDirectEncodable>(_ key: StaticString, nested value: P) throws {}
}
public protocol NveDirectEncodable {
    var directPropCount: Int { get }
    func encodeDirect(into builder: inout NveDirectPropsBuilder) throws
}
public enum NveBinValue: Sendable, Equatable {
    case null, bool(Bool), int64(Int64), float64(Double), string(String), bytes(Data)
    case array([NveBinValue]), map([(String, NveBinValue)])
    public static func == (lhs: NveBinValue, rhs: NveBinValue) -> Bool { true }
}
public struct NveBinValueView {
    public var isNull: Bool { false }
    public var boolValue: Bool? { nil }
    public var int64Value: Int64? { nil }
    public var numberValue: Double? { nil }
    public var stringValue: String? { nil }
    public var bytesValue: UnsafeRawBufferPointer? { nil }
    public var arrayCount: Int? { nil }
    public func arrayElement(at index: Int) -> NveBinValueView? { nil }
    public func mapValue(forKey key: String) -> NveBinValueView? { nil }
    public func toOwned() -> NveBinValue { .null }
    public static func withParsed<R>(_ data: Data, _ body: (NveBinValueView) throws -> R) throws -> R {
        try body(NveBinValueView())
    }
}
public protocol ObservableObject: AnyObject {}
public struct NveEvent {
    public enum Kind { case custom }
    public let kind: Kind = .custom
    public let name: String? = nil
    public func withBinValueView<R>(_ body: (NveBinValueView) throws -> R) throws -> R? {
        try body(NveBinValueView())
    }
}
public final class NveSurfaceController {
    public init() {}
    public func dispatchCommand(name: String, value: NveBinValue) {}
}
public struct NveSurfaceRepresentable<P: NveDirectEncodable>: View {
    public typealias Body = Never
    public var body: Never { fatalError() }
    public init(componentName: String, vtableSymbol: String, directProps: P, controller: NveSurfaceController?, onEvent: @escaping (NveEvent) -> Void) {}
}
"#,
    )
    .unwrap();

    let out1 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(&swiftui_stubs)
        .arg(&swiftui_gen)
        .output()
        .expect("invoke swiftc for SwiftUI");
    assert!(
        out1.status.success(),
        "Generated SwiftUI file failed `swiftc -typecheck`:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out1.stderr),
        sw.swift_view.content
    );

    // 2. Nitro UI Swift typecheck against REAL `NveHost/BinCodec.swift` + minimal NitroUI/UIKit stubs!
    let nitro_dir = dir.join("nitro");
    std::fs::create_dir_all(&nitro_dir).unwrap();
    let nitro_gen = nitro_dir.join("HybridNativeRichCard.swift");
    let nitro_src = nitro
        .ios_hybrid_swift
        .content
        .replace("internal import Foundation\n", "import Foundation\n")
        .replace("internal import UIKit\n", "")
        .replace("internal import NitroLayout\n", "")
        .replace("internal import NitroModules\n", "")
        .replace("internal import NitroUIRenderer\n", "")
        .replace("internal import NveAppleHost\n", "")
        .replace("internal import NveHost\n", "");
    std::fs::write(&nitro_gen, &nitro_src).unwrap();
    let nitro_stubs = nitro_dir.join("NitroStubs.swift");
    std::fs::write(
        &nitro_stubs,
        r#"import Foundation
import CoreGraphics
open class UIView { public init(frame: CGRect) {} }
public struct NLNodeRef {}
public func NLMarkDirty(_ ref: NLNodeRef) {}
public struct LayoutNode { public let ref = NLNodeRef(); public init() {} }
public protocol HybridViewSpec: AnyObject {}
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
public enum CardTone: Int32 { case neutral = 0, accent = 1, danger = 2 }
public struct CardBadge {
    public let badgeLabel: String
    public let badgeColor: Double
    public let tone: CardTone
    public let rawBytes: ArrayBuffer
    public let extra: ArrayBuffer
}
public struct RichCardUpdateEvent {
    public let count: Double
    public let tintRgba: Double
    public let tone: CardTone?
    public let badge: CardBadge
    public let badges: [CardBadge]
    public let optNums: [Double?]
    public let rawIcon: ArrayBuffer
    public let payload: ArrayBuffer
}
open class HybridNativeRichCardSpec { public init() throws {} }
public func nve_export_interface_rich_card() -> (@convention(c) (UInt32) -> UnsafeRawPointer?)? { nil }
public final class RCTNveComponentView: UIView {
    public var nveSurfaceId: UInt32 { 1 }
    public var onNveEventBytes: ((String, Data) -> Void)?
    public var onNveIntrinsicSizeInvalidated: (() -> Void)?
    public func attachNveInterface(_ getInterface: (@convention(c) (UInt32) -> UnsafeRawPointer?)?, surfaceId: UInt32) -> Bool { true }
    public func teardownNveSession() {}
    public func measureNveSurface(withMaxWidth maxWidth: CGFloat, maxHeight: CGFloat) -> CGSize { .zero }
    public func dispatchNveCustomEvent(_ eventName: String, payloadBytes: Data?) {}
    public func connectPairedEndpoint(_ uri: String, token: String, surfaceId: UInt32) throws {}
    public func applyNvePropsBytes(_ data: Data) -> Bool { true }
}
"#,
    )
    .unwrap();

    let bin_codec_swift = root.join("packages/core/host-swift/Sources/NveHost/BinCodec.swift");
    let out2 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(&bin_codec_swift)
        .arg(&nitro_stubs)
        .arg(&nitro_gen)
        .output()
        .expect("invoke swiftc for Nitro UI Swift");
    assert!(
        out2.status.success(),
        "Generated Nitro UI Swift file failed `swiftc -typecheck` against real BinCodec.swift:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out2.stderr),
        nitro.ios_hybrid_swift.content
    );

    // 3. Nitro UI Swift typecheck with Swift/Kotlin keyword fields & event params + weak parentReference + dispose().
    let kw_spec = parse_hybrid_rust_spec(
        r#"
#[nve_hybrid_spec(namespace = "dev.nve.demo")]
pub mod kw_card {
    #[nve_hybrid_struct]
    pub struct KwItem {
        pub var: i32,
        pub default: String,
        pub class: bool,
    }

    #[nve_hybrid_view(name = "KwCard", symbol = "nve_get_interface_kw_card")]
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
    let kw_dir = dir.join("nitro_kw");
    std::fs::create_dir_all(&kw_dir).unwrap();
    let kw_gen = kw_dir.join("HybridNativeKwCard.swift");
    let kw_src = kw_nitro
        .ios_hybrid_swift
        .content
        .replace("internal import Foundation\n", "import Foundation\n")
        .replace("internal import UIKit\n", "")
        .replace("internal import NitroLayout\n", "")
        .replace("internal import NitroModules\n", "")
        .replace("internal import NitroUIRenderer\n", "")
        .replace("internal import NveAppleHost\n", "")
        .replace("internal import NveHost\n", "");
    std::fs::write(&kw_gen, &kw_src).unwrap();
    let kw_stubs = kw_dir.join("KwStubs.swift");
    std::fs::write(
        &kw_stubs,
        r#"import Foundation
import CoreGraphics
open class UIView { public init(frame: CGRect) {} }
public struct NLNodeRef {}
public func NLMarkDirty(_ ref: NLNodeRef) {}
public struct LayoutNode { public let ref = NLNodeRef(); public init() {} }
public protocol HybridObject: AnyObject { func dispose() }
extension HybridObject { public func dispose() {} }
public protocol HybridViewSpec_protocol: HybridObject {
    var parentReference: (any HybridViewSpec)? { get set }
}
open class HybridViewSpec_base { public init() throws {} }
public typealias HybridViewSpec = HybridViewSpec_protocol & HybridViewSpec_base
public protocol HybridGestureRecognizerSpec: AnyObject {}
public protocol Callback<Arguments, Return> {
    associatedtype Arguments
    associatedtype Return
    func callAndForget(_ arguments: Arguments)
}
public struct KwItem {
    public let `var`: Double
    public let `default`: String
    public let `class`: Bool
}
public struct KwCardPickEvent {
    public let `var`: Double
    public let `default`: String
    public let `class`: KwItem
}
public protocol HybridNativeKwCardSpec_protocol: HybridViewSpec_protocol {}
open class HybridNativeKwCardSpec_base: HybridViewSpec_base {}
public typealias HybridNativeKwCardSpec = HybridNativeKwCardSpec_protocol & HybridNativeKwCardSpec_base
public func nve_export_interface_kw_card() -> (@convention(c) (UInt32) -> UnsafeRawPointer?)? { nil }
public final class RCTNveComponentView: UIView {
    public var nveSurfaceId: UInt32 { 1 }
    public var onNveEventBytes: ((String, Data) -> Void)?
    public var onNveIntrinsicSizeInvalidated: (() -> Void)?
    public func attachNveInterface(_ getInterface: (@convention(c) (UInt32) -> UnsafeRawPointer?)?, surfaceId: UInt32) -> Bool { true }
    public func teardownNveSession() {}
    public func measureNveSurface(withMaxWidth maxWidth: CGFloat, maxHeight: CGFloat) -> CGSize { .zero }
    public func dispatchNveCustomEvent(_ eventName: String, payloadBytes: Data?) {}
    public func connectPairedEndpoint(_ uri: String, token: String, surfaceId: UInt32) throws {}
    public func applyNvePropsBytes(_ data: Data) -> Bool { true }
}
"#,
    )
    .unwrap();
    let out3 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(&bin_codec_swift)
        .arg(&kw_stubs)
        .arg(&kw_gen)
        .output()
        .expect("invoke swiftc for Nitro UI keyword Swift");
    assert!(
        out3.status.success(),
        "Generated Nitro UI keyword Swift file failed `swiftc -typecheck`:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out3.stderr),
        kw_nitro.ios_hybrid_swift.content
    );

    let _ = std::fs::remove_dir_all(&dir);
}
