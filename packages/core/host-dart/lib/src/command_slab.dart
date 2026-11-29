/// The frame's per-node table commands (`NveSceneView::commands` + payload bytes), validated once.
library;

import 'dart:typed_data';

import 'key64.dart';
import 'scene_reader.dart' show SceneErrorKind, SceneException;

/// `u32` words per `NveTableCommand` (24 bytes).
const int tableCommandWords = 6;

/// Decoded `NveTableCommand` descriptor.
final class TableCommand {
  const TableCommand({
    required this.tableKey,
    required this.node,
    required this.op,
    required this.payloadOff,
    required this.payloadLen,
  });

  final Key64 tableKey;
  final int node;
  final int op;
  final int payloadOff;
  final int payloadLen;
}

final class CommandSlab {
  /// Throws [SceneException] when [commands] holds a partial record or a payload range leaves
  /// [bytes].
  CommandSlab(this._commands, this.bytes) {
    if (_commands.length % tableCommandWords != 0) {
      throw SceneException(
          SceneErrorKind.missingSlab, 'commands has ${_commands.length} words, not a multiple of $tableCommandWords');
    }
    for (var i = 0; i < count; i++) {
      final b = i * tableCommandWords;
      final off = _commands[b + 4];
      final len = _commands[b + 5];
      if (off > bytes.length || len > bytes.length - off) {
        throw SceneException(SceneErrorKind.invalidCommand, 'command $i payload [$off, +$len) outside ${bytes.length}');
      }
    }
  }

  final Uint32List _commands;

  /// Every command's payload bytes.
  final Uint8List bytes;

  int get count => _commands.length ~/ tableCommandWords;

  TableCommand at(int index) {
    final b = _at(index);
    return TableCommand(
      tableKey: Key64(_commands[b], _commands[b + 1]),
      node: _commands[b + 2],
      op: _commands[b + 3],
      payloadOff: _commands[b + 4],
      payloadLen: _commands[b + 5],
    );
  }

  /// Zero-copy view of command [index]'s payload.
  Uint8List payload(int index) {
    final b = _at(index);
    final off = _commands[b + 4];
    return Uint8List.sublistView(bytes, off, off + _commands[b + 5]);
  }

  int _at(int index) {
    if (index < 0 || index >= count) throw RangeError('command $index outside $count');
    return index * tableCommandWords;
  }
}
