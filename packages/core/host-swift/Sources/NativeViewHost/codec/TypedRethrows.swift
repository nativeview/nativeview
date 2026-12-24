extension String {
    /// `withUTF8` that keeps the error type of `body`. The one of the standard library only does so
    /// since Swift 6.4; before, a typed `throw` out of it becomes `any Error` and does not compile.
    @inlinable
    @inline(__always)
    mutating func withTypedUTF8<R, E: Error>(
        _ body: (UnsafeBufferPointer<UInt8>) throws(E) -> R
    ) throws(E) -> R {
        let result = withUTF8 { utf8 -> Result<R, E> in
            do throws(E) {
                return .success(try body(utf8))
            } catch {
                return .failure(error)
            }
        }
        return try result.get()
    }
}

/// `withUnsafeTemporaryAllocation` that keeps the error type of `body`, for the same reason.
@inlinable
@inline(__always)
func withTypedTemporaryAllocation<T, R, E: Error>(
    of type: T.Type, capacity: Int,
    _ body: (UnsafeMutableBufferPointer<T>) throws(E) -> R
) throws(E) -> R {
    let result = withUnsafeTemporaryAllocation(of: type, capacity: capacity) { buffer -> Result<R, E> in
        do throws(E) {
            return .success(try body(buffer))
        } catch {
            return .failure(error)
        }
    }
    return try result.get()
}
