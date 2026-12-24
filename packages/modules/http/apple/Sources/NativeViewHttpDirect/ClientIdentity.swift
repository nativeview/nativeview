import CryptoKit
import Foundation
import NativeViewHost
import Security

extension AppleTlsTrust {
    /// Client certificate and private key as a credential, or `nil` when there is no usable pair.
    public static func loadClientCredential(from identity: HttpClientIdentity) -> URLCredential? {
        switch identity {
        case .osKeystoreAlias(let alias):
            return loadKeychainIdentityCredential(alias: alias)
        case .pkcs12(let data, let passphrase):
            return loadPkcs12Credential(data: data, passphrase: passphrase)
        case .pem(let certPem, let keyPem):
            return loadPemCredential(certificates: certPem, key: keyPem)
        }
    }

    /// Pairs the first certificate with its key in memory; nothing reaches the keychain.
    private static func loadPemCredential(certificates: [UInt8], key: [UInt8]) -> URLCredential? {
        guard let chain = Self.certificates(in: certificates), let leaf = chain.first,
              let privateKey = pemBlocks(key).lazy.compactMap({ self.privateKey(label: $0.label, der: $0.der) }).first,
              let identity = SecIdentityCreate(nil, leaf, privateKey),
              // Not every system version checks that the two belong together.
              let publicKey = SecCertificateCopyKey(leaf),
              SecKeyCopyPublicKey(privateKey) == publicKey
        else {
            return nil
        }
        return URLCredential(identity: identity, certificates: chain.count > 1 ? Array(chain.dropFirst()) : nil, persistence: .forSession)
    }

    private static func privateKey(label: String, der: Data) -> SecKey? {
        switch label {
        case "RSA PRIVATE KEY":
            return secKey(der, type: kSecAttrKeyTypeRSA)
        case "PRIVATE KEY", "EC PRIVATE KEY":
            if let key = ellipticKey(der) { return secKey(key, type: kSecAttrKeyTypeECSECPrimeRandom) }
            return pkcs1(inPkcs8: Array(der)).flatMap { secKey($0, type: kSecAttrKeyTypeRSA) }
        default:
            return nil
        }
    }

    private static func ellipticKey(_ der: Data) -> Data? {
        (try? P256.Signing.PrivateKey(derRepresentation: der))?.x963Representation
            ?? (try? P384.Signing.PrivateKey(derRepresentation: der))?.x963Representation
            ?? (try? P521.Signing.PrivateKey(derRepresentation: der))?.x963Representation
    }

    /// `PrivateKeyInfo ::= SEQUENCE { version INTEGER, algorithm SEQUENCE, privateKey OCTET STRING }`
    private static func pkcs1(inPkcs8 der: [UInt8]) -> Data? {
        var index = 0
        guard let info = readTlvValue(der, index: &index, expectedTag: 0x30) else { return nil }
        index = info.lowerBound
        guard readTlvValue(der, index: &index, limit: info.upperBound, expectedTag: 0x02) != nil,
              readTlvValue(der, index: &index, limit: info.upperBound, expectedTag: 0x30) != nil,
              let key = readTlvValue(der, index: &index, limit: info.upperBound, expectedTag: 0x04)
        else { return nil }
        return Data(der[key])
    }

    private static func secKey(_ data: Data, type: CFString) -> SecKey? {
        let attributes = [kSecAttrKeyType: type, kSecAttrKeyClass: kSecAttrKeyClassPrivate]
        return SecKeyCreateWithData(data as CFData, attributes as CFDictionary, nil)
    }

    /// Finds the identity whose label or private key tag is `alias`.
    private static func loadKeychainIdentityCredential(alias: String) -> URLCredential? {
        guard !alias.isEmpty else { return nil }
        // macOS ignores filters it does not support for identities, so the matches are compared here.
        let query: [CFString: Any] = [
            kSecClass: kSecClassIdentity,
            kSecReturnRef: true,
            kSecReturnAttributes: true,
            kSecMatchLimit: kSecMatchLimitAll,
        ]
        var found: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &found) == errSecSuccess,
              let items = found as? [[CFString: Any]]
        else { return nil }
        let match = items.first { $0[kSecAttrLabel] as? String == alias }
            ?? items.first { $0[kSecAttrApplicationTag] as? Data == Data(alias.utf8) }
        guard let reference = match?[kSecValueRef] as CFTypeRef?, CFGetTypeID(reference) == SecIdentityGetTypeID() else {
            return nil
        }
        return URLCredential(identity: reference as! SecIdentity, certificates: nil, persistence: .forSession)
    }

    private static func loadPkcs12Credential(data: [UInt8], passphrase: String) -> URLCredential? {
        guard !data.isEmpty else { return nil }
        var rawItems: CFArray?
        var options: [CFString: Any] = [kSecImportExportPassphrase: passphrase]
        if #available(macOS 15, iOS 18, tvOS 18, watchOS 11, visionOS 2, *) {
            // Older versions of macOS put the key into the user's keychain.
            options[kSecImportToMemoryOnly] = true
        }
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
}
