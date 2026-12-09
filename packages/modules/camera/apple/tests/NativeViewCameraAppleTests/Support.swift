import CameraHybridAbi
import CNvAbi
import CoreVideo
import Foundation
import NativeViewHost
import XCTest

final class CameraTestBytesBox: @unchecked Sendable {
    var data = Data()
    var calls = 0
}

func cameraTestCollectBytes(ctx: UnsafeMutableRawPointer?, ptr: UnsafePointer<UInt8>?, len: Int) {
    guard let ctx else { return }
    let box = Unmanaged<CameraTestBytesBox>.fromOpaque(ctx).takeUnretainedValue()
    box.calls += 1
    if let ptr, len > 0 {
        box.data.append(ptr, count: len)
    }
}

final class CameraTestAsyncReplyBox: @unchecked Sendable {
    var status: Int32 = -999
    var bytes: [UInt8] = []
    var calls = 0
}

func cameraTestCollectAsync(
    ctx: UnsafeMutableRawPointer?,
    reqId: UInt64,
    status: Int32,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) {
    _ = reqId
    guard let ctx else { return }
    let box = Unmanaged<CameraTestAsyncReplyBox>.fromOpaque(ctx).takeUnretainedValue()
    box.calls += 1
    box.status = status
    box.bytes = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
}

final class CameraTestFrameBox: @unchecked Sendable {
    var frames: [(UInt32, NvVideoFrame)] = []
}

final class CameraTestEventBox: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [(NvSurfaceToken, UInt32, UInt32, [UInt8])] = []

    func append(target: NvSurfaceToken, serviceId: UInt32, eventId: UInt32, payload: [UInt8]) {
        lock.lock()
        items.append((target, serviceId, eventId, payload))
        lock.unlock()
    }

    func snapshot() -> [(NvSurfaceToken, UInt32, UInt32, [UInt8])] {
        lock.lock()
        let copy = items
        lock.unlock()
        return copy
    }
}

func cameraTestCaptureEvent(
    ctx: UnsafeMutableRawPointer?,
    target: NvSurfaceToken,
    serviceId: UInt32,
    eventId: UInt32,
    flags: UInt32,
    ptr: UnsafePointer<UInt8>?,
    len: Int
) -> Int32 {
    _ = flags
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CameraTestEventBox>.fromOpaque(ctx).takeUnretainedValue()
    let bytes = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.append(target: target, serviceId: serviceId, eventId: eventId, payload: bytes)
    return ModStatus.ok.rawValue
}

func cameraTestCaptureFrame(
    ctx: UnsafeMutableRawPointer?,
    sessionId: UInt32,
    frame: UnsafePointer<NvVideoFrame>?
) {
    guard let ctx, let frame else { return }
    let box = Unmanaged<CameraTestFrameBox>.fromOpaque(ctx).takeUnretainedValue()
    box.frames.append((sessionId, frame.pointee))
}

func cameraTestMakeNv12PixelBuffer(
    width: Int,
    height: Int,
    luma: UInt8,
    cb: UInt8,
    cr: UInt8
) throws -> CVPixelBuffer {
    let attrs: [CFString: Any] = [
        kCVPixelBufferIOSurfacePropertiesKey: [:],
        kCVPixelBufferMetalCompatibilityKey: true,
    ]
    var pbOut: CVPixelBuffer?
    let st = CVPixelBufferCreate(
        kCFAllocatorDefault,
        width,
        height,
        kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        attrs as CFDictionary,
        &pbOut
    )
    XCTAssertEqual(st, kCVReturnSuccess)
    let pb = try XCTUnwrap(pbOut)
    CVPixelBufferLockBaseAddress(pb, [])
    defer { CVPixelBufferUnlockBaseAddress(pb, []) }
    if let yBase = CVPixelBufferGetBaseAddressOfPlane(pb, 0) {
        let yStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 0)
        memset(yBase, Int32(luma), yStride * height)
    }
    if let uvBase = CVPixelBufferGetBaseAddressOfPlane(pb, 1) {
        let uvStride = CVPixelBufferGetBytesPerRowOfPlane(pb, 1)
        let uvHeight = CVPixelBufferGetHeightOfPlane(pb, 1)
        let ptr = uvBase.assumingMemoryBound(to: UInt8.self)
        for row in 0..<uvHeight {
            let rowPtr = ptr.advanced(by: row * uvStride)
            var x = 0
            while x + 1 < width {
                rowPtr[x] = cb
                rowPtr[x + 1] = cr
                x += 2
            }
        }
    }
    return pb
}
