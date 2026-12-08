import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_secure_store_dart/web.dart';

enum ShowcaseBackendMode {
  inMemory('In-Memory Preview'),
  unsupported('Unbound (Unsupported)');

  const ShowcaseBackendMode(this.label);
  final String label;
}

class AuditRecord {
  const AuditRecord({
    required this.id,
    required this.message,
    required this.isError,
  });

  final int id;
  final String message;
  final bool isError;
}

class VaultShowcaseController extends ChangeNotifier {
  VaultShowcaseController({
    ShowcaseBackendMode initialMode = ShowcaseBackendMode.inMemory,
    InMemorySecureStoreBackend? memoryBackend,
    SecureStoreBackend? unsupportedBackend,
  })  : _mode = initialMode,
        _memoryBackend = memoryBackend ?? InMemorySecureStoreBackend(),
        _unsupportedBackend =
            unsupportedBackend ?? const UnsupportedSecureStoreBackend();

  static const String _probeService = 'io.github.nativeview.secure-store.probe';

  final InMemorySecureStoreBackend _memoryBackend;
  final SecureStoreBackend _unsupportedBackend;

  ShowcaseBackendMode _mode;
  String _service = 'io.github.nativeview.secure-store.showcase';
  String _account = 'api-token';
  String _secretText = 'nv_demo_token_2026';
  bool _revealSecret = false;
  Uint8List? _lastReadBytes;
  String _statusMessage = 'Ready';
  String? _lastError;
  int _nextLogId = 1;
  final List<AuditRecord> _logs = <AuditRecord>[];

  ShowcaseBackendMode get mode => _mode;
  String get service => _service;
  String get account => _account;
  String get secretText => _secretText;
  bool get revealSecret => _revealSecret;
  Uint8List? get lastReadBytes => _lastReadBytes;
  String get statusMessage => _statusMessage;
  String? get lastError => _lastError;
  int get memoryEntryCount => _memoryBackend.entryCount;
  List<AuditRecord> get logs => List<AuditRecord>.unmodifiable(_logs);

  SecureStoreBackend get _activeBackend => switch (_mode) {
        ShowcaseBackendMode.inMemory => _memoryBackend,
        ShowcaseBackendMode.unsupported => _unsupportedBackend,
      };

  String get formattedReadValue {
    final bytes = _lastReadBytes;
    if (bytes == null) {
      return '<not found>';
    }
    if (!_revealSecret) {
      final dotCount = bytes.length.clamp(4, 16);
      return '${'•' * dotCount} (${bytes.length} bytes)';
    }
    if (!bytes.contains(0)) {
      try {
        return utf8.decode(bytes);
      } on FormatException {
        // Fall through to hex representation.
      }
    }
    final hex = bytes
        .map((b) => b.toRadixString(16).padLeft(2, '0').toUpperCase())
        .join(' ');
    return 'hex: $hex';
  }

  void setMode(ShowcaseBackendMode next) {
    if (_mode == next) {
      return;
    }
    _mode = next;
    _lastReadBytes = null;
    _lastError = null;
    _statusMessage = 'Switched backend to ${next.label}';
    notifyListeners();
  }

  void setService(String value) {
    _service = value;
  }

  void setAccount(String value) {
    _account = value;
  }

  void setSecretText(String value) {
    _secretText = value;
  }

  void setRevealSecret(bool reveal) {
    if (_revealSecret == reveal) {
      return;
    }
    _revealSecret = reveal;
    notifyListeners();
  }

  void applyPreset({required String account, required String secret}) {
    _account = account;
    _secretText = secret;
    _lastError = null;
    _statusMessage = 'Selected preset "$account"';
    notifyListeners();
  }

  void storeUtf8Secret() {
    final bytes = Uint8List.fromList(utf8.encode(_secretText));
    _storeBytes(bytes, 'UTF-8 secret (${bytes.length} B)');
  }

  void storeBinarySample() {
    final bytes = Uint8List.fromList(<int>[0x00, 0x01, 0x7F, 0x80, 0xFE, 0xFF, 0x42]);
    _storeBytes(bytes, 'binary sample (${bytes.length} B, includes 0x00)');
  }

  void _storeBytes(Uint8List bytes, String label) {
    try {
      validateSecureStoreKey(_service, _account);
      _activeBackend.set(_service, _account, bytes);
      _lastError = null;
      _statusMessage = 'Stored $label under ($_service, $_account)';
      _appendLog('SET [${_mode.label}] $_service/$_account -> $label', isError: false);
    } on DirectException catch (err) {
      _recordError('set failed: ${_describeDirect(err)}');
    }
    notifyListeners();
  }

  void readSecret() {
    try {
      validateSecureStoreKey(_service, _account);
      _lastReadBytes = _activeBackend.get(_service, _account);
      _lastError = null;
      if (_lastReadBytes case final bytes?) {
        _statusMessage = 'Read ${bytes.length} bytes for ($_service, $_account)';
        _appendLog(
          'GET [${_mode.label}] $_service/$_account -> ${bytes.length} B',
          isError: false,
        );
      } else {
        _statusMessage = 'No entry stored for ($_service, $_account)';
        _appendLog('GET [${_mode.label}] $_service/$_account -> null', isError: false);
      }
    } on DirectException catch (err) {
      _recordError('get failed: ${_describeDirect(err)}');
    }
    notifyListeners();
  }

  void deleteSecret() {
    try {
      validateSecureStoreKey(_service, _account);
      final deleted = _activeBackend.delete(_service, _account);
      if (deleted) {
        _lastReadBytes = null;
      }
      _lastError = null;
      _statusMessage = deleted
          ? 'Deleted entry for ($_service, $_account)'
          : 'No entry existed for ($_service, $_account)';
      _appendLog(
        'DELETE [${_mode.label}] $_service/$_account -> deleted=$deleted',
        isError: false,
      );
    } on DirectException catch (err) {
      _recordError('delete failed: ${_describeDirect(err)}');
    }
    notifyListeners();
  }

  void probeEmptyService() {
    _runValidationProbe('empty service', '', 'probe');
  }

  void probeEmptyAccount() {
    _runValidationProbe('empty account', _probeService, '');
  }

  void probeEmbeddedNulService() {
    _runValidationProbe('embedded NUL service', 'bad\u0000svc', 'probe');
  }

  void probeEmbeddedNulAccount() {
    _runValidationProbe('embedded NUL account', _probeService, 'bad\u0000acct');
  }

  void clearLogs() {
    _logs.clear();
    notifyListeners();
  }

  void _runValidationProbe(String label, String svc, String acct) {
    try {
      validateSecureStoreKey(svc, acct);
      _recordError('Validation probe ($label) unexpectedly succeeded');
    } on DirectException catch (err) {
      final detail = _describeDirect(err);
      if (err.statusCode != ModStatus.invalidArg.code) {
        _recordError('Validation probe ($label) returned unexpected status: $detail');
      } else {
        _lastError = 'Rejected $label as expected: $detail';
        _statusMessage = 'Validation probe passed ($label)';
        _appendLog('PROBE [${_mode.label}] $label -> $detail', isError: false);
      }
    }
    notifyListeners();
  }

  void _recordError(String message) {
    _lastError = message;
    _statusMessage = 'Operation failed';
    _appendLog('ERR [${_mode.label}] $message', isError: true);
  }

  void _appendLog(String message, {required bool isError}) {
    _logs.insert(
      0,
      AuditRecord(id: _nextLogId++, message: message, isError: isError),
    );
    if (_logs.length > 40) {
      _logs.removeRange(40, _logs.length);
    }
  }

  String _describeDirect(DirectException err) =>
      'status=${err.statusCode} (${err.message})';
}
