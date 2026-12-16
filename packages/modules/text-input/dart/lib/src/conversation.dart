/// Pure-Dart wire decoder and canonical encoder for `nv.res.conversation_context` flat resources
/// (VM + `dart2js` safe, zero `dart:ffi` / `dart:io`).
library;

import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart'
    show Key64, Xxh64Hasher, read32LE, write32LE;

import 'nv_text_input_conversation_policy.generated.dart';
import 'nv_text_input_tables.generated.dart';

/// Flag bit 0: messaging thread is marked as junk/spam.
const int nvTextInputConversationFlagIsJunk =
    NvTextInputConversationPolicy.textInputConversationFlagIsJunk;

/// Flag bit 1: mail response uses a custom signature.
const int nvTextInputConversationFlagResponseHasCustomSignature =
    NvTextInputConversationPolicy.textInputConversationFlagResponseHasCustomSignature;

/// Bitmask of all valid conversation flags.
const int nvKnownTextInputConversationFlagsMask =
    nvTextInputConversationFlagIsJunk | nvTextInputConversationFlagResponseHasCustomSignature;

/// Conversation transport kind (`message` vs `mail`).
enum NvConversationKind {
  message(NvTextInputConversationPolicy.textInputConversationKindMessage),
  mail(NvTextInputConversationPolicy.textInputConversationKindMail);

  const NvConversationKind(this.wireValue);
  final int wireValue;

  static NvConversationKind? fromWire(int raw) {
    for (final v in values) {
      if (v.wireValue == raw) return v;
    }
    return null;
  }
}

/// One participant `(id, displayName)` from `nv.res.conversation_context`.
final class NvConversationParticipant {
  const NvConversationParticipant({required this.id, required this.displayName});

  final String id;
  final String displayName;

  @override
  bool operator ==(Object other) =>
      other is NvConversationParticipant && id == other.id && displayName == other.displayName;

  @override
  int get hashCode => Object.hash(id, displayName);
}

/// One chronological message or mail entry from `nv.res.conversation_context`.
final class NvConversationEntry {
  const NvConversationEntry({
    required this.entryId,
    required this.senderId,
    required this.text,
    this.sentAtUnixMsLo = 0,
    this.sentAtUnixMsHi = 0,
    this.replyThreadId,
    this.primaryRecipientIds = const <String>[],
  });

  final String entryId;
  final String senderId;
  final String text;
  /// Low 32 bits of signed 64-bit `sent_at_unix_ms` (split for `dart2js` exactness).
  final int sentAtUnixMsLo;
  /// High 32 bits of signed 64-bit `sent_at_unix_ms` (split for `dart2js` exactness).
  final int sentAtUnixMsHi;
  final String? replyThreadId;
  final List<String> primaryRecipientIds;

  @override
  bool operator ==(Object other) {
    if (identical(this, other)) return true;
    if (other is! NvConversationEntry) return false;
    if (entryId != other.entryId ||
        senderId != other.senderId ||
        text != other.text ||
        sentAtUnixMsLo != other.sentAtUnixMsLo ||
        sentAtUnixMsHi != other.sentAtUnixMsHi ||
        replyThreadId != other.replyThreadId ||
        primaryRecipientIds.length != other.primaryRecipientIds.length) {
      return false;
    }
    for (var i = 0; i < primaryRecipientIds.length; i++) {
      if (primaryRecipientIds[i] != other.primaryRecipientIds[i]) return false;
    }
    return true;
  }

  @override
  int get hashCode => Object.hash(
        entryId,
        senderId,
        text,
        sentAtUnixMsLo,
        sentAtUnixMsHi,
        replyThreadId,
        Object.hashAll(primaryRecipientIds),
      );
}

/// Decoded, validated `nv.res.conversation_context` flat resource plus its 64-bit `XXH64`
/// [contentHash].
final class NvConversationContext {
  const NvConversationContext({
    this.contentHash = const Key64(0, 0),
    this.kind = NvConversationKind.message,
    this.flags = 0,
    required this.threadId,
    this.responseSubject = '',
    this.selfIdentifiers = const <String>[],
    this.primaryRecipientIdentifiers = const <String>[],
    this.secondaryRecipientIdentifiers = const <String>[],
    this.participants = const <NvConversationParticipant>[],
    this.entries = const <NvConversationEntry>[],
  });

  final Key64 contentHash;
  final NvConversationKind kind;
  final int flags;
  final String threadId;
  final String responseSubject;
  final List<String> selfIdentifiers;
  final List<String> primaryRecipientIdentifiers;
  final List<String> secondaryRecipientIdentifiers;
  final List<NvConversationParticipant> participants;
  final List<NvConversationEntry> entries;

  bool get isJunk => (flags & nvTextInputConversationFlagIsJunk) != 0;
  bool get responseHasCustomSignature =>
      (flags & nvTextInputConversationFlagResponseHasCustomSignature) != 0;
}

/// Resolves and decodes [bytes], strictly returning `null` whenever [secure] is `true` so
/// password fields never expose conversation context to OS keyboards or AI.
NvConversationContext? resolveConversationContext(Uint8List? bytes, {required bool secure}) {
  if (secure || bytes == null || bytes.isEmpty) return null;
  return decodeConversationContext(bytes);
}

/// Validates and decodes raw little-endian `nv.res.conversation_context` wire bytes, or returns
/// `null` when malformed, out-of-bounds, invalid UTF-8, or failing `XXH64` verification.
NvConversationContext? decodeConversationContext(Uint8List bytes) {
  const headerWords = NvTextInputConversationPolicy.textInputConversationHeaderWords;
  const hashStartWord = NvTextInputConversationPolicy.textInputConversationHashStartWord;
  if (bytes.length < headerWords * 4 || (bytes.length & 3) != 0) return null;
  final totalWords = bytes.length >>> 2;
  if (totalWords > NvTextInputConversationPolicy.maxTextInputConversationWords) return null;

  final hashLo = read32LE(bytes, 0);
  final hashHi = read32LE(bytes, 4);
  final storedHash = Key64(hashLo, hashHi);
  final kind = NvConversationKind.fromWire(read32LE(bytes, 8));
  if (kind == null) return null;
  final flags = read32LE(bytes, 12);
  if ((flags & ~nvKnownTextInputConversationFlagsMask) != 0) return null;

  final selfCount = read32LE(bytes, 16);
  final primaryCount = read32LE(bytes, 20);
  final secondaryCount = read32LE(bytes, 24);
  final participantCount = read32LE(bytes, 28);
  final entryCount = read32LE(bytes, 32);
  if (selfCount > NvTextInputConversationPolicy.maxTextInputConversationIds ||
      primaryCount > NvTextInputConversationPolicy.maxTextInputConversationIds ||
      secondaryCount > NvTextInputConversationPolicy.maxTextInputConversationIds ||
      participantCount > NvTextInputConversationPolicy.maxTextInputConversationParticipants ||
      entryCount > NvTextInputConversationPolicy.maxTextInputConversationEntries) {
    return null;
  }

  final hasher = Xxh64Hasher(TextInputTable.conversationContextResourceKind);
  hasher.update(bytes, hashStartWord * 4, bytes.length - hashStartWord * 4);
  if (hasher.digest() != storedHash) return null;

  var pos = headerWords;
  String? readStr(int maxBytes) {
    if (pos >= totalWords) return null;
    final byteLen = read32LE(bytes, pos * 4);
    if (byteLen > maxBytes) return null;
    final paddedWords = (byteLen + 3) >>> 2;
    if (1 + paddedWords > totalWords - pos) return null;
    final dataOff = (pos + 1) * 4;
    final paddedBytes = paddedWords * 4;
    for (var pad = byteLen; pad < paddedBytes; pad++) {
      if (bytes[dataOff + pad] != 0) return null;
    }
    try {
      final s = utf8.decode(Uint8List.sublistView(bytes, dataOff, dataOff + byteLen),
          allowMalformed: false);
      pos += 1 + paddedWords;
      return s;
    } on FormatException {
      return null;
    }
  }

  const maxId = NvTextInputConversationPolicy.maxTextInputConversationIdBytes;
  const maxText = NvTextInputConversationPolicy.maxTextInputConversationTextBytes;

  final threadId = readStr(maxId);
  final responseSubject = readStr(maxText);
  if (threadId == null || responseSubject == null) return null;

  List<String>? readStrList(int count) {
    final out = <String>[];
    for (var i = 0; i < count; i++) {
      final s = readStr(maxId);
      if (s == null) return null;
      out.add(s);
    }
    return List<String>.unmodifiable(out);
  }

  final selfIds = readStrList(selfCount);
  final primaryIds = readStrList(primaryCount);
  final secondaryIds = readStrList(secondaryCount);
  if (selfIds == null || primaryIds == null || secondaryIds == null) return null;

  final participants = <NvConversationParticipant>[];
  for (var i = 0; i < participantCount; i++) {
    final id = readStr(maxId);
    final name = readStr(maxId);
    if (id == null || name == null) return null;
    participants.add(NvConversationParticipant(id: id, displayName: name));
  }

  final entries = <NvConversationEntry>[];
  for (var i = 0; i < entryCount; i++) {
    if (3 > totalWords - pos) return null;
    final tsLo = read32LE(bytes, pos * 4);
    final tsHi = read32LE(bytes, (pos + 1) * 4);
    final rc = read32LE(bytes, (pos + 2) * 4);
    if (rc > NvTextInputConversationPolicy.maxTextInputConversationIds) return null;
    pos += 3;
    final entryId = readStr(maxId);
    final senderId = readStr(maxId);
    final text = readStr(maxText);
    final replyRaw = readStr(maxId);
    if (entryId == null || senderId == null || text == null || replyRaw == null) return null;
    final recips = readStrList(rc);
    if (recips == null) return null;
    entries.add(NvConversationEntry(
      entryId: entryId,
      senderId: senderId,
      text: text,
      sentAtUnixMsLo: tsLo,
      sentAtUnixMsHi: tsHi,
      replyThreadId: replyRaw.isEmpty ? null : replyRaw,
      primaryRecipientIds: recips,
    ));
  }

  if (pos != totalWords) return null;
  return NvConversationContext(
    contentHash: storedHash,
    kind: kind,
    flags: flags,
    threadId: threadId,
    responseSubject: responseSubject,
    selfIdentifiers: selfIds,
    primaryRecipientIdentifiers: primaryIds,
    secondaryRecipientIdentifiers: secondaryIds,
    participants: List<NvConversationParticipant>.unmodifiable(participants),
    entries: List<NvConversationEntry>.unmodifiable(entries),
  );
}

/// Encodes [ctx] into canonical little-endian `nv.res.conversation_context` wire bytes, or returns
/// `null` if any policy limit is exceeded.
Uint8List? encodeConversationContext(NvConversationContext ctx) {
  const hashStartWord = NvTextInputConversationPolicy.textInputConversationHashStartWord;
  if ((ctx.flags & ~nvKnownTextInputConversationFlagsMask) != 0 ||
      ctx.selfIdentifiers.length > NvTextInputConversationPolicy.maxTextInputConversationIds ||
      ctx.primaryRecipientIdentifiers.length >
          NvTextInputConversationPolicy.maxTextInputConversationIds ||
      ctx.secondaryRecipientIdentifiers.length >
          NvTextInputConversationPolicy.maxTextInputConversationIds ||
      ctx.participants.length > NvTextInputConversationPolicy.maxTextInputConversationParticipants ||
      ctx.entries.length > NvTextInputConversationPolicy.maxTextInputConversationEntries) {
    return null;
  }

  final words = <int>[
    0,
    0,
    ctx.kind.wireValue,
    ctx.flags,
    ctx.selfIdentifiers.length,
    ctx.primaryRecipientIdentifiers.length,
    ctx.secondaryRecipientIdentifiers.length,
    ctx.participants.length,
    ctx.entries.length,
  ];

  bool appendStr(String text, int maxBytes) {
    final encoded = utf8.encode(text);
    if (encoded.length > maxBytes) return false;
    words.add(encoded.length);
    final paddedWords = (encoded.length + 3) >>> 2;
    for (var w = 0; w < paddedWords; w++) {
      final i = w * 4;
      final b0 = i < encoded.length ? encoded[i] : 0;
      final b1 = (i + 1) < encoded.length ? encoded[i + 1] : 0;
      final b2 = (i + 2) < encoded.length ? encoded[i + 2] : 0;
      final b3 = (i + 3) < encoded.length ? encoded[i + 3] : 0;
      words.add((b0 | (b1 << 8) | (b2 << 16) | (b3 << 24)) & 0xFFFFFFFF);
    }
    return true;
  }

  const maxId = NvTextInputConversationPolicy.maxTextInputConversationIdBytes;
  const maxText = NvTextInputConversationPolicy.maxTextInputConversationTextBytes;
  if (!appendStr(ctx.threadId, maxId) || !appendStr(ctx.responseSubject, maxText)) return null;
  for (final s in ctx.selfIdentifiers) {
    if (!appendStr(s, maxId)) return null;
  }
  for (final s in ctx.primaryRecipientIdentifiers) {
    if (!appendStr(s, maxId)) return null;
  }
  for (final s in ctx.secondaryRecipientIdentifiers) {
    if (!appendStr(s, maxId)) return null;
  }
  for (final p in ctx.participants) {
    if (!appendStr(p.id, maxId) || !appendStr(p.displayName, maxId)) return null;
  }
  for (final e in ctx.entries) {
    if (e.primaryRecipientIds.length > NvTextInputConversationPolicy.maxTextInputConversationIds) {
      return null;
    }
    words.add(e.sentAtUnixMsLo & 0xFFFFFFFF);
    words.add(e.sentAtUnixMsHi & 0xFFFFFFFF);
    words.add(e.primaryRecipientIds.length);
    if (!appendStr(e.entryId, maxId) ||
        !appendStr(e.senderId, maxId) ||
        !appendStr(e.text, maxText) ||
        !appendStr(e.replyThreadId ?? '', maxId)) {
      return null;
    }
    for (final r in e.primaryRecipientIds) {
      if (!appendStr(r, maxId)) return null;
    }
    if (words.length > NvTextInputConversationPolicy.maxTextInputConversationWords) return null;
  }
  if (words.length > NvTextInputConversationPolicy.maxTextInputConversationWords) return null;

  final bytes = Uint8List(words.length * 4);
  for (var i = 0; i < words.length; i++) {
    write32LE(bytes, i * 4, words[i]);
  }
  final hasher = Xxh64Hasher(TextInputTable.conversationContextResourceKind);
  hasher.update(bytes, hashStartWord * 4, bytes.length - hashStartWord * 4);
  final digest = hasher.digest();
  write32LE(bytes, 0, digest.lo);
  write32LE(bytes, 4, digest.hi);
  return bytes;
}
