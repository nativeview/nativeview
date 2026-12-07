import Foundation
import NativeViewHost
#if canImport(Metal)
import Metal

/// Reflected Metal struct member slot and zero-allocation uniform packer shared by `NvShaderMetalRenderer`.
internal enum NvMetalUniformPacker {
    private static let keyResolution = Key64.of("iResolution")
    private static let keyTime = Key64.of("iTime")
    private static let keyScale = Key64.of("iScale")

    enum Kind {
        case resolution, time, scale, float, float2, float3, float4, int
    }

    struct Slot {
        let key: Key64
        let name: String
        let offset: Int
        let size: Int
        let kind: Kind
        let defaultBytes: [UInt8]
    }

    static func reflectMember(
        _ member: MTLStructMember,
        defaults: [NvShaderMetalPresets.PresetUniformDefault]
    ) -> Slot? {
        let name = member.name
        let key = Key64.of(name)
        let kind: Kind
        let size: Int
        switch member.dataType {
        case .float:
            if key == keyTime && name == "iTime" { kind = .time }
            else if key == keyScale && name == "iScale" { kind = .scale }
            else { kind = .float }
            size = 4
        case .float2:
            kind = (key == keyResolution && name == "iResolution") ? .resolution : .float2
            size = 8
        case .float3:
            kind = .float3
            size = 12
        case .float4:
            kind = .float4
            size = 16
        case .int, .uint:
            kind = .int
            size = 4
        default:
            return nil
        }

        var defaultBytes = [UInt8](repeating: 0, count: 16)
        if let def = defaults.first(where: { $0.key == key && $0.name == name }) {
            encodeDefault(def.value, into: &defaultBytes)
        }
        return Slot(key: key, name: name, offset: member.offset, size: size, kind: kind, defaultBytes: defaultBytes)
    }

    private static func encodeDefault(_ value: NvShaderUniformValue, into out: inout [UInt8]) {
        func writeF32(_ f: Float, at off: Int) {
            let bits = NvShaderUniformValue.sanitizeFloat(f).bitPattern.littleEndian
            withUnsafeBytes(of: bits) { src in
                for i in 0..<4 { out[off + i] = src[i] }
            }
        }
        switch value.sanitized {
        case let .float(v):
            writeF32(v, at: 0)
        case let .vec2(v):
            writeF32(v.x, at: 0); writeF32(v.y, at: 4)
        case let .vec3(v):
            writeF32(v.x, at: 0); writeF32(v.y, at: 4); writeF32(v.z, at: 8)
        case let .vec4(v):
            writeF32(v.x, at: 0); writeF32(v.y, at: 4); writeF32(v.z, at: 8); writeF32(v.w, at: 12)
        case let .color(c):
            let f = NvShaderUniformValue.colorToFloat4(c)
            writeF32(f.x, at: 0); writeF32(f.y, at: 4); writeF32(f.z, at: 8); writeF32(f.w, at: 12)
        case let .int(i):
            let raw = UInt32(bitPattern: i).littleEndian
            withUnsafeBytes(of: raw) { src in
                for k in 0..<4 { out[k] = src[k] }
            }
        }
    }

    static func pack(
        slots: [Slot],
        totalSize: Int,
        width: Float,
        height: Float,
        timeS: Float,
        displayScale: Float,
        uniforms: NvShaderUniformsView?,
        into dst: UnsafeMutableRawBufferPointer
    ) {
        dst.initializeMemory(as: UInt8.self, repeating: 0)
        let w = NvShaderUniformValue.sanitizeFloat(width)
        let h = NvShaderUniformValue.sanitizeFloat(height)
        let t = NvShaderUniformValue.sanitizeFloat(timeS)
        let sc = NvShaderUniformValue.sanitizeFloat(displayScale > 0 ? displayScale : 1.0)

        @inline(__always)
        func storeF32(_ f: Float, at off: Int) {
            dst.storeBytes(of: NvShaderUniformValue.sanitizeFloat(f).bitPattern.littleEndian, toByteOffset: off, as: UInt32.self)
        }
        @inline(__always)
        func copyDefault(_ src: [UInt8], count: Int, at off: Int) {
            for i in 0..<count { dst[off + i] = src[i] }
        }

        for slot in slots {
            guard slot.offset + slot.size <= totalSize else { continue }
            switch slot.kind {
            case .resolution:
                storeF32(w, at: slot.offset); storeF32(h, at: slot.offset + 4)
            case .time:
                storeF32(t, at: slot.offset)
            case .scale:
                storeF32(sc, at: slot.offset)
            case .float:
                if let val = uniforms?.lookup(key: slot.key, name: slot.name)?.asFloat {
                    storeF32(val, at: slot.offset)
                } else {
                    copyDefault(slot.defaultBytes, count: 4, at: slot.offset)
                }
            case .float2:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asVec2 {
                    storeF32(v.x, at: slot.offset); storeF32(v.y, at: slot.offset + 4)
                } else {
                    copyDefault(slot.defaultBytes, count: 8, at: slot.offset)
                }
            case .float3:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asVec3 {
                    storeF32(v.x, at: slot.offset); storeF32(v.y, at: slot.offset + 4); storeF32(v.z, at: slot.offset + 8)
                } else {
                    copyDefault(slot.defaultBytes, count: 12, at: slot.offset)
                }
            case .float4:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asRgbaFloat4 {
                    storeF32(v.x, at: slot.offset); storeF32(v.y, at: slot.offset + 4)
                    storeF32(v.z, at: slot.offset + 8); storeF32(v.w, at: slot.offset + 12)
                } else {
                    copyDefault(slot.defaultBytes, count: 16, at: slot.offset)
                }
            case .int:
                if let iv = uniforms?.lookup(key: slot.key, name: slot.name)?.asInt {
                    dst.storeBytes(of: UInt32(bitPattern: iv).littleEndian, toByteOffset: slot.offset, as: UInt32.self)
                } else {
                    copyDefault(slot.defaultBytes, count: 4, at: slot.offset)
                }
            }
        }
    }
}
#endif
