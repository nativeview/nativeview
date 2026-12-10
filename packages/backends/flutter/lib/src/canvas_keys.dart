/// Maps Flutter [KeyEvent]s and [HardwareKeyboard] modifiers to W3C `key`, `code`, and
/// `nvEventFlagMod*` bitmasks for `RuntimeEvent.key`.
library;

import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';

final Map<LogicalKeyboardKey, String> _specialKeys = <LogicalKeyboardKey, String>{
  LogicalKeyboardKey.enter: 'Enter',
  LogicalKeyboardKey.numpadEnter: 'Enter',
  LogicalKeyboardKey.tab: 'Tab',
  LogicalKeyboardKey.escape: closeKeyEscape,
  LogicalKeyboardKey.backspace: 'Backspace',
  LogicalKeyboardKey.delete: 'Delete',
  LogicalKeyboardKey.space: ' ',
  LogicalKeyboardKey.arrowUp: 'ArrowUp',
  LogicalKeyboardKey.arrowDown: 'ArrowDown',
  LogicalKeyboardKey.arrowLeft: 'ArrowLeft',
  LogicalKeyboardKey.arrowRight: 'ArrowRight',
  LogicalKeyboardKey.home: 'Home',
  LogicalKeyboardKey.end: 'End',
  LogicalKeyboardKey.pageUp: 'PageUp',
  LogicalKeyboardKey.pageDown: 'PageDown',
  LogicalKeyboardKey.insert: 'Insert',
  LogicalKeyboardKey.capsLock: 'CapsLock',
  LogicalKeyboardKey.shiftLeft: 'Shift',
  LogicalKeyboardKey.shiftRight: 'Shift',
  LogicalKeyboardKey.controlLeft: 'Control',
  LogicalKeyboardKey.controlRight: 'Control',
  LogicalKeyboardKey.altLeft: 'Alt',
  LogicalKeyboardKey.altRight: 'Alt',
  LogicalKeyboardKey.metaLeft: 'Meta',
  LogicalKeyboardKey.metaRight: 'Meta',
  LogicalKeyboardKey.goBack: closeKeyGoBack,
  LogicalKeyboardKey.f1: 'F1',
  LogicalKeyboardKey.f2: 'F2',
  LogicalKeyboardKey.f3: 'F3',
  LogicalKeyboardKey.f4: 'F4',
  LogicalKeyboardKey.f5: 'F5',
  LogicalKeyboardKey.f6: 'F6',
  LogicalKeyboardKey.f7: 'F7',
  LogicalKeyboardKey.f8: 'F8',
  LogicalKeyboardKey.f9: 'F9',
  LogicalKeyboardKey.f10: 'F10',
  LogicalKeyboardKey.f11: 'F11',
  LogicalKeyboardKey.f12: 'F12',
};

const Map<int, String> _hidCodes = <int, String>{
  0x00070027: 'Digit0', 0x00070028: 'Enter', 0x00070029: closeKeyEscape, 0x0007002A: 'Backspace',
  0x0007002B: 'Tab', 0x0007002C: 'Space', 0x0007002D: 'Minus', 0x0007002E: 'Equal',
  0x0007002F: 'BracketLeft', 0x00070030: 'BracketRight', 0x00070031: 'Backslash', 0x00070032: 'Backslash',
  0x00070033: 'Semicolon', 0x00070034: 'Quote', 0x00070035: 'Backquote', 0x00070036: 'Comma',
  0x00070037: 'Period', 0x00070038: 'Slash', 0x00070039: 'CapsLock', 0x00070046: 'PrintScreen',
  0x00070047: 'ScrollLock', 0x00070048: 'Pause', 0x00070049: 'Insert', 0x0007004A: 'Home',
  0x0007004B: 'PageUp', 0x0007004C: 'Delete', 0x0007004D: 'End', 0x0007004E: 'PageDown',
  0x0007004F: 'ArrowRight', 0x00070050: 'ArrowLeft', 0x00070051: 'ArrowDown', 0x00070052: 'ArrowUp',
  0x00070053: 'NumLock', 0x00070054: 'NumpadDivide', 0x00070055: 'NumpadMultiply',
  0x00070056: 'NumpadSubtract', 0x00070057: 'NumpadAdd', 0x00070058: 'NumpadEnter',
  0x00070062: 'Numpad0', 0x00070063: 'NumpadDecimal', 0x00070064: 'IntlBackslash',
  0x00070065: 'ContextMenu', 0x00070067: 'NumpadEqual', 0x00070085: 'NumpadComma',
  0x000700E0: 'ControlLeft', 0x000700E1: 'ShiftLeft', 0x000700E2: 'AltLeft', 0x000700E3: 'MetaLeft',
  0x000700E4: 'ControlRight', 0x000700E5: 'ShiftRight', 0x000700E6: 'AltRight', 0x000700E7: 'MetaRight',
  0x000C0224: 'BrowserBack',
};

String _w3cCode(PhysicalKeyboardKey physical) {
  final u = physical.usbHidUsage;
  if (_hidCodes[u] case final c?) return c;
  if (u >= 0x00070004 && u <= 0x0007001D) return 'Key${String.fromCharCode(0x41 + (u - 0x00070004))}';
  if (u >= 0x0007001E && u <= 0x00070026) return 'Digit${u - 0x0007001D}';
  if (u >= 0x0007003A && u <= 0x00070045) return 'F${u - 0x00070039}';
  if (u >= 0x00070059 && u <= 0x00070061) return 'Numpad${u - 0x00070058}';
  if (u >= 0x00070068 && u <= 0x00070073) return 'F${13 + (u - 0x00070068)}';
  return '';
}

/// `nvEventFlagMod*` bits of the modifier keys [HardwareKeyboard] holds down.
int nvHardwareModifiers() {
  final kb = HardwareKeyboard.instance;
  return (kb.isMetaPressed ? nvEventFlagModMeta : 0) |
      (kb.isControlPressed ? nvEventFlagModCtrl : 0) |
      (kb.isShiftPressed ? nvEventFlagModShift : 0) |
      (kb.isAltPressed ? nvEventFlagModAlt : 0);
}

/// Translates [event] to W3C `(key, code, modifiers)` for `RuntimeEvent.key`, or `null` if unmapped.
({String key, String code, int modifiers})? nvKeyFromFlutterEvent(KeyEvent event) {
  final kb = HardwareKeyboard.instance;
  final mods = nvHardwareModifiers() | (event is KeyRepeatEvent ? nvEventFlagModRepeat : 0);

  String key;
  final logical = event.logicalKey;
  if (_specialKeys[logical] case final special?) {
    key = special;
  } else {
    final ch = event.character;
    if (ch != null && ch.isNotEmpty && ch.codeUnitAt(0) >= 0x20 && ch.codeUnitAt(0) != 0x7F) {
      key = ch;
    } else if (logical.keyLabel.isNotEmpty) {
      final lbl = logical.keyLabel;
      key = (lbl.length == 1 && !kb.isShiftPressed) ? lbl.toLowerCase() : lbl;
    } else {
      return null;
    }
  }
  return (key: key, code: _w3cCode(event.physicalKey), modifiers: mods);
}
