import Foundation
import NativeViewHost
#if canImport(Metal)
import Metal

/// Reflected Metal fragment buffer binding (struct or direct constant) and byte-safe uniform packer
/// shared by `NvShaderMetalRenderer`.
internal enum NvMetalUniformPacker {
    private static let keyResolution = Key64.of("iResolution")
    private static let keyTime = Key64.of("iTime")
    private static let keyScale = Key64.of("iScale")

    enum Kind {
        case resolution, time, scale
        case float, float2, float3, float4
        case half, half2, half3, half4
        case int
    }

    struct Slot {
        let key: Key64
        let name: String
        let offset: Int
        let size: Int
        let kind: Kind
        let defaultBytes: [UInt8]
    }

    struct BufferBinding {
        let index: Int
        let size: Int
        let slots: [Slot]
    }

    /// Converts IEEE-754 binary32 to binary16 (round-to-nearest-even) portably across arm64 and x86_64.
    @inline(__always)
    static func floatToHalfBits(_ f: Float) -> UInt16 {
        let bits = NvShaderUniformValue.sanitizeFloat(f).bitPattern
        let sign = UInt16((bits >> 16) & 0x8000)
        let exp = Int((bits >> 23) & 0xFF) - 127
        let frac = bits & 0x007F_FFFF
        if exp > 15 {
            return sign | 0x7BFF // Clamp finite overflow to max finite half (65504.0)
        }
        if exp < -24 {
            return sign // Underflow to signed zero
        }
        if exp < -14 {
            // Subnormal binary16
            let sig = frac | 0x0080_0000
            let shift = UInt32(-14 - exp + 13)
            let halfBit: UInt32 = 1 << (shift - 1)
            let rem = sig & ((1 << shift) - 1)
            var mant = sig >> shift
            if rem > halfBit || (rem == halfBit && (mant & 1) != 0) {
                mant += 1
            }
            return sign | UInt16(mant)
        }
        let halfExp = UInt16(exp + 15) << 10
        let mant = frac >> 13
        let rem = frac & 0x1FFF
        var res = sign | halfExp | UInt16(mant)
        if rem > 0x1000 || (rem == 0x1000 && (mant & 1) != 0) {
            res &+= 1
        }
        return res
    }

    /// Reflects one scalar/vector `MTLDataType` at `offset` for either a struct member or a direct
    /// `constant` buffer binding. Returns `nil` for unsupported Metal data types.
    static func reflectSlot(
        name: String,
        dataType: MTLDataType,
        offset: Int,
        defaults: [NvShaderMetalPresets.PresetUniformDefault]
    ) -> Slot? {
        let key = Key64.of(name)
        let kind: Kind
        let size: Int
        switch dataType {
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
        case .half:
            if key == keyTime && name == "iTime" { kind = .time }
            else if key == keyScale && name == "iScale" { kind = .scale }
            else { kind = .half }
            size = 2
        case .half2:
            kind = (key == keyResolution && name == "iResolution") ? .resolution : .half2
            size = 4
        case .half3:
            kind = .half3
            size = 6
        case .half4:
            kind = .half4
            size = 8
        case .int, .uint:
            kind = .int
            size = 4
        case .short, .ushort:
            kind = .int
            size = 2
        case .char, .uchar:
            kind = .int
            size = 1
        default:
            return nil
        }

        var defaultBytes = [UInt8](repeating: 0, count: size)
        if let def = defaults.first(where: { $0.key == key && $0.name == name }) {
            encodeDefault(def.value, kind: kind, size: size, into: &defaultBytes)
        }
        return Slot(key: key, name: name, offset: offset, size: size, kind: kind, defaultBytes: defaultBytes)
    }

    static func reflectMember(
        _ member: MTLStructMember,
        defaults: [NvShaderMetalPresets.PresetUniformDefault]
    ) -> Slot? {
        reflectSlot(name: member.name, dataType: member.dataType, offset: member.offset, defaults: defaults)
    }

    /// Returns `true` only for Naga-synthesized MSL alignment padding (`char _pad<digits>[N]` /
    /// `uchar _pad<digits>[N]`), never skipping real user uniforms such as `float _padding`.
    static func isSyntheticNagaPadding(_ member: MTLStructMember) -> Bool {
        guard member.name.hasPrefix("_pad") else { return false }
        let suffix = member.name.utf8.dropFirst(4)
        guard !suffix.isEmpty, suffix.allSatisfy({ (0x30...0x39).contains($0) }) else {
            return false
        }
        guard member.dataType == .array, let arrayType = member.arrayType() else {
            return false
        }
        return arrayType.elementType == .char || arrayType.elementType == .uchar
    }

    /// Reflects ALL fragment bindings into packed uniform buffers. Returns `nil` if any binding or
    /// struct member is unsupported or exceeds `maxBytes` so Metal never draws with unbound buffers.
    static func reflectBindings(
        _ bindings: [any MTLBinding],
        maxBytes: Int,
        defaults: [NvShaderMetalPresets.PresetUniformDefault]
    ) -> [BufferBinding]? {
        var result: [BufferBinding] = []
        for binding in bindings {
            if !binding.isUsed { continue }
            guard binding.type == .buffer, let buf = binding as? any MTLBufferBinding else {
                return nil
            }
            let size = buf.bufferDataSize
            guard size > 0, size <= maxBytes else { return nil }
            var slots: [Slot] = []
            if let structType = buf.bufferStructType {
                for member in structType.members {
                    if isSyntheticNagaPadding(member) {
                        continue
                    }
                    guard let slot = reflectMember(member, defaults: defaults),
                          slot.offset >= 0, slot.offset + slot.size <= size
                    else {
                        return nil
                    }
                    slots.append(slot)
                }
            } else {
                guard let slot = reflectSlot(name: buf.name, dataType: buf.bufferDataType, offset: 0, defaults: defaults),
                      slot.size <= size
                else {
                    return nil
                }
                slots.append(slot)
            }
            result.append(BufferBinding(index: buf.index, size: size, slots: slots))
        }
        return result
    }

    private static func encodeDefault(_ value: NvShaderUniformValue, kind: Kind, size: Int, into out: inout [UInt8]) {
        func writeF32(_ f: Float, at off: Int) {
            let bits = NvShaderUniformValue.sanitizeFloat(f).bitPattern.littleEndian
            withUnsafeBytes(of: bits) { src in
                for i in 0..<4 { out[off + i] = src[i] }
            }
        }
        func writeF16(_ f: Float, at off: Int) {
            let bits = floatToHalfBits(f).littleEndian
            withUnsafeBytes(of: bits) { src in
                for i in 0..<2 { out[off + i] = src[i] }
            }
        }
        let isHalf = (kind == .half || kind == .half2 || kind == .half3 || kind == .half4)
        func writeScalar(_ f: Float, at off: Int) {
            if isHalf { writeF16(f, at: off) } else { writeF32(f, at: off) }
        }
        let stride = isHalf ? 2 : 4

        switch value.sanitized {
        case let .float(v):
            guard size >= stride else { return }
            writeScalar(v, at: 0)
        case let .vec2(v):
            guard size >= stride * 2 else { return }
            writeScalar(v.x, at: 0); writeScalar(v.y, at: stride)
        case let .vec3(v):
            guard size >= stride * 3 else { return }
            writeScalar(v.x, at: 0); writeScalar(v.y, at: stride); writeScalar(v.z, at: stride * 2)
        case let .vec4(v):
            guard size >= stride * 4 else { return }
            writeScalar(v.x, at: 0); writeScalar(v.y, at: stride)
            writeScalar(v.z, at: stride * 2); writeScalar(v.w, at: stride * 3)
        case let .color(c):
            guard size >= stride * 4 else { return }
            let f = NvShaderUniformValue.colorToFloat4(c)
            writeScalar(f.x, at: 0); writeScalar(f.y, at: stride)
            writeScalar(f.z, at: stride * 2); writeScalar(f.w, at: stride * 3)
        case let .int(i):
            guard size >= 4 else { return }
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

        // Write byte-by-byte so unaligned packed MSL struct fields (e.g. `uchar`/`half` + `packed_float2`)
        // never trap on misaligned `storeBytes(as: UInt32.self)`.
        @inline(__always)
        func storeU32LE(_ v: UInt32, at off: Int) {
            let le = v.littleEndian
            withUnsafeBytes(of: le) { src in
                dst[off] = src[0]
                dst[off + 1] = src[1]
                dst[off + 2] = src[2]
                dst[off + 3] = src[3]
            }
        }
        @inline(__always)
        func storeU16LE(_ v: UInt16, at off: Int) {
            let le = v.littleEndian
            withUnsafeBytes(of: le) { src in
                dst[off] = src[0]
                dst[off + 1] = src[1]
            }
        }
        @inline(__always)
        func storeF32(_ f: Float, at off: Int) {
            storeU32LE(NvShaderUniformValue.sanitizeFloat(f).bitPattern, at: off)
        }
        @inline(__always)
        func storeF16(_ f: Float, at off: Int) {
            storeU16LE(floatToHalfBits(f), at: off)
        }
        @inline(__always)
        func copyDefault(_ src: [UInt8], count: Int, at off: Int) {
            for i in 0..<count { dst[off + i] = src[i] }
        }

        for slot in slots {
            guard slot.offset >= 0, slot.offset + slot.size <= totalSize else { continue }
            switch slot.kind {
            case .resolution:
                if slot.size == 4 {
                    storeF16(w, at: slot.offset); storeF16(h, at: slot.offset + 2)
                } else {
                    storeF32(w, at: slot.offset); storeF32(h, at: slot.offset + 4)
                }
            case .time:
                if slot.size == 2 { storeF16(t, at: slot.offset) } else { storeF32(t, at: slot.offset) }
            case .scale:
                if slot.size == 2 { storeF16(sc, at: slot.offset) } else { storeF32(sc, at: slot.offset) }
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
            case .half:
                if let val = uniforms?.lookup(key: slot.key, name: slot.name)?.asFloat {
                    storeF16(val, at: slot.offset)
                } else {
                    copyDefault(slot.defaultBytes, count: 2, at: slot.offset)
                }
            case .half2:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asVec2 {
                    storeF16(v.x, at: slot.offset); storeF16(v.y, at: slot.offset + 2)
                } else {
                    copyDefault(slot.defaultBytes, count: 4, at: slot.offset)
                }
            case .half3:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asVec3 {
                    storeF16(v.x, at: slot.offset); storeF16(v.y, at: slot.offset + 2); storeF16(v.z, at: slot.offset + 4)
                } else {
                    copyDefault(slot.defaultBytes, count: 6, at: slot.offset)
                }
            case .half4:
                if let v = uniforms?.lookup(key: slot.key, name: slot.name)?.asRgbaFloat4 {
                    storeF16(v.x, at: slot.offset); storeF16(v.y, at: slot.offset + 2)
                    storeF16(v.z, at: slot.offset + 4); storeF16(v.w, at: slot.offset + 6)
                } else {
                    copyDefault(slot.defaultBytes, count: 8, at: slot.offset)
                }
            case .int:
                if let iv = uniforms?.lookup(key: slot.key, name: slot.name)?.asInt {
                    let raw = UInt32(bitPattern: iv)
                    if slot.size == 1 {
                        dst[slot.offset] = UInt8(truncatingIfNeeded: raw)
                    } else if slot.size == 2 {
                        storeU16LE(UInt16(truncatingIfNeeded: raw), at: slot.offset)
                    } else {
                        storeU32LE(raw, at: slot.offset)
                    }
                } else {
                    copyDefault(slot.defaultBytes, count: slot.size, at: slot.offset)
                }
            }
        }
    }
}
#endif
