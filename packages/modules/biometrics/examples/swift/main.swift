import NativeViewBiometricsApple
import Foundation

func signIn(optionsJson: String) async throws -> String {
    // #region check
    let options = PasskeyAssertion(optionsJson: optionsJson, rpId: "example.com",
        userVerification: .required, conditional: false)
    let response = try await BiometricsClient().authenticatePasskey(options)
    // #endregion check
    return response
}

if let options = readLine() {
    let credential = try await signIn(optionsJson: options)
    print("Send the \(credential.utf8.count)-byte assertion to your relying party.")
}
