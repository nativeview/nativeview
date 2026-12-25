import AiHybridAbi
import CNvAbi
import Foundation
import NativeViewHost

#if canImport(FoundationModels)
import FoundationModels
#endif

#if canImport(FoundationModels)
/// Apple's Private Cloud Compute. Its model came with the SDK of Xcode 27 (Swift 6.4); a build with
/// an older one has none.
private enum PrivateCloud {
    static var isAvailable: Bool {
        #if compiler(>=6.4)
        if #available(macOS 27.0, iOS 27.0, visionOS 27.0, *) {
            return PrivateCloudComputeLanguageModel().isAvailable
        }
        #endif
        return false
    }

    /// The device can use it, but the system is not ready yet.
    static var isStarting: Bool {
        #if compiler(>=6.4)
        if #available(macOS 27.0, iOS 27.0, visionOS 27.0, *),
           case .unavailable(.systemNotReady) = PrivateCloudComputeLanguageModel().availability {
            return true
        }
        #endif
        return false
    }
}
#endif

/// Apple Direct-FFI AI host implementing `AiProvider`.
///
/// Uses Apple's on-device `FoundationModels` (`SystemLanguageModel.default`) on macOS 26 / iOS 26+
/// and `PrivateCloudComputeLanguageModel` on macOS 27 / iOS 27+ according to `AiLocality`,
/// returning `.unavailable` / `ModStatus.unsupported` cleanly on older OS versions or hardware
/// without Apple Intelligence support.
public final class AppleAiHost: AiProvider, Sendable {
    private let lock = NSLock()
    private nonisolated(unsafe) var tasksByRequestId: [UInt64: Task<Void, Never>] = [:]

    public init() {}

    deinit {
        lock.lock()
        let active = tasksByRequestId.values
        tasksByRequestId.removeAll()
        lock.unlock()
        for task in active {
            task.cancel()
        }
    }

    public func availability(surface: NvSurfaceToken) throws -> AiAvailability {
        _ = surface
        #if canImport(FoundationModels)
        if #available(macOS 26.0, iOS 26.0, visionOS 26.0, *) {
            if case .available = SystemLanguageModel.default.availability {
                return .available
            }
            if PrivateCloud.isAvailable {
                return .available
            }
            switch SystemLanguageModel.default.availability {
            case .available:
                return .available
            case .unavailable(let reason):
                switch reason {
                case .modelNotReady:
                    return .downloading
                case .appleIntelligenceNotEnabled:
                    return .unavailable
                case .deviceNotEligible:
                    return PrivateCloud.isStarting ? .unavailable : .unsupported
                @unknown default:
                    return .unavailable
                }
            @unknown default:
                return .unavailable
            }
        }
        #endif
        return .unavailable
    }

    public func capabilities(surface: NvSurfaceToken) throws -> AiCapabilities {
        let avail = try availability(surface: surface)
        let ready = avail == .available
        var supportsRemote = false
        #if canImport(FoundationModels)
        supportsRemote = PrivateCloud.isAvailable
        #endif
        return AiCapabilities(
            onDevice: true,
            supportsRemote: supportsRemote,
            supportsTextGeneration: ready,
            supportsSmartReply: ready,
            supportsStreaming: false,
            backendName: "apple-foundation-models"
        )
    }

    public func generateText(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: AiGenerationRequest,
        completion: @escaping @Sendable (Result<AiGenerationResponse, DirectError>) -> Void
    ) {
        _ = surface
        #if canImport(FoundationModels)
        if #available(macOS 26.0, iOS 26.0, visionOS 26.0, *) {
            let task = Task { [weak self] in
                defer { self?.removeTask(requestId: requestId) }
                do {
                    guard let (session, modelName) = Self.makeSession(
                        locality: request.locality ?? .preferLocal,
                        instructions: request.systemPrompt
                    ) else {
                        completion(.failure(.status(ModStatus.notFound.rawValue)))
                        return
                    }
                    let prompt = Self.formatMessagesPrompt(request.messages)
                    var options = GenerationOptions()
                    if let temperature = request.temperature {
                        options = GenerationOptions(temperature: Double(temperature))
                    }
                    let response = try await session.respond(to: prompt, options: options)
                    if Task.isCancelled {
                        completion(.failure(.status(ModStatus.cancelled.rawValue)))
                        return
                    }
                    completion(.success(AiGenerationResponse(
                        text: response.content,
                        model: modelName,
                        finishReason: "stop"
                    )))
                } catch is CancellationError {
                    completion(.failure(.status(ModStatus.cancelled.rawValue)))
                } catch {
                    completion(.failure(.status(ModStatus.internalError.rawValue)))
                }
            }
            registerTask(requestId: requestId, task: task)
            return
        }
        #endif
        completion(.failure(.status(ModStatus.unsupported.rawValue)))
    }

    #if canImport(FoundationModels)
    @available(macOS 26.0, iOS 26.0, visionOS 26.0, *)
    private static func makeSession(
        locality: AiLocality,
        instructions: String?
    ) -> (LanguageModelSession, String)? {
        let trimmedInstructions = instructions.flatMap { $0.isEmpty ? nil : $0 }

        func makeLocalSession() -> (LanguageModelSession, String)? {
            guard case .available = SystemLanguageModel.default.availability else {
                return nil
            }
            let session = if let trimmedInstructions {
                LanguageModelSession(instructions: trimmedInstructions)
            } else {
                LanguageModelSession()
            }
            return (session, "apple-foundation-models")
        }

        func makePccSession() -> (LanguageModelSession, String)? {
            #if compiler(>=6.4)
            if #available(macOS 27.0, iOS 27.0, visionOS 27.0, *) {
                let pcc = PrivateCloudComputeLanguageModel()
                guard pcc.isAvailable else { return nil }
                let session = if let trimmedInstructions {
                    LanguageModelSession(model: pcc, instructions: trimmedInstructions)
                } else {
                    LanguageModelSession(model: pcc)
                }
                return (session, "apple-pcc-foundation-models")
            }
            #endif
            return nil
        }

        switch locality {
        case .localOnly:
            return makeLocalSession()
        case .preferLocal:
            return makeLocalSession() ?? makePccSession()
        case .allowRemote:
            return makePccSession() ?? makeLocalSession()
        case .remoteOnly:
            return makePccSession()
        }
    }
    #endif

    public func suggestReplies(
        surface: NvSurfaceToken,
        requestId: UInt64,
        request: SmartReplyRequest,
        completion: @escaping @Sendable (Result<[SmartReplySuggestion], DirectError>) -> Void
    ) {
        let nonEmpty = request.entries.filter { !$0.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        if nonEmpty.isEmpty {
            completion(.success([]))
            return
        }
        let limit = max(1, min(Int(request.maxSuggestions == 0 ? 3 : request.maxSuggestions), 8))
        let tone = (request.toneHint ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveTone = tone.isEmpty ? "natural and concise" : tone
        let transcript = nonEmpty.suffix(10).map { entry in
            let who = entry.isSelf ? "Me" : ((entry.senderName?.isEmpty == false ? entry.senderName! : entry.senderId))
            return "\(who): \(entry.text.trimmingCharacters(in: .whitespacesAndNewlines))"
        }.joined(separator: "\n")

        let genReq = AiGenerationRequest(
            systemPrompt: "Suggest \(limit) short ready-to-send replies for \"Me\", one per line, no numbering or quotes, \(effectiveTone) tone.",
            messages: [
                AiMessage(
                    role: .user,
                    content: "Conversation:\n\(transcript)\n\nSuggested replies for Me:",
                    sender: nil,
                    timestampMs: nil
                ),
            ],
            maxTokens: 128,
            temperature: 0.4,
            locality: request.locality
        )
        generateText(surface: surface, requestId: requestId, request: genReq) { result in
            switch result {
            case .success(let response):
                completion(.success(Self.parseReplyLines(response.text, limit: limit)))
            case .failure(let error):
                completion(.failure(error))
            }
        }
    }

    public func cancel(surface: NvSurfaceToken, requestId: UInt64) {
        _ = surface
        lock.lock()
        let task = tasksByRequestId.removeValue(forKey: requestId)
        lock.unlock()
        task?.cancel()
    }

    private func registerTask(requestId: UInt64, task: Task<Void, Never>) {
        guard requestId != 0 else { return }
        lock.lock()
        let old = tasksByRequestId.updateValue(task, forKey: requestId)
        lock.unlock()
        old?.cancel()
    }

    private func removeTask(requestId: UInt64) {
        guard requestId != 0 else { return }
        lock.lock()
        tasksByRequestId.removeValue(forKey: requestId)
        lock.unlock()
    }

    private static func formatMessagesPrompt(_ messages: [AiMessage]) -> String {
        messages.map { msg in
            let prefix: String
            switch msg.role {
            case .system: prefix = "System"
            case .user: prefix = "User"
            case .assistant: prefix = "Assistant"
            }
            return "\(prefix): \(msg.content)"
        }.joined(separator: "\n")
    }

    private static func parseReplyLines(_ raw: String, limit: Int) -> [SmartReplySuggestion] {
        var out: [SmartReplySuggestion] = []
        var seen = Set<String>()
        for rawLine in raw.split(whereSeparator: \.isNewline) {
            if out.count >= limit { break }
            var line = String(rawLine).trimmingCharacters(in: .whitespacesAndNewlines)
            while let first = line.first, "-*•>".contains(first) {
                line = String(line.dropFirst()).trimmingCharacters(in: .whitespaces)
            }
            if let dotIdx = line.firstIndex(where: { ".)-:".contains($0) }),
               line[..<dotIdx].allSatisfy(\.isNumber),
               !line[..<dotIdx].isEmpty,
               line[..<dotIdx].count <= 2 {
                line = String(line[line.index(after: dotIdx)...]).trimmingCharacters(in: .whitespaces)
            }
            if line.count >= 2,
               (line.hasPrefix("\"") && line.hasSuffix("\"")) || (line.hasPrefix("'") && line.hasSuffix("'")) {
                line = String(line.dropFirst().dropLast()).trimmingCharacters(in: .whitespaces)
            }
            guard !line.isEmpty, line.count <= 80 else { continue }
            let key = line.lowercased()
            if seen.insert(key).inserted {
                out.append(SmartReplySuggestion(text: line, confidence: nil))
            }
        }
        return out
    }
}
