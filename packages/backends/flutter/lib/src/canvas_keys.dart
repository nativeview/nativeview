/// Maps Flutter [KeyEvent]s and [HardwareKeyboard] modifiers to W3C `key`, `code`, and
/// `nvEventFlagMod*` bitmasks for `RuntimeEvent.key`.
library;

import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';

final Map<LogicalKeyboardKey, String> _specialKeys = <LogicalKeyboardKey, String>{
  LogicalKeyboardKey.enter: 'Enter',
  LogicalKeyboardKey.numpadEnter: 'Enter',
  LogicalKeyboardKey.tab: 'Tab',
  LogicalKeyboardKey.escape: 'Escape',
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
  LogicalKeyboardKey.goBack: 'GoBack',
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

final Map<PhysicalKeyboardKey, String> _specialCodes = <PhysicalKeyboardKey, String>{
  PhysicalKeyboardKey.enter: 'Enter',
  PhysicalKeyboardKey.numpadEnter: 'NumpadEnter',
  PhysicalKeyboardKey.tab: 'Tab',
  PhysicalKeyboardKey.escape: 'Escape',
  PhysicalKeyboardKey.backspace: 'Backspace',
  PhysicalKeyboardKey.delete: 'Delete',
  PhysicalKeyboardKey.space: 'Space',
  PhysicalKeyboardKey.arrowUp: 'ArrowUp',
  PhysicalKeyboardKey.arrowDown: 'ArrowDown',
  PhysicalKeyboardKey.arrowLeft: 'ArrowLeft',
  PhysicalKeyboardKey.arrowRight: 'ArrowRight',
  PhysicalKeyboardKey.home: 'Home',
  PhysicalKeyboardKey.end: 'End',
  PhysicalKeyboardKey.pageUp: 'PageUp',
  PhysicalKeyboardKey.pageDown: 'PageDown',
  PhysicalKeyboardKey.insert: 'Insert',
  PhysicalKeyboardKey.shiftLeft: 'ShiftLeft',
  PhysicalKeyboardKey.shiftRight: 'ShiftRight',
  PhysicalKeyboardKey.controlLeft: 'ControlLeft',
  PhysicalKeyboardKey.controlRight: 'ControlRight',
  PhysicalKeyboardKey.altLeft: 'AltLeft',
  PhysicalKeyboardKey.altRight: 'AltRight',
  PhysicalKeyboardKey.metaLeft: 'MetaLeft',
  PhysicalKeyboardKey.metaRight: 'MetaRight',
};

String _w3cCode(PhysicalKeyboardKey physical) {
  if (_specialCodes[physical] case final c?) return c;
  final usage = physical.usbHidUsage;
  if (usage >= 0x00070004 && usage <= 0x0007001D) {
    return 'Key${String.fromCharCode(0x41 + (usage - 0x00070004))}';
  }
  if (usage >= 0x0007001E && usage <= 0x00070026) {
    return 'Digit${usage - 0x0007001D}';
  }
  if (usage == 0x00070027) return 'Digit0';
  if (usage >= 0x0007003A && usage <= 0x00070045) {
    return 'F${usage - 0x00070039}';
  }
  return physical.debugName ?? '';
}

/// Translates [event] to W3C `(key, code, modifiers)` for `RuntimeEvent.key`, or `null` if unmapped.
({String key, String code, int modifiers})? nvKeyFromFlutterEvent(KeyEvent event) {
  final kb = HardwareKeyboard.instance;
  final mods = (kb.isMetaPressed ? nvEventFlagModMeta : 0) |
      (kb.isControlPressed ? nvEventFlagModCtrl : 0) |
      (kb.isShiftPressed ? nvEventFlagModShift : 0) |
      (kb.isAltPressed ? nvEventFlagModAlt : 0) |
      (event is KeyRepeatEvent ? nvEventFlagModRepeat : 0);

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
