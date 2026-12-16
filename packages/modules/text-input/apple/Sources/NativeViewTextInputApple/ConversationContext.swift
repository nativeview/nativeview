import Foundation
import NativeViewHost

#if canImport(UIKit) && !os(watchOS) && !os(tvOS) && !os(visionOS) && !targetEnvironment(macCatalyst)
import UIKit
#endif

/// Conversation transport kind (`Message` vs `Mail`), single-sourced from
/// ``NvTextInputConversationPolicy``.
public enum NvConversationKind: UInt32, Equatable, Hashable, Sendable {
    case message = 0
    case mail = 1

    public init?(wireValue: UInt32) {
        switch Int(wireValue) {
        case NvTextInputConversationPolicy.textInputConversationKindMessage:
            self = .message
        case NvTextInputConversationPolicy.textInputConversationKindMail:
            self = .mail
        default:
            return nil
        }
    }
}

/// Bitflags for `nv.res.conversation_context`, single-sourced from ``NvTextInputConversationPolicy``.
public struct NvConversationFlags: OptionSet, Equatable, Hashable, Sendable {
    public let rawValue: UInt32

    public init(rawValue: UInt32) {
        self.rawValue = rawValue
    }

    public static let isJunk = NvConversationFlags(
        rawValue: UInt32(NvTextInputConversationPolicy.textInputConversationFlagIsJunk)
    )
    public static let responseHasCustomSignature = NvConversationFlags(
        rawValue: UInt32(NvTextInputConversationPolicy.textInputConversationFlagResponseHasCustomSignature)
    )
    public static let knownMask: UInt32 = isJunk.rawValue | responseHasCustomSignature.rawValue
}

/// One participant `(id, displayName)` from `nv.res.conversation_context`.
public struct NvConversationParticipant: Equatable, Hashable, Sendable {
    public let id: String
    public let displayName: String

    public init(id: String, displayName: String) {
        self.id = id
        self.displayName = displayName
    }
}

/// One chronological message or mail entry from `nv.res.conversation_context`.
public struct NvConversationEntry: Equatable, Hashable, Sendable {
    public let entryId: String
    public let senderId: String
    public let text: String
    public let sentAtUnixMs: Int64
    public let replyThreadId: String?
    public let primaryRecipientIds: [String]

    public init(
        entryId: String,
        senderId: String,
        text: String,
        sentAtUnixMs: Int64 = 0,
        replyThreadId: String? = nil,
        primaryRecipientIds: [String] = []
    ) {
        self.entryId = entryId
        self.senderId = senderId
        self.text = text
        self.sentAtUnixMs = sentAtUnixMs
        self.replyThreadId = replyThreadId
        self.primaryRecipientIds = primaryRecipientIds
    }
}

/// Decoded, validated `nv.res.conversation_context` flat resource plus its 64-bit `xxh64` content hash.
public struct NvConversationContext: Equatable, Hashable, Sendable {
    public static let headerWords = NvTextInputConversationPolicy.textInputConversationHeaderWords
    public static let hashStartWord = NvTextInputConversationPolicy.textInputConversationHashStartWord

    public let contentHash: UInt64
    public let kind: NvConversationKind
    public let flags: NvConversationFlags
    public let threadId: String
    public let responseSubject: String
    public let selfIdentifiers: [String]
    public let primaryRecipientIdentifiers: [String]
    public let secondaryRecipientIdentifiers: [String]
    public let participants: [NvConversationParticipant]
    public let entries: [NvConversationEntry]

    public var isJunk: Bool { flags.contains(.isJunk) }
    public var responseHasCustomSignature: Bool { flags.contains(.responseHasCustomSignature) }

    public init(
        contentHash: UInt64 = 0,
        kind: NvConversationKind = .message,
        flags: NvConversationFlags = [],
        threadId: String,
        responseSubject: String = "",
        selfIdentifiers: [String] = [],
        primaryRecipientIdentifiers: [String] = [],
        secondaryRecipientIdentifiers: [String] = [],
        participants: [NvConversationParticipant] = [],
        entries: [NvConversationEntry] = []
    ) {
        self.contentHash = contentHash
        self.kind = kind
        self.flags = flags
        self.threadId = threadId
        self.responseSubject = responseSubject
        self.selfIdentifiers = selfIdentifiers
        self.primaryRecipientIdentifiers = primaryRecipientIdentifiers
        self.secondaryRecipientIdentifiers = secondaryRecipientIdentifiers
        self.participants = participants
        self.entries = entries
    }

    /// Resolves and decodes `bytes`, strictly returning `nil` whenever `secure` is `true` so
    /// password fields never expose conversation context to OS keyboards.
    public static func resolve(bytes: [UInt8]?, secure: Bool) -> NvConversationContext? {
        guard !secure, let bytes, !bytes.isEmpty else { return nil }
        return decode(bytes)
    }

    /// Encodes this context into canonical little-endian `nv.res.conversation_context` wire bytes.
    public func encode() -> [UInt8]? {
        guard selfIdentifiers.count <= NvTextInputConversationPolicy.maxTextInputConversationIds,
              primaryRecipientIdentifiers.count <= NvTextInputConversationPolicy.maxTextInputConversationIds,
              secondaryRecipientIdentifiers.count <= NvTextInputConversationPolicy.maxTextInputConversationIds,
              participants.count <= NvTextInputConversationPolicy.maxTextInputConversationParticipants,
              entries.count <= NvTextInputConversationPolicy.maxTextInputConversationEntries,
              (flags.rawValue & ~NvConversationFlags.knownMask) == 0
        else { return nil }

        var words: [UInt32] = [
            0, 0,
            kind.rawValue,
            flags.rawValue,
            UInt32(selfIdentifiers.count),
            UInt32(primaryRecipientIdentifiers.count),
            UInt32(secondaryRecipientIdentifiers.count),
            UInt32(participants.count),
            UInt32(entries.count),
        ]

        func appendStr(_ text: String, maxBytes: Int) -> Bool {
            let utf8 = Array(text.utf8)
            guard utf8.count <= maxBytes else { return false }
            words.append(UInt32(utf8.count))
            let paddedWords = (utf8.count + 3) / 4
            var idx = 0
            for _ in 0..<paddedWords {
                let b0: UInt32 = idx < utf8.count ? UInt32(utf8[idx]) : 0
                let b1: UInt32 = (idx + 1) < utf8.count ? UInt32(utf8[idx + 1]) : 0
                let b2: UInt32 = (idx + 2) < utf8.count ? UInt32(utf8[idx + 2]) : 0
                let b3: UInt32 = (idx + 3) < utf8.count ? UInt32(utf8[idx + 3]) : 0
                words.append(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24))
                idx += 4
            }
            return true
        }

        let maxId = NvTextInputConversationPolicy.maxTextInputConversationIdBytes
        let maxText = NvTextInputConversationPolicy.maxTextInputConversationTextBytes
        guard appendStr(threadId, maxBytes: maxId),
              appendStr(responseSubject, maxBytes: maxText)
        else { return nil }

        for s in selfIdentifiers { guard appendStr(s, maxBytes: maxId) else { return nil } }
        for s in primaryRecipientIdentifiers { guard appendStr(s, maxBytes: maxId) else { return nil } }
        for s in secondaryRecipientIdentifiers { guard appendStr(s, maxBytes: maxId) else { return nil } }
        for p in participants {
            guard appendStr(p.id, maxBytes: maxId), appendStr(p.displayName, maxBytes: maxId) else { return nil }
        }
        for e in entries {
            guard e.primaryRecipientIds.count <= NvTextInputConversationPolicy.maxTextInputConversationIds else {
                return nil
            }
            let ts = UInt64(bitPattern: e.sentAtUnixMs)
            words.append(UInt32(truncatingIfNeeded: ts))
            words.append(UInt32(truncatingIfNeeded: ts >> 32))
            words.append(UInt32(e.primaryRecipientIds.count))
            guard appendStr(e.entryId, maxBytes: maxId),
                  appendStr(e.senderId, maxBytes: maxId),
                  appendStr(e.text, maxBytes: maxText),
                  appendStr(e.replyThreadId ?? "", maxBytes: maxId)
            else { return nil }
            for rid in e.primaryRecipientIds {
                guard appendStr(rid, maxBytes: maxId) else { return nil }
            }
            guard words.count <= NvTextInputConversationPolicy.maxTextInputConversationWords else { return nil }
        }
        guard words.count <= NvTextInputConversationPolicy.maxTextInputConversationWords else { return nil }

        var hasher = Xxh64Hasher(seed: NvTextInputTables.TextInput.conversationContextResourceKind.value)
        for i in Self.hashStartWord..<words.count {
            hasher.update(u32: words[i])
        }
        let digest = hasher.digest()
        words[0] = UInt32(truncatingIfNeeded: digest)
        words[1] = UInt32(truncatingIfNeeded: digest >> 32)

        var out: [UInt8] = []
        out.reserveCapacity(words.count * 4)
        for w in words {
            out.append(UInt8(w & 0xFF))
            out.append(UInt8((w >> 8) & 0xFF))
            out.append(UInt8((w >> 16) & 0xFF))
            out.append(UInt8((w >> 24) & 0xFF))
        }
        return out
    }

    /// Validates and decodes raw little-endian `nv.res.conversation_context` wire bytes.
    public static func decode(_ bytes: [UInt8]) -> NvConversationContext? {
        bytes.withUnsafeBufferPointer { decode($0) }
    }

    /// Validates and decodes from a raw byte buffer without copying the input.
    public static func decode(_ bytes: UnsafeBufferPointer<UInt8>) -> NvConversationContext? {
        guard bytes.count >= headerWords * 4, (bytes.count % 4) == 0 else { return nil }
        guard let base = bytes.baseAddress else { return nil }
        let totalWords = bytes.count / 4
        guard totalWords <= NvTextInputConversationPolicy.maxTextInputConversationWords else { return nil }

        func readU32(_ wordIndex: Int) -> UInt32 {
            let off = wordIndex * 4
            return UInt32(base[off])
                | (UInt32(base[off + 1]) << 8)
                | (UInt32(base[off + 2]) << 16)
                | (UInt32(base[off + 3]) << 24)
        }

        let contentHash = UInt64(readU32(0)) | (UInt64(readU32(1)) << 32)
        guard let kind = NvConversationKind(wireValue: readU32(2)) else { return nil }
        let rawFlags = readU32(3)
        guard (rawFlags & ~NvConversationFlags.knownMask) == 0 else { return nil }

        let selfCountU32 = readU32(4)
        let primaryCountU32 = readU32(5)
        let secondaryCountU32 = readU32(6)
        let participantCountU32 = readU32(7)
        let entryCountU32 = readU32(8)
        guard selfCountU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationIds),
              primaryCountU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationIds),
              secondaryCountU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationIds),
              participantCountU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationParticipants),
              entryCountU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationEntries)
        else { return nil }

        let hashOffset = hashStartWord * 4
        var hasher = Xxh64Hasher(seed: NvTextInputTables.TextInput.conversationContextResourceKind.value)
        let payloadRaw = UnsafeRawBufferPointer(start: base.advanced(by: hashOffset), count: bytes.count - hashOffset)
        hasher.update(payloadRaw)
        guard hasher.digest() == contentHash else { return nil }

        var pos = headerWords
        func readStr(maxBytes: Int) -> String? {
            guard pos < totalWords else { return nil }
            let byteLenU32 = readU32(pos)
            guard byteLenU32 <= UInt32(maxBytes) else { return nil }
            let byteLen = Int(byteLenU32)
            let paddedWords = (byteLen + 3) / 4
            guard 1 + paddedWords <= totalWords - pos else { return nil }
            let dataOff = (pos + 1) * 4
            let paddedBytes = paddedWords * 4
            for pad in byteLen..<paddedBytes {
                if base[dataOff + pad] != 0 { return nil }
            }
            let strBuf = UnsafeBufferPointer(start: base.advanced(by: dataOff), count: byteLen)
            guard let decoded = String(bytes: strBuf, encoding: .utf8) else { return nil }
            pos += 1 + paddedWords
            return decoded
        }

        let maxId = NvTextInputConversationPolicy.maxTextInputConversationIdBytes
        let maxText = NvTextInputConversationPolicy.maxTextInputConversationTextBytes

        guard let threadId = readStr(maxBytes: maxId),
              let responseSubject = readStr(maxBytes: maxText)
        else { return nil }

        var selfIds: [String] = []
        selfIds.reserveCapacity(Int(selfCountU32))
        for _ in 0..<Int(selfCountU32) {
            guard let s = readStr(maxBytes: maxId) else { return nil }
            selfIds.append(s)
        }

        var primaryIds: [String] = []
        primaryIds.reserveCapacity(Int(primaryCountU32))
        for _ in 0..<Int(primaryCountU32) {
            guard let s = readStr(maxBytes: maxId) else { return nil }
            primaryIds.append(s)
        }

        var secondaryIds: [String] = []
        secondaryIds.reserveCapacity(Int(secondaryCountU32))
        for _ in 0..<Int(secondaryCountU32) {
            guard let s = readStr(maxBytes: maxId) else { return nil }
            secondaryIds.append(s)
        }

        var participants: [NvConversationParticipant] = []
        participants.reserveCapacity(Int(participantCountU32))
        for _ in 0..<Int(participantCountU32) {
            guard let id = readStr(maxBytes: maxId),
                  let name = readStr(maxBytes: maxId)
            else { return nil }
            participants.append(NvConversationParticipant(id: id, displayName: name))
        }

        var entries: [NvConversationEntry] = []
        entries.reserveCapacity(Int(entryCountU32))
        for _ in 0..<Int(entryCountU32) {
            guard 3 <= totalWords - pos else { return nil }
            let tsLo = UInt64(readU32(pos))
            let tsHi = UInt64(readU32(pos + 1))
            let rcU32 = readU32(pos + 2)
            guard rcU32 <= UInt32(NvTextInputConversationPolicy.maxTextInputConversationIds) else { return nil }
            pos += 3
            let sentAtUnixMs = Int64(bitPattern: tsLo | (tsHi << 32))
            guard let entryId = readStr(maxBytes: maxId),
                  let senderId = readStr(maxBytes: maxId),
                  let text = readStr(maxBytes: maxText),
                  let replyRaw = readStr(maxBytes: maxId)
            else { return nil }
            var entryRecipients: [String] = []
            entryRecipients.reserveCapacity(Int(rcU32))
            for _ in 0..<Int(rcU32) {
                guard let r = readStr(maxBytes: maxId) else { return nil }
                entryRecipients.append(r)
            }
            entries.append(
                NvConversationEntry(
                    entryId: entryId,
                    senderId: senderId,
                    text: text,
                    sentAtUnixMs: sentAtUnixMs,
                    replyThreadId: replyRaw.isEmpty ? nil : replyRaw,
                    primaryRecipientIds: entryRecipients
                )
            )
        }

        guard pos == totalWords else { return nil }
        return NvConversationContext(
            contentHash: contentHash,
            kind: kind,
            flags: NvConversationFlags(rawValue: rawFlags),
            threadId: threadId,
            responseSubject: responseSubject,
            selfIdentifiers: selfIds,
            primaryRecipientIdentifiers: primaryIds,
            secondaryRecipientIdentifiers: secondaryIds,
            participants: participants,
            entries: entries
        )
    }
}

#if canImport(UIKit) && !os(watchOS) && !os(tvOS) && !os(visionOS) && !targetEnvironment(macCatalyst)
@available(iOS 18.4, *)
public extension NvConversationContext {
    /// Builds a UIKit `UIMessageConversationContext` or `UIMailConversationContext` from this
    /// decoded `nv.res.conversation_context`.
    func toUIKitConversationContext() -> UIConversationContext {
        let context: UIConversationContext
        switch kind {
        case .message:
            let msg = UIMessageConversationContext()
            msg.isJunk = isJunk
            context = msg
        case .mail:
            let mail = UIMailConversationContext()
            mail.responseSubject = responseSubject
            mail.responseHasCustomSignature = responseHasCustomSignature
            mail.responseSecondaryRecipientIdentifiers = Set(secondaryRecipientIdentifiers)
            context = mail
        }

        context.threadIdentifier = threadId
        context.selfIdentifiers = Set(selfIdentifiers)
        context.responsePrimaryRecipientIdentifiers = Set(primaryRecipientIdentifiers)

        let formatter = PersonNameComponentsFormatter()
        var names: [String: PersonNameComponents] = [:]
        names.reserveCapacity(participants.count)
        for p in participants {
            if let parsed = formatter.personNameComponents(from: p.displayName) {
                names[p.id] = parsed
            } else {
                var fallback = PersonNameComponents()
                fallback.givenName = p.displayName
                names[p.id] = fallback
            }
        }
        context.participantNameByIdentifier = names

        context.entries = entries.map { e in
            let entry = UIConversationContext.Entry()
            entry.entryIdentifier = e.entryId
            entry.senderIdentifier = e.senderId
            entry.text = e.text
            entry.sentDate = e.sentAtUnixMs > 0
                ? Date(timeIntervalSince1970: Double(e.sentAtUnixMs) / 1000.0)
                : Date()
            entry.replyThreadIdentifier = e.replyThreadId
            entry.primaryRecipientIdentifiers = Set(e.primaryRecipientIds)
            return entry
        }
        return context
    }
}

public extension NvConversationContext {
    /// Applies `context` (or clears to `nil` when `secure` is `true` or `context` is `nil`) onto
    /// a `UITextField`, notifying `inputDelegate?.conversationContext(_:didChange:)` when focused.
    @MainActor
    static func apply(_ context: NvConversationContext?, secure: Bool, to field: UITextField) {
        if #available(iOS 18.4, *) {
            let uiContext: UIConversationContext? = secure ? nil : context?.toUIKitConversationContext()
            field.conversationContext = uiContext
            if field.isFirstResponder {
                field.inputDelegate?.conversationContext(uiContext, didChange: field)
            }
        }
    }

    /// Applies `context` (or clears to `nil` when `secure` is `true` or `context` is `nil`) onto
    /// a `UITextView`, notifying `inputDelegate?.conversationContext(_:didChange:)` when focused.
    @MainActor
    static func apply(_ context: NvConversationContext?, secure: Bool, to textView: UITextView) {
        if #available(iOS 18.4, *) {
            let uiContext: UIConversationContext? = secure ? nil : context?.toUIKitConversationContext()
            textView.conversationContext = uiContext
            if textView.isFirstResponder {
                textView.inputDelegate?.conversationContext(uiContext, didChange: textView)
            }
        }
    }
}
#endif
