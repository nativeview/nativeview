import AuthenticationServices
import Foundation
import NativeViewHost

/// AuthenticationServices accepts raw challenges and identifiers instead of WebAuthn JSON.
@MainActor
struct Options {
    static let invalid = DirectError.status(ModStatus.invalidArg.rawValue)
    let json: [String: Any]
    let provider: ASAuthorizationPlatformPublicKeyCredentialProvider
    let challenge: Data
    let verification: ASAuthorizationPublicKeyCredentialUserVerificationPreference

    init(_ text: String, rp: String, verification: Verification) throws {
        guard let json = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any], !rp.isEmpty,
              rp.utf8.count <= 253, rp.split(separator: ".", omittingEmptySubsequences: false).allSatisfy({
                  $0.wholeMatch(of: /[a-zA-Z0-9](?:[a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?/) != nil
              }) else {
            throw Self.invalid
        }
        let supplied = (json["rp"] as? [String: Any])?["id"] as? String ?? json["rpId"] as? String
        guard supplied == nil || supplied == rp else { throw Self.invalid }
        self.json = json
        self.challenge = try Self.decode(json["challenge"])
        self.provider = ASAuthorizationPlatformPublicKeyCredentialProvider(relyingPartyIdentifier: rp)
        self.verification = switch verification {
        case .required: .required
        case .preferred: .preferred
        case .discouraged: .discouraged
        }
    }

    static func decode(_ value: Any?) throws -> Data {
        guard let text = value as? String, text.wholeMatch(of: /[a-zA-Z0-9_-]+/) != nil else { throw invalid }
        let base = text.replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        guard let data = Data(base64Encoded: base + String(repeating: "=", count: (4 - base.utf8.count % 4) % 4))
        else { throw invalid }
        return data
    }

    func descriptors(_ key: String) throws -> [ASAuthorizationPlatformPublicKeyCredentialDescriptor] {
        guard let list = json[key] else { return [] }
        guard let entries = list as? [[String: Any]] else { throw Self.invalid }
        return try entries.map { .init(credentialID: try Self.decode($0["id"])) }
    }

    static func response(_ auth: ASAuthorization) throws -> String {
        func encode(_ bytes: Data) -> String {
            bytes.base64EncodedString().replacingOccurrences(of: "+", with: "-")
                .replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "")
        }
        let id: String
        let fields: [String: Any]
        if let key = auth.credential as? ASAuthorizationPlatformPublicKeyCredentialRegistration,
           let attestation = key.rawAttestationObject {
            id = encode(key.credentialID)
            fields = ["clientDataJSON": encode(key.rawClientDataJSON), "attestationObject": encode(attestation),
                      "transports": ["internal"]]
        } else if let key = auth.credential as? ASAuthorizationPlatformPublicKeyCredentialAssertion {
            id = encode(key.credentialID)
            guard let authData = key.rawAuthenticatorData as Data?, let signature = key.signature as Data?,
                  !authData.isEmpty, !signature.isEmpty else { throw invalid }
            let handle = (key.userID as Data?).flatMap { $0.isEmpty ? nil : encode($0) }
            fields = ["clientDataJSON": encode(key.rawClientDataJSON), "authenticatorData": encode(authData),
                      "signature": encode(signature), "userHandle": handle as Any? ?? NSNull()]
        } else { throw invalid }
        let json: [String: Any] = ["id": id, "rawId": id, "type": "public-key", "response": fields,
                                    "authenticatorAttachment": "platform", "clientExtensionResults": [String: Any]()]
        return String(decoding: try JSONSerialization.data(withJSONObject: json), as: UTF8.self)
    }
}
