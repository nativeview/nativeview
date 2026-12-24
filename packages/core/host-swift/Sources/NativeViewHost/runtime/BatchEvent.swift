/// `BatchEvent`: one event that owns its batch, for handlers that keep events after the borrowed
/// batch they came in is gone.

import Foundation

/// One event of an owned batch. Its accessors read the batch's own storage (shared, never copied per
/// event) and mean the same as the `EventBatchReader` ones for that index.
public struct BatchEvent: Sendable {
    fileprivate let batch: EventBatchBuilder
    fileprivate let index: Int

    public var record: EventRecord { read { $0.record(at: index)! } }

    /// UTF-8 text of a table event pushed with text, else `nil`.
    public var text: String? { read { r in r.textBytes(at: index).map { String(decoding: $0, as: UTF8.self) } } }

    /// W3C key name of a key event, else `nil`.
    public var key: String? { read { r in r.keyBytes(at: index).map { String(decoding: $0, as: UTF8.self) } } }

    /// Physical key code of a key event, else `nil`.
    public var code: String? { read { r in r.codeBytes(at: index).map { String(decoding: $0, as: UTF8.self) } } }

    /// Name of a custom event, else `nil`.
    public var name: String? {
        guard record.isCustom else { return nil }
        return read { r in r.customNameBytes(at: index).map { String(decoding: $0, as: UTF8.self) } }
    }

    /// Payload bytes: a custom event's data after its name, any other event's whole byte run.
    public var data: [UInt8] { read { Array($0.customData(at: index)) } }

    /// A custom event's data, named or not, as a dynamic value; `nil` when it is not one valid
    /// `NvBinValue`.
    public var value: DynamicValue? { record.table.value == nvTableCustom ? try? DynamicValue(bytes: data) : nil }

    private func read<R>(_ body: (EventBatchReader) -> R) -> R { batch.withValidated(body) }
}

extension BatchEvent: Equatable {
    /// Equal events, wherever their bytes lie in their batches.
    public static func == (a: BatchEvent, b: BatchEvent) -> Bool {
        a.read { ra in
            b.read { rb in
                ra.record(at: a.index)!.atOffsetZero == rb.record(at: b.index)!.atOffsetZero
                    && ra.bytes(at: a.index).elementsEqual(rb.bytes(at: b.index))
            }
        }
    }
}

extension EventBatchBuilder {
    /// The batch's events in order. Creating and indexing the collection allocates nothing.
    public var events: Events { Events(batch: self) }

    public struct Events: RandomAccessCollection, Sendable {
        fileprivate let batch: EventBatchBuilder

        public var startIndex: Int { 0 }
        public var endIndex: Int { batch.count }

        public subscript(index: Int) -> BatchEvent {
            precondition(index >= 0 && index < batch.count, "event index out of range")
            return BatchEvent(batch: batch, index: index)
        }
    }
}

extension EventRecord {
    /// Wall-clock microseconds: the `timestamp` of an event the host creates itself.
    public static func nowUs() -> UInt64 { UInt64(max(0, Date().timeIntervalSince1970) * 1_000_000) }

    fileprivate var atOffsetZero: EventRecord {
        EventRecord(timestamp: timestamp, table: table, surface: surface, node: node, event: event, flags: flags,
                    p0: p0, p1: p1, p2: p2, p3: p3, p4: p4, p5: p5, bytesOffset: 0, bytesLen: bytesLen)
    }
}
