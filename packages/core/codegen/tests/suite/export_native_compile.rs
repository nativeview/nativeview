//! Real native compiler verification for generated view export targets:
//! 1. `clang++ -DNV_WITH_RN_FABRIC=1 -std=c++20 -fobjc-arc -Wall -Wextra -Werror` on generated
//!    iOS Fabric `<Name>ComponentView.generated.mm` against minimal Fabric stub headers + real
//!    `hosts/ios-shell`, `packages/backends/apple`, and `packages/core/host-cxx/include`.
//! 2. Generated SwiftUI (`export_swiftui`) compiled against the real `NativeViewHost` and
//!    `NativeViewHostAbi` modules with only the view layer stubbed, then run.
//! 3. `swiftc -typecheck` on generated Nitro UI (`export_nitro_ui`) Swift against the real
//!    `NativeViewHost/codec/Bin.swift` and minimal framework stubs.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::common::swift::{SWIFT_STRICT, build_host_swift};
use nativeview_codegen::{export_nitro_ui, export_rn, export_swiftui, parse_hybrid_rust_spec};

const RICH_VIEW_SPEC: &str = r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.demo")]
pub mod rich_card {
    #[nv_hybrid_enum]
    #[repr(u32)]
    pub enum CardTone {
        Neutral = 0,
        Accent = 1,
        Danger = 2,
    }

    #[nv_hybrid_struct]
    pub struct CardBadge {
        pub badge_label: String,
        pub badge_color: u32,
        pub tone: CardTone,
        pub raw_bytes: Vec<u8>,
        pub extra: NvValue,
    }

    #[nv_hybrid_view(name = "RichCard", symbol = "nv_get_interface_rich_card")]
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
        fn payload(&self) -> NvValue;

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
            payload: NvValue,
        );
        #[event]
        fn on_reset(&self);

        fn apply_state(&self, count: i32, badge: CardBadge, icon: Vec<u8>, extra: NvValue, limit: Option<i32>);
        fn reset(&self);
    }
}
"#;

/// Drives the generated `RichCardView`, its controller, props and events.
const SWIFTUI_EXPORT_PROGRAM: &str = r#"
import Foundation
import NativeViewHost
import NativeViewHostAbi

public protocol View { associatedtype Body: View; var body: Self.Body { get } }
extension Never: View { public var body: Never { fatalError() } }
public protocol ObservableObject: AnyObject {}

/// Records what the generated code sends.
public final class NvSurfaceController {
    var commands: [(name: String, value: DynamicValue)] = []
    func dispatchCommand(name: String, value: DynamicValue) { commands.append((name, value)) }
    func dispatchCommand(name: String) { commands.append((name, DynamicValue())) }
}

public struct NvSurfaceRepresentable: View {
    let push: () throws -> Int
    let onEvent: (BatchEvent) -> Void

    init<P: NvDirectEncodable & Equatable>(
        componentName: String, vtableSymbol: String, directProps: P, controller: NvSurfaceController?,
        onEvent: @escaping (BatchEvent) -> Void
    ) {
        push = { try directProps.withDirectEntries { $0.count } }
        self.onEvent = onEvent
    }

    public var body: Never { fatalError() }
}

func check(_ ok: Bool, _ what: String) {
    if !ok {
        FileHandle.standardError.write(Data("FAILED: \(what)\n".utf8))
        exit(1)
    }
}

let badge = CardBadge(badgeLabel: "new", badgeColor: 7, tone: .danger, rawBytes: [1, 2], extra: try DynamicValue(any: [1]))
let surface = NvSurfaceController()
let controller = RichCardController(inner: surface)
controller.applyState(count: -3, badge: badge, icon: [9], extra: DynamicValue())
controller.applyState(count: 4, badge: badge, icon: [], extra: DynamicValue(), limit: 5)
controller.reset()
check(surface.commands.map(\.name) == ["apply_state", "apply_state", "reset"], "every command is sent")
var omitted = surface.commands[0].value.reader
check(try omitted.beginMap() == 4, "a nil argument is left out")
check(try surface.commands[0].value.reader.field("limit") == nil, "no limit key")
var limit = try surface.commands[1].value.reader.field("limit")
check(try limit?.readI64() == 5, "a present argument is sent")
var sent = try surface.commands[1].value.reader.field("badge")!
check(try CardBadge.decodeBin(from: &sent) == badge, "structs round-trip")

var updates: [RichCardUpdateEvent] = []
var resets = 0
let view = RichCardView(
    badge: badge, tags: ["a"], rawIcon: [1], payload: DynamicValue(), onUpdate: { updates.append($0) }, onReset: { resets += 1 })
let mounted = view.body as! NvSurfaceRepresentable
check(try mounted.push() == 8, "every prop is pushed")
let event = RichCardUpdateEvent(
    count: 2, tintRgba: 3, tone: .accent, badge: badge, badges: [badge, CardBadge()], optNums: [1, nil], rawIcon: [4],
    payload: try DynamicValue(any: "p"))
var batch = EventBatchBuilder()
batch.pushCustom(surface: 1, node: 1, timestamp: 1, name: "on_update", data: try DynamicValue(encoding: { try event.encodeBin(into: &$0) }).bytes)
batch.pushCustom(surface: 1, node: 1, timestamp: 1, name: "onReset", data: DynamicValue().bytes)
batch.pushCustom(surface: 1, node: 1, timestamp: 1, name: "on_update", data: [0xFF] as [UInt8])
batch.pushCustom(surface: 1, node: 1, timestamp: 1, name: "unknown", data: DynamicValue().bytes)
batch.pushPress(surface: 1, node: 1, timestamp: 1, x: 0, y: 0)
for e in batch.events { mounted.onEvent(e) }
check(updates == [event], "a well-formed update arrives once; a malformed one is dropped")
check(resets == 1, "events match by any wire alias")
"#;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("resolve repo root")
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_export_native_compile_{tag}_{}",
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
    let gen_hdr = root.join("packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h");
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
    let comp_dir = stubs_fabric.join("react/renderer/components").join(nativeview_codegen::rn_codegen_spec_name(&file));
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
        .arg("-DNV_WITH_RN_FABRIC=1")
        .arg(format!("-I{}", stubs_react.display()))
        .arg(format!("-I{}", stubs_fabric.display()))
        .arg(format!("-I{}", root.join("hosts/ios-shell").display()))
        .arg(format!("-I{}", root.join("packages/backends/apple/include").display()))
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
        "Generated iOS Fabric ObjC++ failed to compile with -DNV_WITH_RN_FABRIC=1:\n{stderr}\n--- source ---\n{}",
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

    // 1. SwiftUI view over the real `NativeViewHost` / `NativeViewHostAbi` modules; only the view layer
    //    is a stub. The program sends commands, pushes props and decodes an event.
    let swiftui_dir = dir.join("swiftui");
    std::fs::create_dir_all(&swiftui_dir).unwrap();
    let host = build_host_swift(&swiftui_dir, &[]);
    let swiftui_gen = swiftui_dir.join(&sw.swift_view.relative_path);
    let swiftui_src = sw
        .swift_view
        .content
        .replace("import SwiftUI\n", "")
        .replace(
            "#if os(watchOS)\nimport NativeViewWatchOS\n#else\nimport NativeViewApple\n#endif\n",
            "",
        );
    std::fs::write(&swiftui_gen, &swiftui_src).unwrap();
    let swiftui_main = swiftui_dir.join("main.swift");
    std::fs::write(&swiftui_main, SWIFTUI_EXPORT_PROGRAM).unwrap();
    let swiftui_bin = swiftui_dir.join("export");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT).arg(&swiftui_main).arg(&swiftui_gen).arg("-o").arg(&swiftui_bin);
    host.search_args(&mut cmd);
    host.lib_args(&mut cmd);
    let out1 = cmd.output().expect("invoke swiftc for SwiftUI");
    assert!(
        out1.status.success(),
        "Generated SwiftUI file failed to compile:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out1.stderr),
        sw.swift_view.content
    );
    let run = Command::new(&swiftui_bin).output().expect("run the generated SwiftUI view");
    assert!(run.status.success(), "generated SwiftUI view misbehaves:\n{}", String::from_utf8_lossy(&run.stderr));

    // 2. Nitro UI Swift typecheck against REAL `NativeViewHost/codec/Bin.swift` + minimal NitroUI/UIKit stubs!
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
        .replace("internal import NativeViewAppleHost\n", "")
        .replace("internal import NativeViewHost\n", "");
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
public final class RCTNvComponentView: UIView {
    public var nvSurfaceId: UInt32 { 1 }
    public var onNvEventBytes: ((String, Data) -> Void)?
    public var onNvIntrinsicSizeInvalidated: (() -> Void)?
    public func attachNvInterface(_ getInterface: (@convention(c) (UInt32) -> UnsafeRawPointer?)?, surfaceId: UInt32) -> Bool { true }
    public func teardownNvSession() {}
    public func measureNvSurface(withMaxWidth maxWidth: CGFloat, maxHeight: CGFloat) -> CGSize { .zero }
    public func dispatchNvCustomEvent(_ eventName: String, payloadBytes: Data?) {}
    public func connectPairedEndpoint(_ uri: String, token: String, surfaceId: UInt32) throws {}
    public func applyNvPropsBytes(_ data: Data) -> Bool { true }
}
"#,
    )
    .unwrap();

    let bin_codec_swift = root.join("packages/core/host-swift/Sources/NativeViewHost/codec/Bin.swift");
    let out2 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(bin_codec_swift.with_file_name("TypedRethrows.swift"))
        .arg(&bin_codec_swift)
        .arg(&nitro_stubs)
        .arg(&nitro_gen)
        .output()
        .expect("invoke swiftc for Nitro UI Swift");
    assert!(
        out2.status.success(),
        "Generated Nitro UI Swift file failed `swiftc -typecheck` against real Bin.swift:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out2.stderr),
        nitro.ios_hybrid_swift.content
    );

    // 3. Nitro UI Swift typecheck with Swift/Kotlin keyword fields & event params + weak parentReference + dispose().
    let kw_spec = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.demo")]
pub mod kw_card {
    #[nv_hybrid_struct]
    pub struct KwItem {
        pub var: i32,
        pub default: String,
        pub class: bool,
    }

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
        .replace("internal import NativeViewAppleHost\n", "")
        .replace("internal import NativeViewHost\n", "");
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
public final class RCTNvComponentView: UIView {
    public var nvSurfaceId: UInt32 { 1 }
    public var onNvEventBytes: ((String, Data) -> Void)?
    public var onNvIntrinsicSizeInvalidated: (() -> Void)?
    public func attachNvInterface(_ getInterface: (@convention(c) (UInt32) -> UnsafeRawPointer?)?, surfaceId: UInt32) -> Bool { true }
    public func teardownNvSession() {}
    public func measureNvSurface(withMaxWidth maxWidth: CGFloat, maxHeight: CGFloat) -> CGSize { .zero }
    public func dispatchNvCustomEvent(_ eventName: String, payloadBytes: Data?) {}
    public func connectPairedEndpoint(_ uri: String, token: String, surfaceId: UInt32) throws {}
    public func applyNvPropsBytes(_ data: Data) -> Bool { true }
}
"#,
    )
    .unwrap();
    let out3 = Command::new("swiftc")
        .args(["-typecheck", "-parse-as-library"])
        .arg(bin_codec_swift.with_file_name("TypedRethrows.swift"))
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

/// Swift arrays carry no length in their type, so the generated props check every `[T; N]`, also inside
/// options and lists.
#[test]
fn swiftui_props_check_fixed_arrays_at_every_depth() {
    let file = parse_hybrid_rust_spec(
        r#"
#[nativeview_hybrid_spec(namespace = "io.github.nativeview.demo")]
pub mod shapes {
    #[nv_hybrid_view(name = "Shape", symbol = "nv_get_interface_shape")]
    pub trait ShapeSpec {
        #[prop]
        fn corners(&self) -> [f32; 4];
        #[prop]
        fn origin(&self) -> Option<[f32; 2]>;
        #[prop]
        fn points(&self) -> Vec<[f32; 2]>;
        #[prop]
        fn names(&self) -> Vec<String>;
    }
}
"#,
    )
    .expect("parse shape spec");
    let swift = export_swiftui(&file, &file.views[0]).expect("export_swiftui").swift_view.content;
    for expected in [
        "        try BinError.requireCount(self.corners.count, exactly: 4)\n",
        "        if let v2 = self.origin {\n            try BinError.requireCount(v2.count, exactly: 2)\n        }\n",
        "        for v2 in self.points {\n            try BinError.requireCount(v2.count, exactly: 2)\n        }\n",
    ] {
        assert!(swift.contains(expected), "missing:\n{expected}\nin:\n{swift}");
    }
    assert!(!swift.contains("in self.names {"), "a list without fixed arrays needs no check");
}
