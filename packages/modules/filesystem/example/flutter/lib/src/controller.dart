import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:nativeview_filesystem_dart/web.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'driver.dart';
import 'presets.dart';
import 'validation.dart';

/// Active driver mode selectable in the Flutter showcase UI.
enum FilesystemDriverMode {
  nativeDart('DartFilesystemHost'),
  inMemory('In-Memory Driver');

  const FilesystemDriverMode(this.label);

  final String label;
}

/// Sequenced operation log entry rendered by the showcase screen.
final class LoggedFilesystemOp {
  const LoggedFilesystemOp({
    required this.sequence,
    required this.summary,
    this.isError = false,
  });

  final int sequence;
  final String summary;
  final bool isError;
}

/// Testable [ChangeNotifier] driving the Flutter filesystem showcase.
final class FilesystemShowcaseController extends ChangeNotifier {
  FilesystemShowcaseController({
    FilesystemShowcaseDriver? driver,
    FilesystemDriverMode? initialMode,
  }) : _mode = initialMode ??
            (kIsWeb ? FilesystemDriverMode.inMemory : FilesystemDriverMode.nativeDart) {
    if (driver != null) {
      _activeDriver = driver;
      if (driver is InMemoryFilesystemDriver) {
        _inMemoryDriver = driver;
        _mode = FilesystemDriverMode.inMemory;
      } else if (driver is NativeFilesystemDriver) {
        _nativeDriver = driver;
        _mode = FilesystemDriverMode.nativeDart;
      }
    } else {
      if (_mode == FilesystemDriverMode.nativeDart) {
        _nativeDriver = NativeFilesystemDriver();
        _ownsNativeDriver = true;
        _activeDriver = _nativeDriver!;
      } else {
        _inMemoryDriver = InMemoryFilesystemDriver();
        _ownsInMemoryDriver = true;
        _activeDriver = _inMemoryDriver!;
      }
    }
    queryAllStandardPaths();
    refreshWorkspace();
  }

  FilesystemDriverMode _mode;
  NativeFilesystemDriver? _nativeDriver;
  InMemoryFilesystemDriver? _inMemoryDriver;
  late FilesystemShowcaseDriver _activeDriver;
  bool _ownsNativeDriver = false;
  bool _ownsInMemoryDriver = false;

  final Map<StandardPathKind, String> _standardPaths = <StandardPathKind, String>{};
  List<String> _pickedPaths = const <String>[];
  String? _savedPath;
  int? _pendingRequestId;
  List<WorkspaceFileEntry> _workspaceEntries = const <WorkspaceFileEntry>[];
  String? _selectedFilePath;
  String? _selectedFileContent;
  WorkspaceFileEntry? _selectedEntryStat;
  String _lastOperation = 'Ready';
  String? _lastError;
  List<String> _validationErrors = const <String>[];
  int _operationCount = 0;
  int _nextRequestId = 1;
  int _nextLogSeq = 1;
  final List<LoggedFilesystemOp> _operationLog = <LoggedFilesystemOp>[];
  bool _disposed = false;

  FilesystemDriverMode get mode => _mode;
  FilesystemShowcaseDriver get driver => _activeDriver;
  String get workspaceRoot => _activeDriver.workspaceRoot;
  Map<StandardPathKind, String> get standardPaths =>
      Map<StandardPathKind, String>.unmodifiable(_standardPaths);
  List<String> get pickedPaths => List<String>.unmodifiable(_pickedPaths);
  String? get savedPath => _savedPath;
  int? get pendingRequestId => _pendingRequestId;
  List<WorkspaceFileEntry> get workspaceEntries =>
      List<WorkspaceFileEntry>.unmodifiable(_workspaceEntries);
  String? get selectedFilePath => _selectedFilePath;
  String? get selectedFileContent => _selectedFileContent;
  WorkspaceFileEntry? get selectedEntryStat => _selectedEntryStat;
  String get lastOperation => _lastOperation;
  String? get lastError => _lastError;
  List<String> get validationErrors => List<String>.unmodifiable(_validationErrors);
  int get operationCount => _operationCount;
  List<LoggedFilesystemOp> get operationLog => List<LoggedFilesystemOp>.unmodifiable(_operationLog);

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }

  /// Switches between the real `DartFilesystemHost` driver and the in-memory driver.
  void switchMode(FilesystemDriverMode nextMode) {
    if (_mode == nextMode) return;
    cancelPendingPicker();
    _mode = nextMode;
    if (nextMode == FilesystemDriverMode.nativeDart) {
      if (_nativeDriver == null) {
        _nativeDriver = NativeFilesystemDriver();
        _ownsNativeDriver = true;
      }
      _activeDriver = _nativeDriver!;
    } else {
      if (_inMemoryDriver == null) {
        _inMemoryDriver = InMemoryFilesystemDriver();
        _ownsInMemoryDriver = true;
      }
      _activeDriver = _inMemoryDriver!;
    }
    _selectedFilePath = null;
    _selectedFileContent = null;
    _selectedEntryStat = null;
    _validationErrors = const <String>[];
    _lastError = null;
    _recordSuccess('Switched driver to ${nextMode.label}');
    queryAllStandardPaths();
    refreshWorkspace();
  }

  /// Queries a single [StandardPathKind] (`appDir` / `standardPath`).
  String? queryStandardPath(StandardPathKind kind) {
    _validationErrors = const <String>[];
    try {
      final path = _activeDriver.standardPath(kind);
      _standardPaths[kind] = path;
      _lastError = null;
      _recordSuccess('standardPath(${standardPathKindLabel(kind)}) -> $path');
      _notify();
      return path;
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('standardPath(${standardPathKindLabel(kind)}) failed: $msg');
      _notify();
      return null;
    }
  }

  /// Queries all 6 [StandardPathKind] categories.
  void queryAllStandardPaths() {
    _validationErrors = const <String>[];
    var resolved = 0;
    String? firstErr;
    for (final kind in StandardPathKind.values) {
      try {
        _standardPaths[kind] = _activeDriver.standardPath(kind);
        resolved += 1;
      } on Object catch (err) {
        firstErr ??= '${standardPathKindLabel(kind)}: ${formatFilesystemError(err)}';
      }
    }
    if (firstErr != null) {
      _lastError = firstErr;
      _recordFailure('Resolved $resolved/${StandardPathKind.values.length} paths ($firstErr)');
    } else {
      _lastError = null;
      _recordSuccess('Resolved all $resolved standard paths');
    }
    _notify();
  }

  /// Invokes `pickFiles` with a curated [FilesystemPickerPreset].
  Future<void> pickFiles(FilesystemPickerPreset preset) =>
      pickFilesWithOptions(preset.toOptions(workspaceRoot), label: preset.label);

  /// Invokes `pickFiles` configured for directory selection (`pickDirectories: true`).
  Future<void> pickDirectory() => pickFilesWithOptions(
        FilePickerOptions(
          title: 'Choose Workspace Folder',
          initialDir: workspaceRoot,
          filters: const <FileFilter>[],
          allowMultiple: false,
          pickDirectories: true,
        ),
        label: 'Select Directory',
      );

  /// Validates [options] and invokes `pickFiles` on the active driver.
  Future<void> pickFilesWithOptions(
    FilePickerOptions options, {
    String label = 'Pick Files',
  }) async {
    final errors = <String>[
      ...validatePickerStrings(title: options.title, initialDir: options.initialDir),
      for (final filter in options.filters) ...validateFileFilter(filter),
    ];
    if (errors.isNotEmpty) {
      _validationErrors = errors;
      _lastError = formatFilesystemError(
        DirectException(ModStatus.invalidArg.code, errors.first),
      );
      _recordFailure('$label rejected: ${errors.first}');
      _notify();
      return;
    }

    cancelPendingPicker();
    _validationErrors = const <String>[];
    _lastError = null;
    final reqId = _nextRequestId++;
    _pendingRequestId = reqId;
    _lastOperation = '$label (request #$reqId)...';
    _notify();

    try {
      final paths = await _activeDriver.pickFiles(options, requestId: reqId);
      if (_disposed) return;
      if (_pendingRequestId != null && _pendingRequestId != reqId) return;
      if (_pendingRequestId == reqId) {
        _pendingRequestId = null;
      }
      _pickedPaths = List<String>.of(paths);
      _lastError = null;
      _recordSuccess(
        paths.isEmpty ? '$label: dismissed (0 selected)' : '$label: selected ${paths.length} item(s)',
      );
    } on Object catch (err) {
      if (_disposed) return;
      if (_pendingRequestId != null && _pendingRequestId != reqId) return;
      if (_pendingRequestId == reqId) {
        _pendingRequestId = null;
      }
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('$label failed: $msg');
    }
    _notify();
  }

  /// Validates options and invokes `saveFile` on the active driver.
  Future<void> saveFile({
    String defaultName = 'export.txt',
    List<FileFilter> filters = const <FileFilter>[
      FileFilter(name: 'Text Files', extensions: <String>['txt', 'md']),
    ],
  }) async {
    final opts = SaveFileOptions(
      title: 'Save Showcase File',
      defaultName: defaultName.isEmpty ? null : defaultName,
      initialDir: workspaceRoot,
      filters: filters,
    );
    final errors = <String>[
      ...validatePickerStrings(
        title: opts.title,
        initialDir: opts.initialDir,
        defaultName: opts.defaultName,
      ),
      for (final filter in opts.filters) ...validateFileFilter(filter),
    ];
    if (errors.isNotEmpty) {
      _validationErrors = errors;
      _lastError = formatFilesystemError(
        DirectException(ModStatus.invalidArg.code, errors.first),
      );
      _recordFailure('Save File rejected: ${errors.first}');
      _notify();
      return;
    }

    cancelPendingPicker();
    _validationErrors = const <String>[];
    _lastError = null;
    final reqId = _nextRequestId++;
    _pendingRequestId = reqId;
    _lastOperation = 'Save File (request #$reqId)...';
    _notify();

    try {
      final path = await _activeDriver.saveFile(opts, requestId: reqId);
      if (_disposed) return;
      if (_pendingRequestId != null && _pendingRequestId != reqId) return;
      if (_pendingRequestId == reqId) {
        _pendingRequestId = null;
      }
      _savedPath = path;
      _lastError = null;
      _recordSuccess(path == null ? 'Save File dismissed (no path)' : 'Save File -> $path');
    } on Object catch (err) {
      if (_disposed) return;
      if (_pendingRequestId != null && _pendingRequestId != reqId) return;
      if (_pendingRequestId == reqId) {
        _pendingRequestId = null;
      }
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Save File failed: $msg');
    }
    _notify();
  }

  /// Cancels any active picker request by its `requestId`.
  void cancelPendingPicker() {
    final reqId = _pendingRequestId;
    if (reqId == null) return;
    _pendingRequestId = null;
    _activeDriver.cancelPicker(reqId);
    _recordSuccess('Requested cancel for dialog #$reqId');
    _notify();
  }

  /// Refreshes the isolated sandbox file listing.
  void refreshWorkspace() {
    try {
      _workspaceEntries = _activeDriver.listWorkspace();
      _lastError = null;
    } on Object catch (err) {
      _workspaceEntries = const <WorkspaceFileEntry>[];
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('List workspace failed: $msg');
    }
    _notify();
  }

  /// Validates and atomically writes UTF-8 [content] to [relativePath] inside the sandbox.
  void writeFile(String relativePath, String content) {
    final errors = <String>[
      if (validateWorkspaceRelativePath(relativePath) case final err?) err,
      if (validateWorkspacePayload(content) case final err?) err,
    ];
    if (errors.isNotEmpty) {
      _validationErrors = errors;
      _lastError = formatFilesystemError(
        DirectException(ModStatus.invalidArg.code, errors.first),
      );
      _recordFailure('Write rejected: ${errors.first}');
      _notify();
      return;
    }

    _validationErrors = const <String>[];
    try {
      final bytes = Uint8List.fromList(utf8.encode(content));
      final entry = _activeDriver.writeFileBytes(relativePath, bytes);
      _selectedFilePath = entry.relativePath;
      _selectedFileContent = content;
      _selectedEntryStat = entry;
      _workspaceEntries = _activeDriver.listWorkspace();
      _lastError = null;
      _recordSuccess('Wrote ${entry.relativePath} (${entry.sizeBytes} B)');
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Write failed: $msg');
    }
    _notify();
  }

  /// Creates a subdirectory inside the isolated sandbox.
  void createDirectory(String relativePath) {
    final pathErr = validateWorkspaceRelativePath(relativePath);
    if (pathErr != null) {
      _validationErrors = <String>[pathErr];
      _lastError = formatFilesystemError(DirectException(ModStatus.invalidArg.code, pathErr));
      _recordFailure('Create directory rejected: $pathErr');
      _notify();
      return;
    }

    _validationErrors = const <String>[];
    try {
      final entry = _activeDriver.createDirectory(relativePath);
      _selectedEntryStat = entry;
      _workspaceEntries = _activeDriver.listWorkspace();
      _lastError = null;
      _recordSuccess('Created directory ${entry.relativePath}');
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Create directory failed: $msg');
    }
    _notify();
  }

  /// Reads UTF-8 text from [relativePath] inside the sandbox.
  void readFile(String relativePath) {
    final pathErr = validateWorkspaceRelativePath(relativePath);
    if (pathErr != null) {
      _validationErrors = <String>[pathErr];
      _lastError = formatFilesystemError(DirectException(ModStatus.invalidArg.code, pathErr));
      _recordFailure('Read rejected: $pathErr');
      _notify();
      return;
    }

    _validationErrors = const <String>[];
    try {
      final bytes = _activeDriver.readFileBytes(relativePath);
      final stat = _activeDriver.statEntry(relativePath);
      _selectedFilePath = relativePath;
      _selectedFileContent = utf8.decode(bytes, allowMalformed: true);
      _selectedEntryStat = stat;
      _lastError = null;
      _recordSuccess('Read $relativePath (${stat.sizeBytes} B)');
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Read failed: $msg');
    }
    _notify();
  }

  /// Inspects metadata for [relativePath] inside the sandbox.
  void statEntry(String relativePath) {
    final pathErr = validateWorkspaceRelativePath(relativePath);
    if (pathErr != null) {
      _validationErrors = <String>[pathErr];
      _lastError = formatFilesystemError(DirectException(ModStatus.invalidArg.code, pathErr));
      _recordFailure('Stat rejected: $pathErr');
      _notify();
      return;
    }

    _validationErrors = const <String>[];
    try {
      final stat = _activeDriver.statEntry(relativePath);
      _selectedEntryStat = stat;
      _lastError = null;
      _recordSuccess(
        'Stat $relativePath: ${stat.isDirectory ? 'directory' : 'file'}, ${stat.sizeBytes} B',
      );
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Stat failed: $msg');
    }
    _notify();
  }

  /// Deletes a file or directory inside the sandbox.
  void deleteEntry(String relativePath) {
    final pathErr = validateWorkspaceRelativePath(relativePath);
    if (pathErr != null) {
      _validationErrors = <String>[pathErr];
      _lastError = formatFilesystemError(DirectException(ModStatus.invalidArg.code, pathErr));
      _recordFailure('Delete rejected: $pathErr');
      _notify();
      return;
    }

    _validationErrors = const <String>[];
    try {
      final deleted = _activeDriver.deleteEntry(relativePath);
      if (_selectedFilePath == relativePath) {
        _selectedFilePath = null;
        _selectedFileContent = null;
      }
      if (_selectedEntryStat?.relativePath == relativePath) {
        _selectedEntryStat = null;
      }
      _workspaceEntries = _activeDriver.listWorkspace();
      _lastError = null;
      _recordSuccess(deleted ? 'Deleted $relativePath' : 'Entry already absent: $relativePath');
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Delete failed: $msg');
    }
    _notify();
  }

  /// Resets the isolated sandbox back to its sample files.
  void resetSandbox() {
    _validationErrors = const <String>[];
    try {
      _activeDriver.resetSandbox();
      _selectedFilePath = null;
      _selectedFileContent = null;
      _selectedEntryStat = null;
      _workspaceEntries = _activeDriver.listWorkspace();
      _lastError = null;
      _recordSuccess('Reset sandbox workspace');
    } on Object catch (err) {
      final msg = formatFilesystemError(err);
      _lastError = msg;
      _recordFailure('Reset sandbox failed: $msg');
    }
    _notify();
  }

  /// Runs a structured policy validation probe.
  Future<void> runValidationProbe(FilesystemValidationProbe probe) async {
    switch (probe) {
      case FilesystemValidationProbe.nulBytePath:
        writeFile('bad\u0000path.txt', 'probe');
      case FilesystemValidationProbe.pathTraversal:
        writeFile('../escape.txt', 'probe');
      case FilesystemValidationProbe.emptyPath:
        writeFile('', 'probe');
      case FilesystemValidationProbe.invalidExtensionFilter:
        await pickFilesWithOptions(
          FilePickerOptions(
            title: 'Invalid Filter Probe',
            initialDir: workspaceRoot,
            filters: const <FileFilter>[
              FileFilter(name: 'Broken', extensions: <String>['bad/ext', 'a;b', 'a?b']),
            ],
            allowMultiple: false,
            pickDirectories: false,
          ),
          label: 'Invalid Filter Probe',
        );
      case FilesystemValidationProbe.oversizedPayload:
        writeFile('oversized.txt', 'A' * (kSandboxMaxWriteBytes + 1));
    }
  }

  /// Clears all entries in [operationLog].
  void clearLog() {
    _operationLog.clear();
    _notify();
  }

  void _recordSuccess(String summary) {
    _lastOperation = summary;
    _operationCount += 1;
    _appendLog(summary, isError: false);
  }

  void _recordFailure(String summary) {
    _lastOperation = summary;
    _operationCount += 1;
    _appendLog(summary, isError: true);
  }

  void _appendLog(String summary, {required bool isError}) {
    _operationLog.insert(
      0,
      LoggedFilesystemOp(sequence: _nextLogSeq++, summary: summary, isError: isError),
    );
    if (_operationLog.length > 40) {
      _operationLog.removeRange(40, _operationLog.length);
    }
  }

  @override
  void dispose() {
    _disposed = true;
    final reqId = _pendingRequestId;
    if (reqId != null) {
      _pendingRequestId = null;
      _activeDriver.cancelPicker(reqId);
    }
    if (_ownsNativeDriver) {
      _nativeDriver?.dispose();
    }
    if (_ownsInMemoryDriver) {
      _inMemoryDriver?.dispose();
    }
    super.dispose();
  }
}
