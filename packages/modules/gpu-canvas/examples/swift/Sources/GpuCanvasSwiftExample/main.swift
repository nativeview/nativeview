import CNvAbi
import Foundation
import NativeViewGpuCanvasApple
import NativeViewHost

private final class DemoGpuSurfaceProvider: GpuSurfaceProvider, @unchecked Sendable {
    private let state = NvLockedState<[UInt32: CpuFrameDescriptor]>([:])

    func capabilities(surface: NvSurfaceToken) throws -> GpuSurfaceCapabilities {
        GpuSurfaceCapabilities(
            supported: true,
            supportsCpuFallback: true,
            preferredBacking: .cpuBuffer
        )
    }

    func publishGpuFrame(surface: NvSurfaceToken, frame: GpuFrameDescriptor) throws {}

    func publishCpuFrame(
        surface: NvSurfaceToken,
        frame: CpuFrameDescriptor,
        pixels: [UInt8]
    ) throws {
        state.withLock { $0[frame.surfaceId] = frame }
    }

    func removeSurface(surface: NvSurfaceToken, surfaceId: UInt32) throws {
        _ = state.withLock { $0.removeValue(forKey: surfaceId) }
    }

    var isEmpty: Bool { state.withLock { $0.isEmpty } }
}

@main
enum GpuCanvasSwiftExample {
    static func main() throws {
        let provider = DemoGpuSurfaceProvider()
        NvServiceRegistry.shared.registerProvider(
            provider,
            for: GpuSurfaceDirectConstants.serviceId
        )
        defer { NvServiceRegistry.shared.clear() }

        // #region quickstart
        let gpu = GpuSurfaceClient()

        let caps = try gpu.capabilities()
        guard caps.supported else { return }

        let frame = CpuFrameDescriptor(
            surfaceId: 1,
            width: 2,
            height: 2,
            strideBytes: 8,
            pixelFormat: .rgba8,
            frameSeq: 1
        )
        let pixels = [UInt8](repeating: 0xFF, count: 16)
        try gpu.publishCpuFrame(frame: frame, pixels: pixels)
        try gpu.removeSurface(1)
        // #endregion quickstart

        precondition(provider.isEmpty)
        print("Swift GpuSurfaceClient example passed: preferred=\(caps.preferredBacking)")
    }
}
