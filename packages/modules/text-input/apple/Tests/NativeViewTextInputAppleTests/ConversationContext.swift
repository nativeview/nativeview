import Foundation
import NativeViewHost
import NativeViewTextInputApple
import XCTest

final class ConversationContextTests: XCTestCase {
    func testMessageRoundtripAndUtf8() {
        let original = NvConversationContext(
            kind: .message,
            flags: [.isJunk],
            threadId: "chat-42",
            selfIdentifiers: ["me@example.com"],
            primaryRecipientIdentifiers: ["sam@example.com"],
            participants: [
                NvConversationParticipant(id: "me@example.com", displayName: "Alex Rivera"),
                NvConversationParticipant(id: "sam@example.com", displayName: "Samira 日本語 🌅"),
            ],
            entries: [
                NvConversationEntry(
                    entryId: "e-1",
                    senderId: "sam@example.com",
                    text: "Still on for dinner? 🍜",
                    sentAtUnixMs: 1_744_000_123_456,
                    replyThreadId: "sub-1",
                    primaryRecipientIds: ["me@example.com"]
                ),
            ]
        )

        guard let wire = original.encode() else {
            XCTFail("encode returned nil")
            return
        }
        guard let decoded = NvConversationContext.decode(wire) else {
            XCTFail("decode returned nil")
            return
        }
        XCTAssertNotEqual(decoded.contentHash, 0)
        XCTAssertEqual(decoded.kind, .message)
        XCTAssertTrue(decoded.isJunk)
        XCTAssertFalse(decoded.responseHasCustomSignature)
        XCTAssertEqual(decoded.threadId, "chat-42")
        XCTAssertEqual(decoded.responseSubject, "")
        XCTAssertEqual(decoded.selfIdentifiers, ["me@example.com"])
        XCTAssertEqual(decoded.primaryRecipientIdentifiers, ["sam@example.com"])
        XCTAssertEqual(decoded.secondaryRecipientIdentifiers, [])
        XCTAssertEqual(decoded.participants, original.participants)
        XCTAssertEqual(decoded.entries, original.entries)
    }

    func testMailRoundtripAndCorruptionRejection() {
        let mail = NvConversationContext(
            kind: .mail,
            flags: [.responseHasCustomSignature],
            threadId: "mail-9",
            responseSubject: "Re: Q4 Architecture",
            selfIdentifiers: ["lead@corp.dev"],
            primaryRecipientIdentifiers: ["eng@corp.dev"],
            secondaryRecipientIdentifiers: ["cc@corp.dev"],
            participants: [NvConversationParticipant(id: "lead@corp.dev", displayName: "Jordan Lee")],
            entries: [
                NvConversationEntry(
                    entryId: "m-1",
                    senderId: "eng@corp.dev",
                    text: "Benchmarks attached.",
                    sentAtUnixMs: -86_400_000,
                    replyThreadId: nil,
                    primaryRecipientIds: ["lead@corp.dev", "cc@corp.dev"]
                ),
            ]
        )
        let wire = try! XCTUnwrap(mail.encode())
        let decoded = try! XCTUnwrap(NvConversationContext.decode(wire))
        XCTAssertEqual(decoded.kind, .mail)
        XCTAssertTrue(decoded.responseHasCustomSignature)
        XCTAssertEqual(decoded.responseSubject, "Re: Q4 Architecture")
        XCTAssertEqual(decoded.secondaryRecipientIdentifiers, ["cc@corp.dev"])
        XCTAssertEqual(decoded.entries.first?.sentAtUnixMs, -86_400_000)

        // Tampered hash fails.
        var tampered = wire
        tampered[0] ^= 1
        XCTAssertNil(NvConversationContext.decode(tampered))

        // Truncated payload fails.
        XCTAssertNil(NvConversationContext.decode(Array(wire.dropLast(4))))

        // Trailing garbage fails.
        var trailing = wire
        trailing.append(contentsOf: [0, 0, 0, 0])
        XCTAssertNil(NvConversationContext.decode(trailing))
    }

    func testPasswordSuppressesConversationContext() {
        let ctx = NvConversationContext(kind: .message, threadId: "dm-1")
        let wire = try! XCTUnwrap(ctx.encode())

        XCTAssertNotNil(NvConversationContext.resolve(bytes: wire, secure: false))
        XCTAssertNil(NvConversationContext.resolve(bytes: wire, secure: true))
        XCTAssertNil(NvConversationContext.resolve(bytes: nil, secure: false))
    }
}
