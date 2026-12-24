import CryptoKit
import Foundation
import NativeViewHost
import Security

/// TLS server-trust evaluation, SPKI SHA-256 certificate pinning, and extra CA roots.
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
            guard SecTrustSetAnchorCertificates(trust, anchors as CFArray) == errSecSuccess,
                  SecTrustSetAnchorCertificatesOnly(trust, false) == errSecSuccess
            else {
                return false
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

    /// Decodes PEM-encoded (or raw DER) X.509 certificates, skipping what is not one.
    public static func decodePemCertificates(_ pemChunks: [[UInt8]]) -> [SecCertificate] {
        pemChunks.flatMap { certificates(in: $0) ?? [] }
    }

    /// Every certificate in `chunk`, or `nil` when it has none or one that cannot be read.
    static func certificates(in chunk: [UInt8]) -> [SecCertificate]? {
        let blocks = pemBlocks(chunk).filter { $0.label == "CERTIFICATE" }.map(\.der)
        let decoded = (blocks.isEmpty ? [Data(chunk)] : blocks).map { SecCertificateCreateWithData(nil, $0 as CFData) }
        return decoded.contains { $0 == nil } ? nil : decoded.compactMap { $0 }
    }

    /// An empty or malformed set would leave the host unprotected.
    static func isValid(_ pin: HttpHostPin) -> Bool {
        !normalizeHost(pin.host).isEmpty && !pin.host.contains("*") && !pin.spkiSha256Pins.isEmpty
            && pin.spkiSha256Pins.allSatisfy { $0.count == SHA256.byteCount }
    }

    /// The blocks of a PEM text in order. One that is not Base64 comes back empty.
    static func pemBlocks(_ pem: [UInt8]) -> [(label: String, der: Data)] {
        let lines = String(decoding: pem, as: UTF8.self).split(whereSeparator: \.isNewline)
        var blocks: [(label: String, der: Data)] = []
        var open: (label: String, body: String)?
        for line in lines.map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if line.hasPrefix("-----BEGIN "), line.hasSuffix("-----") {
                open = (String(line.dropFirst(11).dropLast(5)), "")
            } else if let block = open, line == "-----END \(block.label)-----" {
                blocks.append((block.label, Data(base64Encoded: block.body) ?? Data()))
                open = nil
            } else {
                open?.body += line
            }
        }
        return blocks
    }

    // MARK: - ASN.1 Helpers

    private static func normalizeHost(_ raw: String) -> String {
        var h = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        while h.hasSuffix(".") {
            h.removeLast()
        }
        return h
    }

    static func readTlvValue(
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
