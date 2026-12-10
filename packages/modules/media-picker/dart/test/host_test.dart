import 'dart:ffi' as ffi;

import 'package:nativeview_host/ffi.dart' show NvSurfaceToken;
import 'package:nativeview_media_picker_dart/api.dart';
import 'package:test/test.dart';

void main() {
  test('DartMediaPickerHost advertises capabilities and manages embedded sessions', () async {
    final surface = ffi.Struct.create<NvSurfaceToken>();
    final host = DartMediaPickerHost(
      advertisedCapabilities: const MediaPickerCapabilities(
        supportsPhotoPicker: true,
        supportsEmbeddedPicker: true,
        supportsSystemCamera: false,
        supportsVideo: true,
        supportsMultiSelect: true,
        supportsOrderedSelection: true,
        reserved0: 0,
        reserved1: 0,
      ),
      onPickMedia: (opts) async => <PickedMedia>[
        const PickedMedia(
          assetId: 'dart-1',
          uriOrPath: '/tmp/dart-1.jpg',
          mimeType: 'image/jpeg',
          kind: MediaKind.image,
          width: 800,
          height: 600,
          durationMs: 0,
          fileSizeBytes: 1024,
          thumbnailUri: null,
        ),
      ],
    );

    final caps = host.capabilities(surface);
    expect(caps.supportsPhotoPicker, isTrue);
    expect(caps.supportsEmbeddedPicker, isTrue);

    final picked = await host.pickMedia(
      surface,
      const MediaPickerOptions(
        filter: MediaFilter.images,
        maxSelection: 3,
        orderedSelection: true,
        includeThumbnails: false,
        preselectedAssetIds: <String>[],
      ),
    );
    expect(picked, hasLength(1));
    expect(picked.first.assetId, 'dart-1');

    final id = host.openEmbedded(
      surface,
      const EmbeddedPickerOptions(
        filter: MediaFilter.images,
        maxSelection: 5,
        orderedSelection: true,
        continuousSelection: true,
        showSearchBar: false,
        showAlbums: true,
        accentColorRgba: 0,
        preselectedAssetIds: <String>[],
      ),
    );
    expect(id, greaterThan(0));
    host.deselectItems(surface, id, <String>['dart-1']);
    host.closeEmbedded(surface, id);
  });
}
