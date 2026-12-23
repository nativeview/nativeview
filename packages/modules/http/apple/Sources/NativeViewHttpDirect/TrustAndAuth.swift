import CryptoKit
import Foundation
import NativeViewHost
import Security

/// TLS server-trust evaluation, SPKI SHA-256 certificate pinning, custom extra CA roots,
/// and OS Keychain / PKCS#12 mutual TLS client credentials across all 5 Apple OSes.
public enum AppleTlsTrust {
    /// Extracts the exact DER-encoded `SubjectPublicKeyInfo` TLV from a DER-encoded X.509 certificate.
    ///
    /// Works across RSA (all bit sizes), EC (P-256 / P-384 / P-521), and EdDSA certificates without
    /// algorithm-specific prefix tables.
    public static func extractSpkiDer(fromCertificateDer der: [UInt8]) -> [UInt8]? {
        var cursor = 0
        guard let certBody = readTlvValue(der, index: &cursor, expectedTag: 0x30) else {
            return nil
        }
        var tbsCursor = certBody.startIndex
        guard let tbsBody = readTlvValue(der, index: &tbsCursor, limit: certBody.endIndex, expectedTag: 0x30) else {
            return nil
        }

        var fieldCursor = tbsBody.startIndex
        let tbsEnd = tbsBody.endIndex

        // Optional explicit [0] version tag (0xA0)
        if fieldCursor < tbsEnd, der[fieldCursor] == 0xA0 {
            guard skipTlv(der, index: &fieldCursor, limit: tbsEnd) else { return nil }
        }
        // Skip: serialNumber, signature, issuer, validity, subject (5 TLVs)
        for _ in 0..<5 {
            guard skipTlv(der, index: &fieldCursor, limit: tbsEnd) else { return nil }
        }
        // Next TLV is SubjectPublicKeyInfo (SEQUENCE 0x30)
        let spkiStart = fieldCursor
        guard spkiStart < tbsEnd, der[spkiStart] == 0x30 else { return nil }
        guard skipTlv(der, index: &fieldCursor, limit: tbsEnd) else { return nil }
        return Array(der[spkiStart..<fieldCursor])
    }

    /// Computes the raw 32-byte SHA-256 digest of a DER X.509 certificate's `SubjectPublicKeyInfo`.
    public static func spkiSha256(certificateDer: [UInt8]) -> [UInt8]? {
        guard let spki = extractSpkiDer(fromCertificateDer: certificateDer) else {
            return nil
        }
        return Array(SHA256.hash(data: spki))
    }

    /// Computes the raw 32-byte SPKI SHA-256 digest for a `SecCertificate`, using the exact
    /// X.509 DER SPKI bytes with a `SecCertificateCopyKey` fallback.
    public static func spkiSha256(certificate: SecCertificate) -> [UInt8]? {
        let certData = SecCertificateCopyData(certificate) as Data
        if let digest = spkiSha256(certificateDer: Array(certData)) {
            return digest
        }
        guard let key = SecCertificateCopyKey(certificate),
              let external = SecKeyCopyExternalRepresentation(key, nil) as Data?
        else {
            return nil
        }
        let attrs = SecKeyCopyAttributes(key) as? [CFString: Any]
        let keyType = attrs?[kSecAttrKeyType] as? String
        let keySize = attrs?[kSecAttrKeySizeInBits] as? Int ?? 0
        guard let spki = wrapKeyAsSpki(external: external, keyType: keyType, keySizeBits: keySize) else {
            return nil
        }
        return Array(SHA256.hash(data: spki))
    }

    /// Returns true if `host` matches `rule` (exact match or subdomain when `includeSubdomains`).
    public static func hostMatchesPin(host: String, rule: HttpHostPin) -> Bool {
        let h = normalizeHost(host)
        let target = normalizeHost(rule.host)
        guard !h.isEmpty, !target.isEmpty else { return false }
        if h == target { return true }
        if rule.includeSubdomains {
            return h.hasSuffix("." + target)
        }
        return false
    }

    /// Verifies an array of certificate SPKI SHA-256 digests against all matching `HttpHostPin` rules.
    public static func verifyPins(
        chainSpkiDigests: [[UInt8]],
        host: String,
        pins: [HttpHostPin]
    ) -> Bool {
        let matchingRules = pins.filter { hostMatchesPin(host: host, rule: $0) }
        guard !matchingRules.isEmpty else { return true }
        for rule in matchingRules {
            let validPins = rule.spkiSha256Pins.filter { $0.count == 32 }
            guard !validPins.isEmpty else { return false }
            let matched = chainSpkiDigests.contains { certDigest in
                validPins.contains(certDigest)
            }
            if !matched {
                return false
            }
        }
        return true
    }

    /// Evaluates `SecTrust` with optional extra CA roots and SPKI SHA-256 pins.
    public static func verifyServerTrust(
        _ trust: SecTrust,
        host: String,
        tlsConfig: HttpTlsConfig
    ) -> Bool {
        if !tlsConfig.extraCaPem.isEmpty {
            let anchors = decodePemCertificates(tlsConfig.extraCaPem)
            if !anchors.isEmpty {
                let setStatus = SecTrustSetAnchorCertificates(trust, anchors as CFArray)
                if setStatus != errSecSuccess {
                    return false
                }
                _ = SecTrustSetAnchorCertificatesOnly(trust, false)
            }
        }

        var cfError: CFError?
        guard SecTrustEvaluateWithError(trust, &cfError) else {
            return false
        }

        let matchingRules = tlsConfig.spkiSha256Pins.filter { hostMatchesPin(host: host, rule: $0) }
        guard !matchingRules.isEmpty else {
            return true
        }

        guard let chain = SecTrustCopyCertificateChain(trust) as? [SecCertificate], !chain.isEmpty else {
            return false
        }
        let digests = chain.compactMap { spkiSha256(certificate: $0) }
        return verifyPins(chainSpkiDigests: digests, host: host, pins: matchingRules)
    }

    /// Decodes one or more PEM-encoded (or raw DER) X.509 certificates into `SecCertificate` objects.
    public static func decodePemCertificates(_ pemChunks: [[UInt8]]) -> [SecCertificate] {
        var result: [SecCertificate] = []
        for chunk in pemChunks {
            if let text = String(bytes: chunk, encoding: .utf8),
               text.contains("-----BEGIN CERTIFICATE-----") {
                for der in extractPemBlocks(text, label: "CERTIFICATE") {
                    if let cert = SecCertificateCreateWithData(nil, der as CFData) {
                        result.append(cert)
                    }
                }
            } else if !chunk.isEmpty {
                if let cert = SecCertificateCreateWithData(nil, Data(chunk) as CFData) {
                    result.append(cert)
                }
            }
        }
        return result
    }

    /// Resolves an `HttpClientIdentity` into a `URLCredential` backed by Keychain or PKCS#12.
    public static func loadClientCredential(from identity: HttpClientIdentity) -> URLCredential? {
        switch identity {
        case .osKeystoreAlias(let alias):
            return loadKeychainIdentityCredential(alias: alias)
        case .pkcs12(let data, let passphrase):
            return loadPkcs12Credential(data: data, passphrase: passphrase)
        case .pem:
            return nil
        }
    }

    // MARK: - Private Keychain / ASN.1 Helpers

    private static func loadKeychainIdentityCredential(alias: String) -> URLCredential? {
        guard !alias.isEmpty else { return nil }
        let labelQuery: [CFString: Any] = [
            kSecClass: kSecClassIdentity,
            kSecAttrLabel: alias,
            kSecReturnRef: true,
            kSecMatchLimit: kSecMatchLimitOne,
        ]
        var item: CFTypeRef?
        var status = SecItemCopyMatching(labelQuery as CFDictionary, &item)
        if status != errSecSuccess {
            let tagQuery: [CFString: Any] = [
                kSecClass: kSecClassIdentity,
                kSecAttrApplicationTag: Data(alias.utf8),
                kSecReturnRef: true,
                kSecMatchLimit: kSecMatchLimitOne,
            ]
            status = SecItemCopyMatching(tagQuery as CFDictionary, &item)
        }
        guard status == errSecSuccess, let ref = item,
              CFGetTypeID(ref) == SecIdentityGetTypeID()
        else {
            return nil
        }
        let secIdentity = ref as! SecIdentity
        return URLCredential(identity: secIdentity, certificates: nil, persistence: .forSession)
    }

    private static func loadPkcs12Credential(data: [UInt8], passphrase: String) -> URLCredential? {
        guard !data.isEmpty else { return nil }
        var rawItems: CFArray?
        let options: [CFString: Any] = [kSecImportExportPassphrase: passphrase]
        let status = SecPKCS12Import(Data(data) as CFData, options as CFDictionary, &rawItems)
        guard status == errSecSuccess,
              let items = rawItems as? [[String: Any]],
              let first = items.first,
              let rawIdentity = first[kSecImportItemIdentity as String]
        else {
            return nil
        }
        let cfObj = rawIdentity as AnyObject
        guard CFGetTypeID(cfObj) == SecIdentityGetTypeID() else { return nil }
        let secIdentity = cfObj as! SecIdentity
        let certChain = first[kSecImportItemCertChain as String] as? [SecCertificate]
        return URLCredential(identity: secIdentity, certificates: certChain, persistence: .forSession)
    }

    private static func normalizeHost(_ raw: String) -> String {
        var h = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        while h.hasSuffix(".") {
            h.removeLast()
        }
        return h
    }

    private static func extractPemBlocks(_ pem: String, label: String) -> [Data] {
        let begin = "-----BEGIN \(label)-----"
        let end = "-----END \(label)-----"
        var out: [Data] = []
        var searchStart = pem.startIndex
        while let bRange = pem.range(of: begin, range: searchStart..<pem.endIndex),
              let eRange = pem.range(of: end, range: bRange.upperBound..<pem.endIndex) {
            let body = pem[bRange.upperBound..<eRange.lowerBound]
                .filter { !$0.isWhitespace }
            if let decoded = Data(base64Encoded: String(body)) {
                out.append(decoded)
            }
            searchStart = eRange.upperBound
        }
        return out
    }

    private static func readTlvValue(
        _ bytes: [UInt8],
        index: inout Int,
        limit: Int? = nil,
        expectedTag: UInt8
    ) -> Range<Int>? {
        let end = limit ?? bytes.count
        guard index < end, bytes[index] == expectedTag else { return nil }
        index += 1
        guard let length = readDerLength(bytes, index: &index, limit: end) else { return nil }
        guard length <= end - index else { return nil }
        let valueStart = index
        index += length
        return valueStart..<(valueStart + length)
    }

    private static func skipTlv(_ bytes: [UInt8], index: inout Int, limit: Int) -> Bool {
        guard index < limit else { return false }
        index += 1
        guard let length = readDerLength(bytes, index: &index, limit: limit) else { return false }
        guard length <= limit - index else { return false }
        index += length
        return true
    }

    private static func readDerLength(_ bytes: [UInt8], index: inout Int, limit: Int) -> Int? {
        guard index < limit else { return nil }
        let first = bytes[index]
        index += 1
        if (first & 0x80) == 0 {
            return Int(first)
        }
        let octetCount = Int(first & 0x7F)
        guard octetCount > 0, octetCount <= 4, octetCount <= limit - index else { return nil }
        var len = 0
        for _ in 0..<octetCount {
            len = (len << 8) | Int(bytes[index])
            index += 1
        }
        return len
    }

    private static func wrapKeyAsSpki(external: Data, keyType: String?, keySizeBits: Int) -> Data? {
        let algId: [UInt8]
        if keyType == (kSecAttrKeyTypeECSECPrimeRandom as String) {
            switch keySizeBits {
            case 256:
                algId = [0x30, 0x13, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01,
                         0x06, 0x08, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07]
            case 384:
                algId = [0x30, 0x10, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01,
                         0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x22]
            case 521:
                algId = [0x30, 0x10, 0x06, 0x07, 0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01,
                         0x06, 0x05, 0x2B, 0x81, 0x04, 0x00, 0x23]
            default:
                return nil
            }
        } else if keyType == (kSecAttrKeyTypeRSA as String) {
            algId = [0x30, 0x0D, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01, 0x05, 0x00]
        } else {
            return nil
        }

        // BIT STRING: tag 0x03 + length(1 + external.count) + 0x00 unused-bits + external
        var bitString = Data([0x03])
        bitString.append(contentsOf: encodeDerLength(1 + external.count))
        bitString.append(0x00)
        bitString.append(external)

        var body = Data(algId)
        body.append(bitString)

        var spki = Data([0x30])
        spki.append(contentsOf: encodeDerLength(body.count))
        spki.append(body)
        return spki
    }

    private static func encodeDerLength(_ length: Int) -> [UInt8] {
        if length < 0x80 {
            return [UInt8(length)]
        } else if length <= 0xFF {
            return [0x81, UInt8(length)]
        } else if length <= 0xFFFF {
            return [0x82, UInt8((length >> 8) & 0xFF), UInt8(length & 0xFF)]
        } else {
            return [
                0x83,
                UInt8((length >> 16) & 0xFF),
                UInt8((length >> 8) & 0xFF),
                UInt8(length & 0xFF),
            ]
        }
    }
}

/// Bridges `URLSession` interactive authentication challenges (`Basic`, `Digest`, `Negotiate`,
/// `NTLM`, `Proxy`, `ClientCertificate`) to async `authChallenge` events and `respondAuthChallenge`.
internal final class AuthChallengeCoordinator: Sendable {
    typealias Handler = @Sendable (URLSession.AuthChallengeDisposition, URLCredential?) -> Void

    private struct Pending {
        let sessionId: UInt64
        let handler: Handler
        let timeoutWork: DispatchWorkItem
    }

    private struct State {
        var nextId: UInt64 = 1
        var pending: [UInt64: Pending] = [:]
    }

    private let state = NvLockedState(State())
    private let timeoutQueue = DispatchQueue(label: "com.nativeview.http.auth-timeout", qos: .utility)
    private let challengeTimeoutSecs: TimeInterval

    init(challengeTimeoutSecs: TimeInterval = 30.0) {
        self.challengeTimeoutSecs = challengeTimeoutSecs
    }

    static func mapKind(for space: URLProtectionSpace) -> HttpAuthChallengeKind? {
        switch space.authenticationMethod {
        case NSURLAuthenticationMethodHTTPBasic:
            return space.isProxy() ? .proxy : .basic
        case NSURLAuthenticationMethodHTTPDigest:
            return space.isProxy() ? .proxy : .digest
        case NSURLAuthenticationMethodNegotiate:
            return .negotiate
        case NSURLAuthenticationMethodNTLM:
            return .ntlm
        case NSURLAuthenticationMethodClientCertificate:
            return .clientCert
        default:
            return nil
        }
    }

    func register(
        sessionId: UInt64,
        challenge: URLAuthenticationChallenge,
        completionHandler: @escaping Handler
    ) -> AuthChallenge? {
        let space = challenge.protectionSpace
        guard let kind = Self.mapKind(for: space) else {
            return nil
        }
        let challengeId: UInt64 = state.withLock { s in
            let id = s.nextId
            s.nextId &+= 1
            if s.nextId == 0 { s.nextId = 1 }
            let work = DispatchWorkItem { [weak self] in
                self?.expire(challengeId: id)
            }
            s.pending[id] = Pending(sessionId: sessionId, handler: completionHandler, timeoutWork: work)
            timeoutQueue.asyncAfter(deadline: .now() + challengeTimeoutSecs, execute: work)
            return id
        }
        let port = UInt16(clamping: max(0, space.port))
        return AuthChallenge(
            challengeId: challengeId,
            sessionId: sessionId,
            kind: kind,
            host: space.host,
            port: port,
            realm: space.realm,
            previousFailureCount: UInt32(clamping: max(0, challenge.previousFailureCount))
        )
    }

    func respond(challengeId: UInt64, decision: AuthChallengeDecision) throws {
        guard let pending = state.withLockUnchecked({ $0.pending.removeValue(forKey: challengeId) }) else {
            throw DirectError.status(ModStatus.notFound.rawValue)
        }
        pending.timeoutWork.cancel()

        switch decision.decision {
        case .useCredential:
            if let identity = decision.clientIdentity {
                if let cred = AppleTlsTrust.loadClientCredential(from: identity) {
                    pending.handler(.useCredential, cred)
                } else {
                    pending.handler(.rejectProtectionSpace, nil)
                }
            } else {
                let cred = URLCredential(
                    user: decision.username ?? "",
                    password: decision.password ?? "",
                    persistence: .forSession
                )
                pending.handler(.useCredential, cred)
            }
        case .performDefaultHandling:
            pending.handler(.performDefaultHandling, nil)
        case .cancelProtectionSpace:
            pending.handler(.cancelAuthenticationChallenge, nil)
        case .reject:
            pending.handler(.rejectProtectionSpace, nil)
        }
    }

    func cancelAll(forSession sessionId: UInt64) {
        let removed: [Pending] = state.withLockUnchecked { s in
            let keys = s.pending.filter { $0.value.sessionId == sessionId }.map(\.key)
            return keys.compactMap { s.pending.removeValue(forKey: $0) }
        }
        for item in removed {
            item.timeoutWork.cancel()
            item.handler(.cancelAuthenticationChallenge, nil)
        }
    }

    func cancelAll() {
        let removed: [Pending] = state.withLockUnchecked { s in
            let values = Array(s.pending.values)
            s.pending.removeAll()
            return values
        }
        for item in removed {
            item.timeoutWork.cancel()
            item.handler(.cancelAuthenticationChallenge, nil)
        }
    }

    private func expire(challengeId: UInt64) {
        guard let pending = state.withLockUnchecked({ $0.pending.removeValue(forKey: challengeId) }) else {
            return
        }
        pending.handler(.cancelAuthenticationChallenge, nil)
    }
}
