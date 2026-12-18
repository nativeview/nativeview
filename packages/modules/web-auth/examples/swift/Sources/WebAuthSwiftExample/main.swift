import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWebAuthApple

final class DemoWebAuthProvider: WebAuthProvider, @unchecked Sendable {
    func canAuthenticate(surface _: NvSurfaceToken) throws -> Bool { true }
    func authenticate(
        surface _: NvSurfaceToken,
        requestId _: UInt64,
        request: WebAuthRequest,
        completion onDone: @escaping @Sendable (Result<WebAuthResult, DirectError>) -> Void
    ) {
        onDone(.success(WebAuthResult(
            outcome: .completed,
            callbackUrl: "\(request.callbackScheme)://callback?code=demo-code&state=s1"
        )))
    }
    func cancelSession(surface _: NvSurfaceToken) throws {}
}

func runQuickstart() async throws -> WebAuthResult {
    // #region quickstart
    let auth = WebAuthClient()
    let available = try auth.canAuthenticate()
    let result = try await auth.authenticate(WebAuthRequest(
        url: "https://idp.example.com/authorize?state=s1",
        callbackScheme: "myapp",
        ephemeralSession: true
    ))
    // #endregion quickstart
    precondition(available)
    return result
}

let provider = DemoWebAuthProvider()
NvServiceRegistry.shared.registerProvider(provider, for: WebAuthDirectConstants.serviceId)
defer { NvServiceRegistry.shared.unregisterProvider(for: WebAuthDirectConstants.serviceId) }

let result = try await runQuickstart()
precondition(result.outcome == .completed)
precondition(result.callbackUrl == "myapp://callback?code=demo-code&state=s1")
print("Swift WebAuthClient example passed: \(result.callbackUrl ?? "")")
