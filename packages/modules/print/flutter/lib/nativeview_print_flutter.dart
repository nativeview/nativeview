/// Lifecycle-managed print session controller for Flutter screens.
library;

import 'package:flutter/foundation.dart';
import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_print_dart/web.dart';
export 'package:nativeview_print_dart/web.dart';

final class PrintSession extends ValueNotifier<bool> {
  PrintSession(this.client) : super(false);
  final PrintClient client;
  NvCancelToken? _active;

  PrintCapabilities capabilities() => client.capabilities();

  Future<PrintResult> printCurrent(PrintOptions options) =>
      _start((token) => client.printCurrent(options, cancelToken: token));

  Future<PrintResult> printPdf(Uint8List pdfBytes, PrintOptions options) =>
      _start((token) => client.printPdf(pdfBytes, options, cancelToken: token));

  Future<PrintResult> printHtml(String html, PrintOptions options) =>
      _start((token) => client.printHtml(html, options, cancelToken: token));

  Future<PrintResult> _start(Future<PrintResult> Function(NvCancelToken) run) async {
    if (_active != null) throw StateError('A print job is already active');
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

  void cancel() {
    if (_active == null) return;
    try {
      client.cancelActive();
    } finally {
      _active?.cancel();
    }
  }

  @override
  void dispose() {
    cancel();
    _active = null;
    super.dispose();
  }
}
