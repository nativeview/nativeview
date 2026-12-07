import Darwin
import Foundation
import NativeViewAppleHost
import NativeViewHost
import UIKit

@_silgen_name("nv_nitro_ui_kit_runtime_anchor")
private func nv_nitro_ui_kit_runtime_anchor() -> UnsafeRawPointer?

@_silgen_name("nv_export_interface_embed_card")
private func nv_export_interface_embed_card() -> (@convention(c) (UInt32) -> UnsafeRawPointer?)

private struct IncrementEvent {
  let newCount: Int64
  let source: String
}

private func collectLabels(in root: UIView) -> [UILabel] {
  var result: [UILabel] = []
  if let label = root as? UILabel {
    result.append(label)
  }
  for sub in root.subviews {
    result.append(contentsOf: collectLabels(in: sub))
  }
  return result
}

private func labelText(_ label: UILabel) -> String {
  label.attributedText?.string ?? label.text ?? ""
}

private func findLabel(in root: UIView, matching text: String) -> UILabel? {
  collectLabels(in: root).first { labelText($0) == text }
}

private func isDescendant(_ view: UIView?, of ancestor: UIView) -> Bool {
  var cur = view
  while let node = cur {
    if node === ancestor { return true }
    cur = node.superview
  }
  return false
}

private func pumpMainRunLoop(_ seconds: TimeInterval) {
  RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds))
}

private func encodeEmbedCardProps(
  title: String,
  count: Int64,
  tone: Int64,
  tags: [String],
  badgeLabel: String,
  badgeHighlighted: Bool
) throws -> Data {
  var writer = BinWriter()
  let rootMark = writer.beginMap(5)
  try writer.writeMapKey("title")
  try writer.writeStr(title)
  try writer.writeMapKey("count")
  writer.writeI64(count)
  try writer.writeMapKey("tone")
  writer.writeI64(tone)
  try writer.writeMapKey("tags")
  let tagsMark = try writer.beginArray(count: tags.count)
  for tag in tags {
    try writer.writeStr(tag)
  }
  try writer.end(tagsMark)
  try writer.writeMapKey("badge")
  let badgeMark = writer.beginMap(2)
  try writer.writeMapKey("label")
  try writer.writeStr(badgeLabel)
  try writer.writeMapKey("highlighted")
  writer.writeBool(badgeHighlighted)
  try writer.end(badgeMark)
  try writer.end(rootMark)
  return Data(writer.bytes)
}

private func encodeEmptyMap() throws -> Data {
  var writer = BinWriter()
  let mark = writer.beginMap(0)
  try writer.end(mark)
  return Data(writer.bytes)
}

private func decodeIncrementEvent(_ payload: Data) -> IncrementEvent? {
  let raw = [UInt8](payload)
  guard !raw.isEmpty else { return nil }
  do {
    var reader = BinReader(raw)
    guard try reader.peekTag() == .map else { return nil }
    var newCount: Int64 = -1
    var source = ""
    let count = try reader.beginMap()
    for _ in 0..<count {
      switch try reader.readMapKey() {
      case "new_count":
        if try reader.peekTag() == .i64 {
          newCount = try reader.readI64()
        } else {
          newCount = Int64(try reader.readF64())
        }
      case "source":
        source = try reader.readStr()
      default:
        try reader.skipValue()
      }
    }
    return IncrementEvent(newCount: newCount, source: source)
  } catch {
    return nil
  }
}

private func writeMarkerAndExit(passed: Bool, fields: [String: Any]) -> Never {
  var payload = fields
  payload["status"] = passed ? "PASS" : "FAIL"
  let jsonString: String
  if let data = try? JSONSerialization.data(withJSONObject: payload, options: [.sortedKeys]),
     let text = String(data: data, encoding: .utf8)
  {
    jsonString = text + "\n"
  } else {
    jsonString = "{\"status\":\"FAIL\",\"detail\":\"JSONSerialization failed\"}\n"
  }
  fputs("NV_NITRO_E2E_RESULT: \(jsonString)", passed ? stdout : stderr)
  fflush(stdout)
  fflush(stderr)
  if let path = ProcessInfo.processInfo.environment["NV_NITRO_E2E_RESULT_PATH"], !path.isEmpty {
    try? jsonString.write(toFile: path, atomically: true, encoding: .utf8)
  }
  _exit(passed ? 0 : 1)
}

@MainActor
private final class ProbeRunner {
  static let shared = ProbeRunner()
  private var started = false

  func startIfNeeded(in window: UIWindow) {
    guard !started else { return }
    started = true
    DispatchQueue.main.async {
      self.run(in: window)
    }
  }

  private func run(in window: UIWindow) {
    var fields: [String: Any] = [
      "runtime_anchor_resolved": false,
      "node_count": 0,
      "measured_size": [0.0, 0.0],
      "post_props_title": "",
      "post_props_count": "",
      "post_props_badge": "",
      "press_recognizer_attached": false,
      "hit_test_passed": false,
      "post_tap_count": "",
      "post_reset_count": "",
      "increment_event_count": 0,
      "tap_event_source": "",
      "reset_event_source": "",
      "teardown_deallocated": false,
      "detail": "",
    ]

    let fail: (String, RCTNvComponentView?) -> Never = { reason, view in
      view?.teardownNvSession()
      fields["detail"] = reason
      writeMarkerAndExit(passed: false, fields: fields)
    }

    guard nv_nitro_ui_kit_runtime_anchor() != nil else {
      fail("nv_nitro_ui_kit_runtime_anchor returned nil", nil)
    }
    fields["runtime_anchor_resolved"] = true

    weak var weakSurface: RCTNvComponentView?
    autoreleasepool {
      let vc = UIViewController()
      vc.view.backgroundColor = .black
      let surface = RCTNvComponentView(frame: CGRect(x: 0, y: 0, width: 390, height: 320))
      weakSurface = surface
      vc.view.addSubview(surface)
      window.rootViewController = vc
      window.makeKeyAndVisible()
      vc.view.layoutIfNeeded()
      pumpMainRunLoop(0.05)

      var incrementEvents: [IncrementEvent] = []
      surface.onNvEventBytes = { eventName, payloadBytes in
        if eventName == "on_increment",
           let ev = decodeIncrementEvent(payloadBytes)
        {
          incrementEvents.append(ev)
        }
      }

      guard surface.attachNvInterface(nv_export_interface_embed_card(), surfaceId: surface.nvSurfaceId) else {
        fail("attachNvInterface(nv_export_interface_embed_card) failed", surface)
      }
      surface.renderNvFrame()
      surface.layoutIfNeeded()
      pumpMainRunLoop(0.05)

      let initialNodeCount = Int(surface.nvNodeCount)
      fields["node_count"] = initialNodeCount
      guard initialNodeCount >= 5 else {
        fail("expected >= 5 rendered EmbedCard nodes, got \(initialNodeCount)", surface)
      }

      do {
        let propsBytes = try encodeEmbedCardProps(
          title: "Nitro Sim E2E",
          count: 4,
          tone: 1,
          tags: ["rust", "nitro-ui"],
          badgeLabel: "LIVE",
          badgeHighlighted: true
        )
        guard surface.applyNvPropsBytes(propsBytes) else {
          fail("applyNvPropsBytes returned false", surface)
        }
      } catch {
        fail("BinWriter props encoding failed: \(error)", surface)
      }

      surface.renderNvFrame()
      surface.layoutIfNeeded()
      pumpMainRunLoop(0.05)

      let allLabels = collectLabels(in: surface).map(labelText)
      guard findLabel(in: surface, matching: "Nitro Sim E2E") != nil else {
        fail("updated title label 'Nitro Sim E2E' not found; labels=\(allLabels)", surface)
      }
      guard findLabel(in: surface, matching: "Count: 4") != nil else {
        fail("updated count label 'Count: 4' not found; labels=\(allLabels)", surface)
      }
      guard findLabel(in: surface, matching: "LIVE") != nil else {
        fail("badge label 'LIVE' not found; labels=\(allLabels)", surface)
      }
      guard findLabel(in: surface, matching: "#rust") != nil,
            findLabel(in: surface, matching: "#nitro-ui") != nil
      else {
        fail("tag labels '#rust' / '#nitro-ui' not found; labels=\(allLabels)", surface)
      }
      fields["post_props_title"] = "Nitro Sim E2E"
      fields["post_props_count"] = "Count: 4"
      fields["post_props_badge"] = "LIVE"

      var measured = CGSize.zero
      guard surface.measureNvSurface(withMaxWidth: 390.0, maxHeight: 0.0, outSize: &measured),
            measured.width > 0, measured.height > 0
      else {
        fail("measureNvSurfaceWithMaxWidth failed or returned empty size: \(measured)", surface)
      }
      fields["measured_size"] = [Double(measured.width), Double(measured.height)]

      guard let incLabel = findLabel(in: surface, matching: "+1 Increment"),
            let incButton = incLabel.superview,
            incButton.tag > 0
      else {
        fail("could not find '+1 Increment' button subview with valid node tag", surface)
      }

      guard incButton.isUserInteractionEnabled,
            let pressRecognizer = incButton.gestureRecognizers?.first(where: {
              NSStringFromClass(type(of: $0)) == "NvAppleNodePressRecognizer"
            }),
            pressRecognizer.isEnabled,
            pressRecognizer.view === incButton
      else {
        fail("'+1 Increment' button missing enabled NvAppleNodePressRecognizer", surface)
      }
      fields["press_recognizer_attached"] = true

      let tapPoint = CGPoint(x: incButton.bounds.midX, y: incButton.bounds.midY)
      let surfacePoint = surface.convert(tapPoint, from: incButton)
      let hitView = surface.hitTest(surfacePoint, with: nil)
      guard isDescendant(hitView, of: incButton) else {
        fail("UIKit hitTest at '+1 Increment' center missed button, got \(String(describing: hitView))", surface)
      }
      fields["hit_test_passed"] = true

      surface.simulatePress(onNodeId: UInt32(incButton.tag), at: tapPoint)
      surface.renderNvFrame()
      pumpMainRunLoop(0.05)

      guard findLabel(in: surface, matching: "Count: 5") != nil else {
        let labels = collectLabels(in: surface).map(labelText)
        fail("tap did not increment count to 'Count: 5'; labels=\(labels)", surface)
      }
      fields["post_tap_count"] = "Count: 5"

      guard let tapEv = incrementEvents.last, tapEv.newCount == 5, tapEv.source == "button" else {
        fail("missing expected binary on_increment(5, 'button') event; events=\(incrementEvents)", surface)
      }
      fields["tap_event_source"] = tapEv.source

      do {
        surface.dispatchNvCustomEvent("reset_count", payloadBytes: try encodeEmptyMap())
      } catch {
        fail("failed encoding reset_count payload: \(error)", surface)
      }
      surface.renderNvFrame()
      pumpMainRunLoop(0.05)

      guard findLabel(in: surface, matching: "Count: 0") != nil else {
        let labels = collectLabels(in: surface).map(labelText)
        fail("reset_count did not reset count to 'Count: 0'; labels=\(labels)", surface)
      }
      fields["post_reset_count"] = "Count: 0"

      guard let resetEv = incrementEvents.last, resetEv.newCount == 0, resetEv.source == "reset" else {
        fail("missing expected binary on_increment(0, 'reset') event; events=\(incrementEvents)", surface)
      }
      fields["reset_event_source"] = resetEv.source
      fields["increment_event_count"] = incrementEvents.count

      surface.onNvEventBytes = nil
      surface.teardownNvSession()
      surface.removeFromSuperview()
      window.rootViewController = nil
    }
    pumpMainRunLoop(0.05)
    guard weakSurface == nil else {
      fail("RCTNvComponentView leaked after teardownNvSession + removeFromSuperview", nil)
    }
    fields["teardown_deallocated"] = true
    fields["detail"] = "all NitroUI kit SwiftPM + NvRuntime.xcframework + NvEmbedCardCore.xcframework + BinWriter/BinReader + UIKit live Simulator assertions passed"
    writeMarkerAndExit(passed: true, fields: fields)
  }
}

@objc(NvNitroUiKitE2ESceneDelegate)
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
  var window: UIWindow?

  func scene(
    _ scene: UIScene,
    willConnectTo session: UISceneSession,
    options connectionOptions: UIScene.ConnectionOptions
  ) {
    guard let windowScene = scene as? UIWindowScene else { return }
    let window = UIWindow(windowScene: windowScene)
    self.window = window
    ProbeRunner.shared.startIfNeeded(in: window)
  }
}

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
  func application(
    _ application: UIApplication,
    configurationForConnecting connectingSceneSession: UISceneSession,
    options: UIScene.ConnectionOptions
  ) -> UISceneConfiguration {
    let config = UISceneConfiguration(name: "Default Configuration", sessionRole: connectingSceneSession.role)
    config.delegateClass = SceneDelegate.self
    return config
  }
}
