import CNvAbi
import CoreGraphics
import CoreText
import Foundation
import NativeViewHost
import NativeViewHostAbi

/// CoreText dynamic font registration with refcounted handle ownership.
public final class AppleFontsHost: FontsProvider, @unchecked Sendable {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private enum Backing { case graphics(CGFont), fileUrl(URL) }
    private struct Entry { let info: RegisteredFont; let key: String; let backing: Backing }
    private struct RefEntry { var count: Int; let owned: Bool; let backing: Backing }

    private let lock = NSLock()
    private var entries: [UInt32: Entry] = [:]
    private var refCounts: [String: RefEntry] = [:]
    private var nextHandle: UInt32 = 1

    public init() {}

    deinit {
        let toDrop: [Backing] = lock.withLock {
            let owned = refCounts.values.filter(\.owned).map(\.backing)
            entries.removeAll(); refCounts.removeAll()
            return owned
        }
        for backing in toDrop { Self.unregisterBacking(backing) }
    }

    public static func install() {
        NvServiceRegistry.shared.registerProvider(AppleFontsHost(), for: FontsDirectConstants.serviceId)
    }

    private static func unregisterBacking(_ backing: Backing) {
        switch backing {
        case .graphics(let cgFont): CTFontManagerUnregisterGraphicsFont(cgFont, nil)
        case .fileUrl(let url): CTFontManagerUnregisterFontsForURL(url as CFURL, .process, nil)
        }
    }

    private static func inspectDescriptor(_ desc: CTFontDescriptor, fallbackFamily: String) -> (String, UInt16, FontStyle, Bool) {
        let family = (CTFontDescriptorCopyAttribute(desc, kCTFontFamilyNameAttribute) as? String)
            ?? (fallbackFamily.isEmpty ? "Unknown" : fallbackFamily)
        let traits = (CTFontDescriptorCopyAttribute(desc, kCTFontTraitsAttribute) as? [CFString: Any]) ?? [:]
        let rawWeight = (traits[kCTFontWeightTrait] as? Double) ?? 0.0
        let cssWeight = UInt16(max(100, min(900, Int((rawWeight + 1.0) * 400.0 + 100.0))))
        let symbolic = (traits[kCTFontSymbolicTrait] as? UInt32) ?? 0
        let style: FontStyle = (symbolic & CTFontSymbolicTraits.traitItalic.rawValue) != 0 ? .italic : .normal
        let ctFont = CTFontCreateWithFontDescriptor(desc, 12.0, nil)
        let axes = (CTFontCopyVariationAxes(ctFont) as? [[CFString: Any]]) ?? []
        return (family, cssWeight, style, !axes.isEmpty)
    }

    private func insertHandleLocked(key: String, backing: Backing, family: String, weight: UInt16, style: FontStyle, isVariable: Bool, register: () -> (Bool, Int?)) -> Result<RegisteredFont, DirectError> {
        if var existing = refCounts[key] {
            existing.count += 1
            refCounts[key] = existing
        } else {
            let (ok, errCode) = register()
            if ok {
                refCounts[key] = RefEntry(count: 1, owned: true, backing: backing)
            } else if errCode == CTFontManagerError.alreadyRegistered.rawValue {
                refCounts[key] = RefEntry(count: 1, owned: false, backing: backing)
            } else {
                return .failure(.status(ModStatus.codec.rawValue))
            }
        }
        let h = nextHandle; nextHandle = nextHandle == UInt32.max ? 1 : nextHandle + 1
        let item = RegisteredFont(handle: h, family: family, weight: weight, style: style, isVariable: isVariable)
        entries[h] = Entry(info: item, key: key, backing: backing)
        return .success(item)
    }

    public func capabilities(surface: NvSurfaceToken) throws -> FontCapabilities {
        FontCapabilities(registerBytes: true, registerFile: true, unregister: true, systemFamilies: true)
    }

    public func registerBytes(surface: NvSurfaceToken, requestId: UInt64, family: String, data: [UInt8], completion: @escaping Done<RegisteredFont>) {
        guard !data.isEmpty else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        let cfData = Data(data) as CFData
        guard let provider = CGDataProvider(data: cfData), let cgFont = CGFont(provider) else {
            completion(.failure(.status(ModStatus.codec.rawValue))); return
        }
        let descs = (CTFontManagerCreateFontDescriptorsFromData(cfData) as? [CTFontDescriptor]) ?? []
        let trimmed = family.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolved: (String, UInt16, FontStyle, Bool) = if let first = descs.first {
            Self.inspectDescriptor(first, fallbackFamily: trimmed)
        } else {
            (trimmed.isEmpty ? (cgFont.fullName as String? ?? "Unknown") : trimmed, 400, .normal, false)
        }
        let name = trimmed.isEmpty ? resolved.0 : trimmed
        let psKey = "cg:\((cgFont.postScriptName as String?) ?? (cgFont.fullName as String?) ?? name)"
        let result = lock.withLock {
            insertHandleLocked(key: psKey, backing: .graphics(cgFont), family: name, weight: resolved.1, style: resolved.2, isVariable: resolved.3) {
                var err: Unmanaged<CFError>?
                let ok = CTFontManagerRegisterGraphicsFont(cgFont, &err)
                return (ok, (err?.takeRetainedValue()).map { CFErrorGetCode($0) })
            }
        }
        completion(result)
    }

    public func registerFile(surface: NvSurfaceToken, requestId: UInt64, family: String, path: String, completion: @escaping Done<RegisteredFont>) {
        let trimmedPath = path.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedPath.isEmpty else { completion(.failure(.status(ModStatus.invalidArg.rawValue))); return }
        let url = URL(fileURLWithPath: trimmedPath).standardizedFileURL
        guard FileManager.default.fileExists(atPath: url.path) else {
            completion(.failure(.status(ModStatus.notFound.rawValue))); return
        }
        let descs = (CTFontManagerCreateFontDescriptorsFromURL(url as CFURL) as? [CTFontDescriptor]) ?? []
        let trimmedFam = family.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolved = descs.first.map { Self.inspectDescriptor($0, fallbackFamily: trimmedFam) }
            ?? (trimmedFam.isEmpty ? url.deletingPathExtension().lastPathComponent : trimmedFam, 400, .normal, false)
        let name = trimmedFam.isEmpty ? resolved.0 : trimmedFam
        let result = lock.withLock {
            insertHandleLocked(key: "url:\(url.path)", backing: .fileUrl(url), family: name, weight: resolved.1, style: resolved.2, isVariable: resolved.3) {
                var err: Unmanaged<CFError>?
                let ok = CTFontManagerRegisterFontsForURL(url as CFURL, .process, &err)
                return (ok, (err?.takeRetainedValue()).map { CFErrorGetCode($0) })
            }
        }
        completion(result)
    }

    public func unregister(surface: NvSurfaceToken, handle: UInt32) throws {
        let dropBacking: Backing? = try lock.withLock {
            guard let victim = entries.removeValue(forKey: handle) else {
                throw DirectError.status(ModStatus.notFound.rawValue)
            }
            guard var rc = refCounts[victim.key] else { return nil }
            rc.count -= 1
            if rc.count <= 0 {
                refCounts.removeValue(forKey: victim.key)
                return rc.owned ? rc.backing : nil
            }
            refCounts[victim.key] = rc
            return nil
        }
        if let dropBacking { Self.unregisterBacking(dropBacking) }
    }

    public func listRegistered(surface: NvSurfaceToken) throws -> [RegisteredFont] {
        lock.withLock { entries.values.map(\.info) }
    }

    public func listSystemFamilies(surface: NvSurfaceToken) throws -> [String] {
        ((CTFontManagerCopyAvailableFontFamilyNames() as? [String]) ?? []).sorted()
    }
}
