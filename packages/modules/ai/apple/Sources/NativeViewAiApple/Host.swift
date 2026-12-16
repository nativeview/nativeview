import AiHybridAbi
import CNvAbi
import Foundation
import NativeViewHost

#if canImport(FoundationModels)
import FoundationModels
#endif

/// Apple Direct-FFI AI host implementing `HybridAiHost`.
///
/// Uses Apple's on-device `FoundationModels` (`SystemLanguageModel.default` and
/// `LanguageModelSession`) on macOS 26 / iOS 26+ when available, and returns
/// `.unavailable` / `ModStatus.unsupported` cleanly on older OS versions or hardware
/// without Apple Intelligence support.
public final class AppleAiHost: HybridAiHost, Sendable {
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
                    return .unsupported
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
        return AiCapabilities(
            onDevice: true,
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
                    guard case .available = SystemLanguageModel.default.availability else {
                        completion(.failure(.status(ModStatus.notFound.rawValue)))
                        return
                    }
                    let session: LanguageModelSession
                    if let instructions = request.systemPrompt, !instructions.isEmpty {
                        session = LanguageModelSession(instructions: instructions)
                    } else {
                        session = LanguageModelSession()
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
                        model: "apple-foundation-models",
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
            temperature: 0.4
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
