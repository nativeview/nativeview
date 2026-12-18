import CNvAbi
import Foundation
import NativeViewAiApple
import NativeViewHost

private final class DemoAiProvider: AiProvider, @unchecked Sendable {
    func availability(surface: NvSurfaceToken) throws -> AiAvailability { .available }

    func capabilities(surface: NvSurfaceToken) throws -> AiCapabilities {
        AiCapabilities(
            onDevice: true,
            supportsRemote: false,
            supportsTextGeneration: true,
            supportsSmartReply: true,
            supportsStreaming: false,
            backendName: "demo-ai"
        )
    }

    func generateText(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: AiGenerationRequest,
        completion: @escaping @Sendable (Result<AiGenerationResponse, DirectError>) -> Void
    ) {
        let prompt = request.messages.last?.content ?? ""
        completion(.success(AiGenerationResponse(
            text: "Summary: \(prompt)",
            model: "demo-ai",
            finishReason: "stop"
        )))
    }

    func suggestReplies(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: SmartReplyRequest,
        completion: @escaping @Sendable (Result<[SmartReplySuggestion], DirectError>) -> Void
    ) {
        completion(.success([SmartReplySuggestion(text: "Sounds good!", confidence: 0.9)]))
    }
}

@main
enum AiSwiftExample {
    static func main() async throws {
        NvServiceRegistry.shared.registerProvider(
            DemoAiProvider(),
            for: AiDirectConstants.serviceId
        )
        defer { NvServiceRegistry.shared.clear() }

        // #region quickstart
        let ai = AiClient()

        guard try ai.availability() == .available else { return }

        let response = try await ai.generateText(
            AiGenerationRequest(
                systemPrompt: "Be concise.",
                messages: [AiMessage(role: .user, content: "Summarize release notes")],
                locality: .preferLocal
            )
        )
        // #endregion quickstart

        precondition(response.text == "Summary: Summarize release notes")
        print("Swift AiClient example passed: output=\(response.text)")
    }
}
