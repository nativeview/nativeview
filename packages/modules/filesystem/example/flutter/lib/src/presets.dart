import 'package:nativeview_filesystem_dart/web.dart';

/// Curated file/directory picker configuration preset for the Flutter showcase.
final class FilesystemPickerPreset {
  const FilesystemPickerPreset({
    required this.keyName,
    required this.label,
    required this.title,
    required this.allowMultiple,
    required this.pickDirectories,
    required this.filters,
  });

  final String keyName;
  final String label;
  final String title;
  final bool allowMultiple;
  final bool pickDirectories;
  final List<FileFilter> filters;

  FilePickerOptions toOptions(String initialDir) => FilePickerOptions(
        title: title,
        initialDir: initialDir,
        filters: filters,
        allowMultiple: allowMultiple,
        pickDirectories: pickDirectories,
      );
}

/// Built-in picker presets matching the Desktop Skia and macOS SwiftUI showcases.
const List<FilesystemPickerPreset> kFilesystemPickerPresets = <FilesystemPickerPreset>[
  FilesystemPickerPreset(
    keyName: 'preset-single-doc',
    label: 'Single Document',
    title: 'Open Document',
    allowMultiple: false,
    pickDirectories: false,
    filters: <FileFilter>[
      FileFilter(name: 'Documents', extensions: <String>['txt', 'md', 'json']),
    ],
  ),
  FilesystemPickerPreset(
    keyName: 'preset-multi-images',
    label: 'Multiple Images',
    title: 'Import Images',
    allowMultiple: true,
    pickDirectories: false,
    filters: <FileFilter>[
      FileFilter(name: 'Images', extensions: <String>['png', 'jpg', 'webp']),
    ],
  ),
  FilesystemPickerPreset(
    keyName: 'preset-directory',
    label: 'Select Directory',
    title: 'Choose Workspace Folder',
    allowMultiple: false,
    pickDirectories: true,
    filters: <FileFilter>[],
  ),
];
