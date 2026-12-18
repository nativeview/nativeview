import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSwiftUI
import NativeViewTextInputApple
import NativeViewTextInputSwiftUI

public let kShowcaseSpansResourceId: UInt32 = 600

/// In-memory scene backing `NvSceneCanvasView` + `NvTextInputOverlayComponent`.
internal final class TextInputSceneState: SceneSurface, @unchecked Sendable {
    private var currentInputNodeId: NodeId = .null
    private var currentConfig = TextInputShowcaseConfig()
    private var currentStageSize = CGSize(width: 520, height: 132)
    private var onDispatchedEvents: (@Sendable ([NativeViewSwiftUI.NvEvent]) -> Void)?

    internal var inputNodeId: NodeId {
        withLock { currentInputNodeId }
    }

    internal var currentValue: String {
        withLock { currentConfig.value }
    }

    func setEventObserver(_ observer: (@Sendable ([NativeViewSwiftUI.NvEvent]) -> Void)?) {
        withLock { onDispatchedEvents = observer }
    }

    func rebuild(config: TextInputShowcaseConfig, stageSize: CGSize) -> NodeId {
        withLock { rebuildLocked(config: config, stageSize: stageSize) }
    }

    private func rebuildLocked(config: TextInputShowcaseConfig, stageSize: CGSize) -> NodeId {
        currentConfig = config
        currentStageSize = stageSize

        clearNodes()
        nextFrame()

        let width = max(120.0, (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : 520.0)
        let fieldHeight: CGFloat = config.effectiveMultiline ? 116.0 : 44.0
        let height = max(fieldHeight, (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : fieldHeight)

        let root = addNode(parent: .null, rect: CGRect(x: 0, y: 0, width: width, height: height))
        let input = addNode(parent: root, rect: CGRect(x: 0, y: 0, width: width, height: fieldHeight))
        setChildren(root, [input])
        currentInputNodeId = input

        let valueSpan = intern(config.value)
        let placeholderSpan = intern(config.placeholder)

        var spansBytes: [UInt8] = []
        var spansResId: UInt32 = 0
        if config.enableSpans {
            let spans = buildShowcaseSpans(for: config.value)
            if !spans.isEmpty {
                spansBytes = NvTextInputSpans.encode(spans)
                spansResId = kShowcaseSpansResourceId
            }
        }

        visual(root) { w in
            Self.put(&w, NvTables.Visual.background, Rgba.pack(248, 250, 252))
        }

        visual(input) { w in
            Self.put(&w, NvTables.Visual.background, Rgba.pack(255, 255, 255))
            Self.put(&w, NvTables.Visual.borderRadius, Float(8).bitPattern)
            Self.put(&w, NvTables.Visual.borderWidth, Float(1).bitPattern)
            Self.put(&w, NvTables.Visual.borderColor, Rgba.pack(148, 163, 184))
        }

        edit(
            NvTables.Layout.key,
            words: NvTables.Layout.words,
            sparse: !NvTables.Layout.dense,
            defaults: NvTables.Layout.defaults,
            input
        ) { w in
            Self.put(&w, NvTables.Layout.paddingLeft, Float(10).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingTop, Float(8).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingRight, Float(10).bitPattern & ~3)
            Self.put(&w, NvTables.Layout.paddingBottom, Float(8).bitPattern & ~3)
        }

        edit(
            NvTables.Typography.key,
            words: NvTables.Typography.words,
            sparse: !NvTables.Typography.dense,
            defaults: NvTables.Typography.defaults,
            input
        ) { w in
            Self.put(&w, NvTables.Typography.fontSize, Float(15).bitPattern)
            Self.put(&w, NvTables.Typography.color, Rgba.pack(15, 23, 42))
            if NvTables.Typography.fontSize.explicitBit != 0xFF {
                w[0] |= UInt32(1) << UInt32(NvTables.Typography.fontSize.explicitBit)
            }
            if NvTables.Typography.color.explicitBit != 0xFF {
                w[0] |= UInt32(1) << UInt32(NvTables.Typography.color.explicitBit)
            }
        }

        edit(
            NvTextInputTables.TextInput.key,
            words: NvTextInputTables.TextInput.words,
            sparse: !NvTextInputTables.TextInput.dense,
            defaults: NvTextInputTables.TextInput.defaults,
            input,
            primary: true
        ) { w in
            w[Int(NvTextInputTables.TextInput.eventsWord)] =
                NvTextInputTables.TextInput.Listeners.change | NvTextInputTables.TextInput.Listeners.submit
            Self.putStr(&w, NvTextInputTables.TextInput.value, valueSpan)
            Self.putStr(&w, NvTextInputTables.TextInput.placeholder, placeholderSpan)
            Self.put(&w, NvTextInputTables.TextInput.multiline, config.multiline ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.secure, config.secure ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.readOnly, config.readOnly ? 1 : 0)
            Self.put(&w, NvTextInputTables.TextInput.inputKind, config.inputKind.rawValue)
            Self.put(&w, NvTextInputTables.TextInput.inputMode, config.inputMode.rawValue)
            if let af = config.autofill {
                Self.put(&w, NvTextInputTables.TextInput.autofill, af.rawValue)
            }
            Self.put(&w, NvTextInputTables.TextInput.valueGen, config.valueGen)
            Self.put(&w, NvTextInputTables.TextInput.spans, spansResId)
        }

        resources = spansResId != 0 ? [spansResId: (NvTextInputTables.TextInput.spansResourceKind.value, spansBytes)] : [:]
        dirtyResources = spansResId != 0 ? [spansResId] : []
        return input
    }

    override func dispatch(_ reader: EventBatchReader) -> Bool {
        let events = reader.decodeEvents()
        let (observer, changed) = withLock {
            let inputId = currentInputNodeId
            var nextConfig = currentConfig
            var changed = false
            for ev in events {
                guard ev.nodeId == inputId.raw else { continue }
                if case let .tableText(table, eventId, text) = ev.payload,
                   table == NvTextInputTables.TextInput.key,
                   eventId == NvTextInputTables.TextInput.Event.change.rawValue
                {
                    nextConfig.value = text
                    changed = true
                }
            }
            if changed {
                _ = rebuildLocked(config: nextConfig, stageSize: currentStageSize)
            }
            return (onDispatchedEvents, changed)
        }
        observer?(events)
        return changed
    }
}

/// Main-actor controller owning one `NvSurfaceController` wired to `NvTextInputOverlayComponent`.
@MainActor
public final class TextInputSceneBridge: ObservableObject {
    public let controller: NvSurfaceController
    internal let sceneState: TextInputSceneState
    @Published public private(set) var config: TextInputShowcaseConfig
    @Published public private(set) var changeCount: Int = 0
    @Published public private(set) var submitCount: Int = 0
    @Published public private(set) var lastSubmitted: String = ""
    @Published public private(set) var lastValue: String = ""

    public static func defaultStageSize(for config: TextInputShowcaseConfig) -> CGSize {
        CGSize(width: 520, height: config.effectiveMultiline ? 124 : 52)
    }

    public init(config: TextInputShowcaseConfig = TextInputShowcaseConfig(), stageSize: CGSize? = nil) throws {
        let state = TextInputSceneState()
        self.sceneState = state
        self.config = config
        let resolvedSize = stageSize ?? Self.defaultStageSize(for: config)
        _ = state.rebuild(config: config, stageSize: resolvedSize)
        self.lastValue = config.value
        let components = NvSwiftUIComponentRegistry(overlays: [NvTextInputOverlayComponent()])
        self.controller = try NvSurfaceController(scene: state, components: components)
        self.controller.store.sync()
        state.setEventObserver { [weak self] events in
            if Thread.isMainThread {
                MainActor.assumeIsolated {
                    self?.recordEvents(events)
                }
            } else {
                Task { @MainActor [weak self] in
                    self?.recordEvents(events)
                }
            }
        }
    }

    public func apply(config: TextInputShowcaseConfig, stageSize: CGSize = CGSize(width: 520, height: 132)) {
        self.config = config
        _ = sceneState.rebuild(config: config, stageSize: stageSize)
        lastValue = config.value
        controller.store.sync()
    }

    public func selectPreset(_ preset: FieldPreset, stageSize: CGSize? = nil) {
        var next = config
        next.applyPreset(preset)
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public func setSecure(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.setSecure(on) }
    }

    public func setMultiline(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.multiline = on }
    }

    public func setReadOnly(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.readOnly = on }
    }

    public func setEnableSpans(_ on: Bool, stageSize: CGSize? = nil) {
        mutatePreservingLiveValue(stageSize: stageSize) { $0.enableSpans = on }
    }

    public func resetValue(stageSize: CGSize? = nil) {
        var next = config
        next.resetValue()
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public func clearValue(stageSize: CGSize? = nil) {
        var next = config
        next.clearValue()
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    private func mutatePreservingLiveValue(
        stageSize: CGSize?,
        _ mutate: (inout TextInputShowcaseConfig) -> Void
    ) {
        var next = config
        next.value = sceneState.currentValue
        mutate(&next)
        apply(config: next, stageSize: stageSize ?? Self.defaultStageSize(for: next))
    }

    public var inputNodeId: NodeId { sceneState.inputNodeId }

    private func recordEvents(_ events: [NativeViewSwiftUI.NvEvent]) {
        for ev in events {
            guard case let .tableText(table, eventId, text) = ev.payload,
                  table == NvTextInputTables.TextInput.key
            else { continue }
            if eventId == NvTextInputTables.TextInput.Event.change.rawValue {
                changeCount += 1
                let liveValue = sceneState.currentValue
                lastValue = liveValue
                config.value = liveValue
            } else if eventId == NvTextInputTables.TextInput.Event.submit.rawValue {
                submitCount += 1
                lastSubmitted = text
            }
        }
    }
}
