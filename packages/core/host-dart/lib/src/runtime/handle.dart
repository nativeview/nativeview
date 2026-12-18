/// Shared RAII + [Finalizer] handle base class for serializable `HybridType::Handle` (`u64` on the
/// wire, EXT-4).
///
/// Zero per-call allocation: [requireRawValue] is a single integer check. Rejects both
/// use-after-close and double-close with [DirectException] (`ModStatus.nullHandle`).
library;

import 'direct_hybrid.dart' show DirectException, ModStatus;

/// Callback invoked when a handle closes explicitly or via GC finalization.
typedef NvHandleCloser = void Function(int rawValue);

/// Base class for generated typed handle wrappers (`class <Name> extends NvHandle`).
base class NvHandle {
  static final Finalizer<void Function()> _finalizer = Finalizer((fn) {
    try {
      fn();
    } catch (_) {
      // Never throw inside a GC finalizer.
    }
  });

  final String _typeName;
  int _raw;
  NvHandleCloser? _closer;

  NvHandle(this._typeName, int rawValue, {NvHandleCloser? closer})
      : _raw = rawValue,
        _closer = rawValue == 0 ? null : closer {
    if (_raw != 0 && _closer != null) {
      final id = _raw;
      final fn = _closer!;
      _finalizer.attach(this, () => fn(id), detach: this);
    }
  }

  /// True once [close] or [takeRawValue] has released this handle.
  bool get isClosed => _raw == 0;

  /// Returns the non-zero handle ID without allocating, or throws `ModStatus.nullHandle`.
  int requireRawValue() {
    if (_raw == 0) {
      throw DirectException(ModStatus.nullHandle.code, '$_typeName already closed');
    }
    return _raw;
  }

  /// Marks this handle closed, detaches its finalizer, and returns its raw ID (used when
  /// explicitly invoking a module's destroy method so GC cannot double-close).
  int takeRawValue() {
    if (_raw == 0) {
      throw DirectException(ModStatus.nullHandle.code, '$_typeName already closed');
    }
    final id = _raw;
    _raw = 0;
    _closer = null;
    _finalizer.detach(this);
    return id;
  }

  /// Binds (or replaces) the closer invoked by [close] and GC finalization.
  void bindCloser(NvHandleCloser closer) {
    if (_raw == 0) return;
    _finalizer.detach(this);
    _closer = closer;
    final id = _raw;
    _finalizer.attach(this, () => closer(id), detach: this);
  }

  /// Explicitly closes this handle and invokes its closer. Calling [close] twice throws
  /// [DirectException] with [ModStatus.nullHandle].
  void close() {
    if (_raw == 0) {
      throw DirectException(ModStatus.nullHandle.code, '$_typeName already closed');
    }
    final id = _raw;
    final fn = _closer;
    _raw = 0;
    _closer = null;
    _finalizer.detach(this);
    if (fn != null) {
      fn(id);
    }
  }
}
