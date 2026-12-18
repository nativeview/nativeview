/// Shared RAII handle wrapper (`NvHandle<Tag>`) for serializable `HybridType::Handle` (`u64` on the
/// wire, EXT-4): enforces non-zero IDs, rejects use-after-close and double-close with
/// `DirectError.status(ModStatus.nullHandle.rawValue)`, and closes automatically in `deinit`.

/// Phantom type tag naming a generated handle class for error diagnostics.
public protocol NvHandleTag: Sendable {
    static var typeName: String { get }
}

/// Thread-safe RAII wrapper over a non-zero `UInt64` opaque handle ID.
public final class NvHandle<Tag: NvHandleTag>: Equatable, @unchecked Sendable {
    public static func == (lhs: NvHandle<Tag>, rhs: NvHandle<Tag>) -> Bool {
        lhs === rhs
    }
    public typealias Closer = @Sendable (UInt64) throws -> Void

    private struct State: Sendable {
        var raw: UInt64
        var closer: Closer?
    }

    private let _state: NvLockedState<State>

    public init(rawValue: UInt64, closer: Closer? = nil) {
        self._state = NvLockedState(State(raw: rawValue, closer: closer))
    }

    public var isClosed: Bool {
        _state.withLock { $0.raw == 0 }
    }

    /// Returns the underlying non-zero handle ID without heap allocation, or throws `nullHandle`.
    public func requireRawValue() throws(DirectError) -> UInt64 {
        let raw = _state.withLock { $0.raw }
        guard raw != 0 else {
            throw .status(ModStatus.nullHandle.rawValue)
        }
        return raw
    }

    /// Atomically marks this handle closed and returns its raw ID (preventing `deinit` double-close).
    public func takeRawValue() throws(DirectError) -> UInt64 {
        let raw: UInt64 = _state.withLock { st in
            let id = st.raw
            if id != 0 {
                st.raw = 0
                st.closer = nil
            }
            return id
        }
        guard raw != 0 else {
            throw .status(ModStatus.nullHandle.rawValue)
        }
        return raw
    }

    /// Explicitly closes this handle and invokes its bound closer. Throws `nullHandle` on double-close.
    public func close() throws {
        let (raw, closer): (UInt64, Closer?) = _state.withLock { st in
            let id = st.raw
            if id == 0 {
                return (0, nil)
            }
            let fn = st.closer
            st.raw = 0
            st.closer = nil
            return (id, fn)
        }
        guard raw != 0 else {
            throw DirectError.status(ModStatus.nullHandle.rawValue)
        }
        if let closer {
            try closer(raw)
        }
    }

    /// Attaches the closer callback invoked by `close()` and `deinit`.
    public func bindCloser(_ closer: @escaping Closer) {
        _state.withLock { st in
            if st.raw != 0 {
                st.closer = closer
            }
        }
    }

    deinit {
        let (raw, closer): (UInt64, Closer?) = _state.withLock { st in
            let id = st.raw
            if id == 0 {
                return (0, nil)
            }
            let fn = st.closer
            st.raw = 0
            st.closer = nil
            return (id, fn)
        }
        if raw != 0, let closer {
            try? closer(raw)
        }
    }
}
