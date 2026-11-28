/// Direct-First Hybrid FFI pure-Dart prelude ([ModStatus], [DirectException], ABI validation).
library;

import 'wire_codec.dart' show WireCodecException;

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

  static ModStatus? tryFromCode(int code) {
    for (final s in values) {
      if (s.code == code) return s;
    }
    return null;
  }

  static ModStatus fromCode(int code) => tryFromCode(code) ?? ModStatus.internalError;

  static ModStatus decodeCode(int code) {
    final status = tryFromCode(code);
    if (status == null) {
      throw WireCodecException('invalid ModStatus discriminant: $code');
    }
    return status;
  }
}

/// Validates a raw C-ABI `uint8_t` boolean byte (`0` or `1`).
bool decodeBoolAbi(int raw) {
  if (raw == 0) return false;
  if (raw == 1) return true;
  throw DirectException(ModStatus.codec.code, 'invalid ABI bool byte: $raw');
}

/// Exception raised by generated Dart Direct-First clients on negative status or protocol errors.
final class DirectException implements Exception {
  const DirectException(this.statusCode, this.message);

  final int statusCode;
  final String message;

  @override
  String toString() => 'DirectException($statusCode): $message';
}
