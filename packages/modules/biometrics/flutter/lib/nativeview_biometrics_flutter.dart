/// Give a sign-in screen ownership of its passkey request.
library;

import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_biometrics_dart/web.dart';
export 'package:nativeview_biometrics_dart/web.dart';

final class PasskeySession extends ValueNotifier<bool> {
  PasskeySession(this.client) : super(false);
  final BiometricsClient client;
  NvCancelToken? _active;

  Future<String> create(PasskeyRegistration options) =>
      _start((token) => client.createPasskey(options, cancelToken: token));

  Future<String> signIn(PasskeyAssertion options) =>
      _start((token) => client.authenticatePasskey(options, cancelToken: token));

  Future<String> _start(Future<String> Function(NvCancelToken) run) async {
    if (_active != null) throw StateError('A passkey request is already active');
    final token = _active = NvCancelToken();
    value = true;
    try {
      return await run(token);
    } finally {
      if (_active == token) {
        _active = null;
        value = false;
      }
    }
  }

  void abort() {
    if (_active == null) return;
    try {
      client.abort();
    } finally {
      _active?.cancel();
    }
  }

  @override
  void dispose() {
    abort();
    _active = null;
    super.dispose();
  }
}
