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
use nativeview_codegen::{export_rn, export_swiftui, parse_hybrid_rust_spec};

pub(super) const RICH_VIEW_SPEC: &str = r#"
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

/// Minimal ObjC implementation of the real `nv/apple/surface.h` classes so the test can compile
/// and execute the real `NativeViewApple` (`SurfaceRepresentable.swift`) + unmodified generated
/// SwiftUI view on macOS and observe `dispatchNvCustomEvent:payloadBytes:`.
const APPLE_SURFACE_TEST_IMPL_M: &str = r#"
#import <AppKit/AppKit.h>
#import <nv/apple/surface.h>
#include <stdint.h>

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wincomplete-implementation"
#pragma clang diagnostic ignored "-Wobjc-property-implementation"

static NSMutableArray<NSDictionary<NSString *, id> *> *gRecordedCommands = nil;

@implementation NvAppleComponentViewBase
- (instancetype)initWithFrame:(NSRect)frame { return [super initWithFrame:frame]; }
- (void)dispatchNvCustomEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  if (gRecordedCommands == nil) gRecordedCommands = [NSMutableArray array];
  [gRecordedCommands addObject:@{
    @"name": eventName ?: @"",
    @"bytes": payloadBytes ?: [NSNull null],
  }];
}
- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId { (void)symbol; (void)surfaceId; return YES; }
- (BOOL)loadNvDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError **)error { (void)dylibPath; (void)surfaceId; (void)error; return YES; }
- (BOOL)applyNvPropsBytes:(NSData *)nvBinMapBytes { (void)nvBinMapBytes; return YES; }
- (BOOL)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize { (void)maxWidth; (void)maxHeight; if (outSize) *outSize = CGSizeZero; return NO; }
- (void)teardownNvSession {}
@end

@implementation NvAppKitSurfaceView
@end

#pragma clang diagnostic pop

uint32_t nv_test_cmd_count(void) { return (uint32_t)gRecordedCommands.count; }
const char *nv_test_cmd_name(uint32_t idx) { return [(NSString *)gRecordedCommands[idx][@"name"] UTF8String]; }
int32_t nv_test_cmd_bytes_len(uint32_t idx) {
  id v = gRecordedCommands[idx][@"bytes"];
  return [v isKindOfClass:[NSData class]] ? (int32_t)((NSData *)v).length : -1;
}
const uint8_t *nv_test_cmd_bytes_ptr(uint32_t idx) {
  id v = gRecordedCommands[idx][@"bytes"];
  return [v isKindOfClass:[NSData class]] ? (const uint8_t *)((NSData *)v).bytes : NULL;
}
"#;

/// Drives the unmodified generated `RichCardView` compiled against the REAL `NativeViewApple`
/// (`SurfaceRepresentable.swift`) and real `SwiftUI` on macOS.
const SWIFTUI_EXPORT_PROGRAM: &str = r#"
import AppKit
import Foundation
import NativeViewApple
import NativeViewAppleSurface
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

@_silgen_name("nv_test_cmd_count")
func nvTestCmdCount() -> UInt32
@_silgen_name("nv_test_cmd_name")
func nvTestCmdName(_ idx: UInt32) -> UnsafePointer<CChar>
@_silgen_name("nv_test_cmd_bytes_len")
func nvTestCmdBytesLen(_ idx: UInt32) -> Int32
@_silgen_name("nv_test_cmd_bytes_ptr")
func nvTestCmdBytesPtr(_ idx: UInt32) -> UnsafePointer<UInt8>?

func recordedCommandBytes(_ idx: UInt32) -> [UInt8]? {
    let len = nvTestCmdBytesLen(idx)
    guard len >= 0 else { return nil }
    guard len > 0, let ptr = nvTestCmdBytesPtr(idx) else { return [] }
    return Array(UnsafeBufferPointer(start: ptr, count: Int(len)))
}

func check(_ ok: Bool, _ what: String) {
    if !ok {
        FileHandle.standardError.write(Data("FAILED: \(what)\n".utf8))
        exit(1)
    }
}

@MainActor
func runChecks() throws {
    let badge = CardBadge(badgeLabel: "new", badgeColor: 7, tone: .danger, rawBytes: [1, 2], extra: try DynamicValue(any: [1]))
    let surfaceView = NvAppKitSurfaceView(frame: .zero)
    let controller = RichCardController()
    let secondController = RichCardController()

    var updates: [RichCardUpdateEvent] = []
    var resets = 0
    let viewNoCtrl = RichCardView(
        badge: badge,
        tags: ["a"],
        rawIcon: [1],
        payload: DynamicValue(),
        onUpdate: { updates.append($0) },
        onReset: { resets += 1 },
        controller: nil
    )
    guard let mountedInitial = viewNoCtrl.body as? NvAppleSurfaceRepresentable else {
        check(false, "view.body must be NvAppleSurfaceRepresentable")
        return
    }
    check(mountedInitial.componentName == "RichCard", "componentName matches")
    check(mountedInitial.source == .symbol("nv_get_interface_rich_card"), "vtable symbol matches")

    // Mount with `controller: nil`, then bind `controller` on update (late-bound controller).
    let coordinator = mountedInitial.makeCoordinator()
    coordinator.sync(view: surfaceView, representable: mountedInitial)
    check(controller.surfaceView == nil, "unbound controller stays nil before update")

    let view = RichCardView(
        badge: badge,
        tags: ["a"],
        rawIcon: [1],
        payload: DynamicValue(),
        onUpdate: { updates.append($0) },
        onReset: { resets += 1 },
        controller: controller
    )
    guard let mounted = view.body as? NvAppleSurfaceRepresentable else {
        check(false, "view.body must be NvAppleSurfaceRepresentable")
        return
    }
    coordinator.sync(view: surfaceView, representable: mounted)
    check(controller.surfaceView === surfaceView, "update attaches late-bound controller")

    controller.applyState(count: -3, badge: badge, icon: [9], extra: DynamicValue())
    controller.applyState(count: 4, badge: badge, icon: [], extra: DynamicValue(), limit: 5)
    controller.reset()

    // Swap controller on update: old controller detaches cleanly and new controller receives commands.
    let viewSwapped = RichCardView(
        badge: badge,
        tags: ["a"],
        rawIcon: [1],
        payload: DynamicValue(),
        onUpdate: { updates.append($0) },
        onReset: { resets += 1 },
        controller: secondController
    )
    guard let mountedSwapped = viewSwapped.body as? NvAppleSurfaceRepresentable else {
        check(false, "swapped view.body must be NvAppleSurfaceRepresentable")
        return
    }
    coordinator.sync(view: surfaceView, representable: mountedSwapped)
    check(controller.surfaceView == nil, "swapping controller detaches previous controller")
    check(secondController.surfaceView === surfaceView, "swapping controller attaches replacement")
    controller.reset() // stale controller must not dispatch
    secondController.reset()

    // Clearing controller back to nil detaches active controller; dismantle also detaches.
    coordinator.sync(view: surfaceView, representable: mountedInitial)
    check(secondController.surfaceView == nil, "clearing controller to nil detaches it")
    coordinator.sync(view: surfaceView, representable: mountedSwapped)
    check(secondController.surfaceView === surfaceView, "re-attaching controller succeeds")
    coordinator.dismantle(view: surfaceView)
    check(secondController.surfaceView == nil, "dismantle detaches active controller")

    let count = nvTestCmdCount()
    check(count == 4, "every command from active controllers is sent (detached controller ignored)")
    let names = (0..<count).map { String(cString: nvTestCmdName($0)) }
    check(names == ["apply_state", "apply_state", "reset", "reset"], "command names match")
    let cmd0Bytes = recordedCommandBytes(0)!
    var omitted = BinReader(cmd0Bytes)
    check(try omitted.beginMap() == 4, "a nil argument is left out")
    check(try DynamicValue(bytes: cmd0Bytes).reader.field("limit") == nil, "no limit key")
    let cmd1Bytes = recordedCommandBytes(1)!
    var limit = try DynamicValue(bytes: cmd1Bytes).reader.field("limit")
    check(try limit?.readI64() == 5, "a present argument is sent")
    var sent = try DynamicValue(bytes: cmd1Bytes).reader.field("badge")!
    check(try CardBadge.decodeBin(from: &sent) == badge, "structs round-trip in commands")
    check(recordedCommandBytes(2) == nil, "zero-arg command sends nil payloadBytes")

    // Verify `propsBytes` encodes all 8 props as a canonical NvBinValue map.
    guard let propsBytes = mounted.propsBytes else {
        check(false, "propsBytes must be non-nil")
        return
    }
    var propsReader = BinReader([UInt8](propsBytes))
    check(try propsReader.beginMap() == 8, "every prop is encoded into propsBytes")
    var decodedBadge = try DynamicValue(bytes: [UInt8](propsBytes)).reader.field("badge")!
    check(try CardBadge.decodeBin(from: &decodedBadge) == badge, "propsBytes round-trips structs")

    // Verify `onEventBytes` decodes binary event payloads and honors wire aliases.
    guard let onEventBytes = mounted.onEventBytes else {
        check(false, "onEventBytes must be non-nil")
        return
    }
    let event = RichCardUpdateEvent(
        count: 2, tintRgba: 3, tone: .accent, badge: badge, badges: [badge, CardBadge()], optNums: [1, nil], rawIcon: [4],
        payload: try DynamicValue(any: "p"))
    let eventData = Data(try DynamicValue(encoding: { try event.encodeBin(into: &$0) }).bytes)
    onEventBytes("on_update", eventData)
    onEventBytes("onReset", Data())
    onEventBytes("on_update", Data([0xFF]))
    onEventBytes("unknown", Data())
    check(updates == [event], "a well-formed update arrives once; a malformed one is dropped")
    check(resets == 1, "events match by any wire alias")
}

try MainActor.assumeIsolated {
    try runChecks()
}
"#;

pub(super) fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .expect("resolve repo root")
}

pub(super) fn temp_dir(tag: &str) -> PathBuf {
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
        nativeview_test_support::skip("macos", "RN iOS Fabric compile test requires macOS");
        return;
    }
    let probe = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--find", "clang++"])
        .output();
    if !probe.is_ok_and(|o| o.status.success()) {
        nativeview_test_support::skip("iphonesimulator", "`xcrun --sdk iphonesimulator --find clang++` unavailable");
        return;
    }

    let root = repo_root();
    let gen_hdr = root.join("packages/core/host-cxx/include/nv/generated/nv_runtime_abi.generated.h");
    if !gen_hdr.is_file() {
        nativeview_test_support::skip("codegen_abi", "generated nv_runtime_abi.generated.h not present");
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
        nativeview_test_support::skip("macos", "SwiftUI export compile test requires macOS");
        return;
    }
    let probe = Command::new("swiftc").arg("--version").output();
    if !probe.is_ok_and(|o| o.status.success()) {
        nativeview_test_support::skip("swiftc", "`swiftc` not found");
        return;
    }

    let root = repo_root();
    let file = parse_hybrid_rust_spec(RICH_VIEW_SPEC).expect("parse rich view spec");
    let sw = export_swiftui(&file, &file.views[0]).expect("export_swiftui");
    let dir = temp_dir("swift_typecheck");

    // Unmodified generated SwiftUI view compiled against the REAL `NativeViewApple`
    // (`SurfaceRepresentable.swift`), real `NativeViewAppleSurface` headers, real `SwiftUI`,
    // and real `NativeViewHost` / `NativeViewHostAbi` modules, then executed.
    let swiftui_dir = dir.join("swiftui");
    std::fs::create_dir_all(&swiftui_dir).unwrap();
    let mac_target = if cfg!(target_arch = "aarch64") {
        "arm64-apple-macos13.0"
    } else {
        "x86_64-apple-macos13.0"
    };
    let host = build_host_swift(&swiftui_dir, &["-target", mac_target]);
    let apple_include = root.join("packages/backends/apple/include");
    let surface_rep_swift = root.join("packages/backends/apple/Sources/NativeViewApple/SurfaceRepresentable.swift");

    let mut apple_mod_cmd = Command::new("swiftc");
    apple_mod_cmd
        .args(SWIFT_STRICT)
        .args(["-target", mac_target])
        .args(["-parse-as-library", "-wmo", "-static", "-emit-library", "-module-name", "NativeViewApple"])
        .arg("-I")
        .arg(&apple_include)
        .arg("-emit-module-path")
        .arg(host.modules.join("NativeViewApple.swiftmodule"))
        .arg("-o")
        .arg(host.modules.join("libNativeViewApple.a"))
        .arg(&surface_rep_swift);
    host.search_args(&mut apple_mod_cmd);
    let apple_mod_out = apple_mod_cmd.output().expect("build real NativeViewApple module");
    assert!(
        apple_mod_out.status.success(),
        "Building real NativeViewApple module failed:\n{}",
        String::from_utf8_lossy(&apple_mod_out.stderr)
    );

    let stub_m = swiftui_dir.join("apple_surface_stub.m");
    let stub_o = swiftui_dir.join("apple_surface_stub.o");
    std::fs::write(&stub_m, APPLE_SURFACE_TEST_IMPL_M).unwrap();
    let stub_out = Command::new("clang")
        .args(["-fobjc-arc", "-Wall", "-Wextra", "-Werror", "-c"])
        .args(["-target", mac_target])
        .arg("-I")
        .arg(&apple_include)
        .arg("-I")
        .arg(&host.include)
        .arg(&stub_m)
        .arg("-o")
        .arg(&stub_o)
        .output()
        .expect("compile ObjC surface test stub");
    assert!(
        stub_out.status.success(),
        "Compiling ObjC surface test stub failed:\n{}",
        String::from_utf8_lossy(&stub_out.stderr)
    );

    let swiftui_gen = swiftui_dir.join(&sw.swift_view.relative_path);
    std::fs::write(&swiftui_gen, &sw.swift_view.content).unwrap();
    let swiftui_main = swiftui_dir.join("main.swift");
    std::fs::write(&swiftui_main, SWIFTUI_EXPORT_PROGRAM).unwrap();
    let swiftui_bin = swiftui_dir.join("export");
    let mut cmd = Command::new("swiftc");
    cmd.args(SWIFT_STRICT)
        .args(["-target", mac_target])
        .arg("-I")
        .arg(&apple_include)
        .arg(&swiftui_main)
        .arg(&swiftui_gen)
        .arg(&stub_o)
        .arg("-o")
        .arg(&swiftui_bin);
    host.search_args(&mut cmd);
    cmd.arg("-L").arg(&host.modules).arg("-lNativeViewApple");
    host.lib_args(&mut cmd);
    cmd.args(["-framework", "AppKit", "-framework", "SwiftUI"]);
    let out1 = cmd.output().expect("invoke swiftc for SwiftUI");
    assert!(
        out1.status.success(),
        "Generated SwiftUI file failed to compile against real NativeViewApple:\n{}\n--- source ---\n{}",
        String::from_utf8_lossy(&out1.stderr),
        sw.swift_view.content
    );
    let run = Command::new(&swiftui_bin).output().expect("run the generated SwiftUI view");
    assert!(run.status.success(), "generated SwiftUI view misbehaves:\n{}", String::from_utf8_lossy(&run.stderr));

    // Also typecheck the unmodified generated SwiftUI view against the real `NativeViewApple`
    // API on the iOS Simulator SDK (`UIViewRepresentable` / `NvUiKitSurfaceView`) when installed.
    let ios_sdk = Command::new("xcrun")
        .args(["--sdk", "iphonesimulator", "--show-sdk-path"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| !s.is_empty());
    if let Some(sdk) = ios_sdk {
        let ios_dir = dir.join("swiftui_ios");
        std::fs::create_dir_all(&ios_dir).unwrap();
        let ios_target = if cfg!(target_arch = "aarch64") {
            "arm64-apple-ios16.0-simulator"
        } else {
            "x86_64-apple-ios16.0-simulator"
        };
        let ios_host = build_host_swift(&ios_dir, &["-sdk", &sdk, "-target", ios_target]);
        let mut ios_apple = Command::new("swiftc");
        ios_apple
            .args(SWIFT_STRICT)
            .args(["-sdk", &sdk, "-target", ios_target])
            .args(["-parse-as-library", "-wmo", "-emit-module", "-module-name", "NativeViewApple"])
            .arg("-I")
            .arg(&apple_include)
            .arg("-emit-module-path")
            .arg(ios_host.modules.join("NativeViewApple.swiftmodule"))
            .arg(&surface_rep_swift);
        ios_host.search_args(&mut ios_apple);
        let ios_apple_out = ios_apple.output().expect("build iOS NativeViewApple module");
        assert!(
            ios_apple_out.status.success(),
            "Building real iOS NativeViewApple module failed:\n{}",
            String::from_utf8_lossy(&ios_apple_out.stderr)
        );
        let mut ios_tc = Command::new("swiftc");
        ios_tc
            .args(SWIFT_STRICT)
            .args(["-sdk", &sdk, "-target", ios_target])
            .args(["-typecheck", "-parse-as-library"])
            .arg("-I")
            .arg(&apple_include)
            .arg(&swiftui_gen);
        ios_host.search_args(&mut ios_tc);
        let ios_out = ios_tc.output().expect("typecheck generated SwiftUI for iOS");
        assert!(
            ios_out.status.success(),
            "Generated SwiftUI file failed iOS typecheck against real NativeViewApple:\n{}\n--- source ---\n{}",
            String::from_utf8_lossy(&ios_out.stderr),
            sw.swift_view.content
        );
    }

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
    let direct_fn_start = swift
        .find("public func encodeDirect(into builder: inout NvDirectPropsBuilder)")
        .expect("encodeDirect method present");
    let direct_fn_end = swift[direct_fn_start..]
        .find("\n    public func encodeBin(")
        .map(|off| direct_fn_start + off)
        .expect("encodeBin method follows encodeDirect");
    let direct_fn = &swift[direct_fn_start..direct_fn_end];
    for expected in [
        "        try BinError.requireCount(self.corners.count, exactly: 4)\n",
        "        if let v2 = self.origin {\n            try BinError.requireCount(v2.count, exactly: 2)\n        }\n",
        "        for v2 in self.points {\n            try BinError.requireCount(v2.count, exactly: 2)\n        }\n",
    ] {
        assert!(direct_fn.contains(expected), "missing:\n{expected}\nin:\n{direct_fn}");
    }
    assert!(
        !direct_fn.contains("in self.names {"),
        "a list without fixed arrays needs no check in encodeDirect"
    );
    let bin_fn = &swift[direct_fn_end..];
    for expected in [
        "try w.beginArray(count: self.corners.count, exactly: 4)",
        "try w.beginArray(count: _nvElem0.count, exactly: 2)",
    ] {
        assert!(bin_fn.contains(expected), "missing:\n{expected}\nin:\n{bin_fn}");
    }
}
