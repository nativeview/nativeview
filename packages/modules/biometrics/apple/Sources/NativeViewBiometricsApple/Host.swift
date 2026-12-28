import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import LocalAuthentication
import AuthenticationServices

@MainActor
public final class AppleBiometricsHost: NSObject, BiometricsProvider,
    ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
    public typealias Done<T> = @Sendable (Result<T, DirectError>) -> Void
    private let resolveAnchor: () -> ASPresentationAnchor?
    private var window: ASPresentationAnchor?
    private typealias Active = (id: UInt64, cancel: @MainActor @Sendable (Bool) -> Void)
    private let pending = NvLockedState<Active?>(nil)
    private var active: Active? {
        get { pending.value }
        set { pending.value = newValue }
    }
    private var controller: ASAuthorizationController?
    private var receive: Done<String>?
    private var local: LAContext?
    private var cancelled = NvCancelTombstones()

    public init(resolveAnchor: @escaping () -> ASPresentationAnchor?) { self.resolveAnchor = resolveAnchor }

    deinit {
        if let stop = pending.value?.cancel { Task { @MainActor in stop(false) } }
    }
    public static func install(anchor: ASPresentationAnchor) {
        NvServiceRegistry.shared.registerProvider(AppleBiometricsHost { anchor }, for: BiometricsDirectConstants.serviceId)
    }

    public func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor { window ?? ASPresentationAnchor() }

    public nonisolated func probe(surface: NvSurfaceToken, requestId: UInt64, authenticator: Authenticator, completion: @escaping Done<Availability>) {
        if authenticator == .passkey { completion(.success(.unknownEnrollment)); return }
        let context = LAContext()
        var error: NSError?
        let device = authenticator == .deviceCredential
        let available = context.canEvaluatePolicy(device ? .deviceOwnerAuthentication : .deviceOwnerAuthenticationWithBiometrics,
                                                  error: &error)
        guard device || (authenticator == .faceId && context.biometryType == .faceID) ||
                (authenticator == .touchId && context.biometryType == .touchID) else {
            completion(.success(.unavailable))
            return
        }
        let state: Availability = switch error?.code {
        case LAError.biometryNotEnrolled.rawValue, LAError.passcodeNotSet.rawValue: .notEnrolled
        case LAError.biometryLockout.rawValue: .lockedOut
        default: available ? .available : .unavailable
        }
        completion(.success(state))
    }

    public nonisolated func authenticate(surface: NvSurfaceToken, requestId: UInt64, reason: String, allowDeviceCredential: Bool, completion: @escaping Done<Bool>) {
        Task { @MainActor in
            guard !cancelled.consume(requestId) else { return }
            guard active == nil, !reason.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
                completion(.failure(.status(ModStatus.invalidArg.rawValue)))
                return
            }
            let context = LAContext()
            local = context
            let handle = NvLockedState(context)
            active = (requestId, { notify in
                handle.withLock { $0.invalidate() }
                if notify { completion(.failure(.status(ModStatus.cancelled.rawValue))) }
            })
            let result: Result<Bool, DirectError>
            do {
                let policy: LAPolicy = allowDeviceCredential ? .deviceOwnerAuthentication : .deviceOwnerAuthenticationWithBiometrics
                result = .success(try await context.evaluatePolicy(policy, localizedReason: reason))
            } catch let error as LAError where [.userCancel, .systemCancel, .appCancel].contains(error.code) {
                result = .failure(.status(ModStatus.cancelled.rawValue))
            } catch let error as LAError {
                result = switch error.code {
                case .authenticationFailed: .success(false)
                case .biometryNotEnrolled, .passcodeNotSet: .failure(.status(ModStatus.notFound.rawValue))
                case .biometryNotAvailable: .failure(.status(ModStatus.unsupported.rawValue))
                case .biometryLockout: .failure(.status(ModStatus.permissionDenied.rawValue))
                default: .failure(.status(ModStatus.ioError.rawValue))
                }
            } catch {
                result = .failure(.status(ModStatus.ioError.rawValue))
            }
            guard local === context else { return }
            local = nil
            active = nil
            completion(result)
        }
    }

    public nonisolated func isConditionalMediationAvailable(surface: NvSurfaceToken, requestId: UInt64, completion: @escaping Done<Bool>) {
        #if os(iOS) && !targetEnvironment(macCatalyst)
        completion(.success(true))
        #else
        completion(.success(false))
        #endif
    }

    public nonisolated func createPasskey(surface: NvSurfaceToken, requestId: UInt64, options: PasskeyRegistration, completion: @escaping Done<String>) {
        Task { @MainActor in
            begin(requestId, completion, conditional: false) {
                let input = try Options(options.optionsJson, rp: options.rpId, verification: options.userVerification)
                guard let user = input.json["user"] as? [String: Any], let name = user["name"] as? String,
                      let params = input.json["pubKeyCredParams"] as? [[String: Any]],
                      params.contains(where: { ($0["alg"] as? Int) == -7 }) else { throw Options.invalid }
                let request = input.provider.createCredentialRegistrationRequest(
                    challenge: input.challenge, name: name, userID: try Options.decode(user["id"]))
                if let preference = input.json["attestation"] as? String {
                    request.attestationPreference = .init(rawValue: preference)
                }
                request.displayName = user["displayName"] as? String
                request.userVerificationPreference = input.verification
                let excluded = try input.descriptors("excludeCredentials")
                if !excluded.isEmpty {
                    if #available(macOS 14, iOS 17.4, *) { request.excludedCredentials = excluded }
                    else { throw DirectError.status(ModStatus.unsupported.rawValue) }
                }
                // Platform passkeys are always discoverable, including for a discouraged preference.
                return request
            }
        }
    }

    public nonisolated func authenticatePasskey(surface: NvSurfaceToken, requestId: UInt64, options: PasskeyAssertion, completion: @escaping Done<String>) {
        Task { @MainActor in
            begin(requestId, completion, conditional: options.conditional) {
                let input = try Options(options.optionsJson, rp: options.rpId, verification: options.userVerification)
                let request = input.provider.createCredentialAssertionRequest(challenge: input.challenge)
                request.userVerificationPreference = input.verification
                request.allowedCredentials = try input.descriptors("allowCredentials")
                return request
            }
        }
    }

    private func begin(_ id: UInt64, _ done: @escaping Done<String>, conditional: Bool,
                       make: () throws -> ASAuthorizationRequest) {
        guard !cancelled.consume(id) else { return }
        guard active == nil else { done(.failure(Options.invalid)); return }
        #if !os(iOS) || targetEnvironment(macCatalyst)
        guard !conditional else { done(.failure(.status(ModStatus.unsupported.rawValue))); return }
        #endif
        do {
            let flow = ASAuthorizationController(authorizationRequests: [try make()])
            flow.delegate = self
            guard let window = resolveAnchor() else { throw DirectError.status(ModStatus.notFound.rawValue) }
            self.window = window
            flow.presentationContextProvider = self
            controller = flow
            receive = done
            let handle = NvLockedState(flow)
            active = (id, { notify in
                handle.withLock { $0.cancel() }
                if notify { done(.failure(.status(ModStatus.cancelled.rawValue))) }
            })
            #if os(iOS) && !targetEnvironment(macCatalyst)
            if conditional { flow.performAutoFillAssistedRequests(); return }
            #endif
            flow.performRequests()
        } catch { done(.failure(error as? DirectError ?? Options.invalid)) }
    }

    private func stop(_ id: UInt64?) {
        if let id, active?.id != id { cancelled.insert(id); return }
        let previous = active
        _ = takeCompletion()
        local = nil
        previous?.cancel(id == nil)
    }

    public nonisolated func abort(surface: NvSurfaceToken) throws { Task { @MainActor in stop(nil) } }

    public nonisolated func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        Task { @MainActor in stop(requestId) }
    }

    private func takeCompletion() -> Done<String>? {
        defer { receive = nil; active = nil; controller = nil; window = nil }
        return receive
    }

    public func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization auth: ASAuthorization) {
        guard self.controller === controller else { return }
        let done = takeCompletion()
        do { done?(.success(try Options.response(auth))) }
        catch { done?(.failure(.status(ModStatus.codec.rawValue))) }
    }

    public func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
        guard self.controller === controller else { return }
        let done = takeCompletion()
        let cancelled = (error as? ASAuthorizationError)?.code == .canceled
        done?(.failure(.status(cancelled ? ModStatus.cancelled.rawValue : ModStatus.permissionDenied.rawValue)))
    }
}
