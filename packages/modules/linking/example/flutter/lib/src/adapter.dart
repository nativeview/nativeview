/// In-memory [LinkingPlatformAdapter] and driver mode selection for the Flutter showcase.
library;

import 'dart:collection' show UnmodifiableListView;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_linking_dart/web.dart';

/// Active platform adapter mode selectable in the showcase header.
enum LinkingDriverMode {
  inMemory('In-Memory Driver'),
  unsupported('Unbound Host');

  const LinkingDriverMode(this.label);

  final String label;
}

/// Deterministic in-memory [LinkingPlatformAdapter] recording opened URLs without spawning
/// external browsers or OS handlers during interactive previews and widget tests.
final class InMemoryLinkingAdapter implements LinkingPlatformAdapter {
  InMemoryLinkingAdapter({
    Set<String>? supportedSchemes,
  }) : _supportedSchemes = <String>{
          for (final scheme in supportedSchemes ?? defaultSupportedSchemes)
            scheme.toLowerCase(),
        };

  /// Default schemes treated as registered handlers by the in-memory showcase driver.
  static const Set<String> defaultSupportedSchemes = <String>{
    'https',
    'http',
    'mailto',
    'tel',
    'nvdemo',
    'nv',
  };

  final Set<String> _supportedSchemes;
  final List<String> _openedUrls = <String>[];

  /// Snapshot of every validated URL opened through this adapter.
  List<String> get openedUrls => UnmodifiableListView<String>(_openedUrls);

  /// Schemes currently treated as having a registered platform handler.
  Set<String> get supportedSchemes => Set<String>.unmodifiable(_supportedSchemes);

  @override
  bool canOpenUrl(Uri uri) => _supportedSchemes.contains(uri.scheme.toLowerCase());

  @override
  void openUrl(Uri uri) {
    if (!canOpenUrl(uri)) {
      throw DirectException(
        ModStatus.ioError.code,
        'no registered handler for scheme: ${uri.scheme}',
      );
    }
    _openedUrls.add(uri.toString());
  }

  /// Clears recorded opened URLs.
  void clearOpened() => _openedUrls.clear();
}
