/// Direct-First Hybrid FFI pure-Dart prelude ([ModStatus], [DirectException]).
library;

/// Signed status codes of Direct-First Hybrid FFI (Rust `NveModStatus`, `#[repr(i32)]`).
enum ModStatus {
  ok(0),
  okNone(1),
  errMessage(-1),
  unsupported(-2),
  permissionDenied(-3),
  invalidArg(-4),
  notFound(-5),
  cancelled(-6),
  ioError(-7),
  internalError(-8),
  schemaMismatch(-9),
  nullHandle(-10),
  codec(-11);

  const ModStatus(this.code);
  final int code;

  static ModStatus fromCode(int code) {
    for (final s in values) {
      if (s.code == code) return s;
    }
    return ModStatus.internalError;
  }
}

/// Exception raised by generated Dart Direct-First clients on negative status or protocol errors.
final class DirectException implements Exception {
  const DirectException(this.statusCode, this.message);

  final int statusCode;
  final String message;

  @override
  String toString() => 'DirectException($statusCode): $message';
}
