import 'package:nativeview_media_picker_dart/api.dart';

Future<void> main() async {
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
    onPickMedia: (_) async => const <PickedMedia>[
      PickedMedia(
        assetId: 'photo-1',
        uriOrPath: 'file:///tmp/photo-1.jpg',
        mimeType: 'image/jpeg',
        kind: MediaKind.image,
        width: 1600,
        height: 1200,
        durationMs: 0,
        fileSizeBytes: 24576,
        thumbnailUri: null,
      ),
    ],
  );
  host.registerDefault();

  // #region quickstart
  final picker = MediaPickerClient();
  final caps = picker.capabilities();

  final picked = caps.supportsPhotoPicker
      ? await picker.pickMedia(
          const MediaPickerOptions(
            filter: MediaFilter.images,
            maxSelection: 5,
            orderedSelection: true,
            includeThumbnails: false,
            preselectedAssetIds: <String>[],
          ),
        )
      : const <PickedMedia>[];
  // #endregion quickstart

  assert(picked.length == 1 && picked.first.assetId == 'photo-1');
  print('Dart MediaPickerClient example passed: count=${picked.length}');
}
