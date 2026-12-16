package io.github.nativeview.modules.textinput;

import android.annotation.TargetApi;
import android.app.Person;
import android.content.Context;
import android.os.Build;
import android.view.textclassifier.ConversationActions;
import android.view.textclassifier.TextClassificationManager;
import android.view.textclassifier.TextClassifier;

import io.github.nativeview.host.Key64;
import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.textinput.generated.NvTextInputConversationPolicy;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput;

import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CharsetDecoder;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.time.ZoneOffset;
import java.time.ZonedDateTime;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Objects;
import java.util.Set;

/**
 * Immutable wire decoder, canonical encoder, and Android API 29+ {@link ConversationActions}
 * bridge for {@code nv.res.conversation_context} flat resources, shared by Android Views and
 * Jetpack Compose.
 */
public final class NvConversationContext {
    /** Resource kind key for {@code nv.res.conversation_context}. */
    public static final Key64 KIND = TextInput.CONVERSATION_CONTEXT_RESOURCE_KIND;
    public static final int HEADER_WORDS = NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_HEADER_WORDS;
    public static final int HASH_START_WORD = NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_HASH_START_WORD;
    public static final int KIND_MESSAGE = NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_KIND_MESSAGE;
    public static final int KIND_MAIL = NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_KIND_MAIL;
    public static final int FLAG_IS_JUNK = NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_FLAG_IS_JUNK;
    public static final int FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE =
            NvTextInputConversationPolicy.TEXT_INPUT_CONVERSATION_FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE;
    public static final int KNOWN_FLAGS_MASK = FLAG_IS_JUNK | FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE;
    public static final int MAX_IDS = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_IDS;
    public static final int MAX_PARTICIPANTS = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_PARTICIPANTS;
    public static final int MAX_ENTRIES = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_ENTRIES;
    public static final int MAX_ID_BYTES = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_ID_BYTES;
    public static final int MAX_TEXT_BYTES = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_TEXT_BYTES;
    public static final int MAX_WORDS = NvTextInputConversationPolicy.MAX_TEXT_INPUT_CONVERSATION_WORDS;

    /** One participant {@code (id, displayName)} in a conversation. */
    public static final class Participant {
        public final String id;
        public final String displayName;

        public Participant(String id, String displayName) {
            this.id = Objects.requireNonNull(id, "id");
            this.displayName = Objects.requireNonNull(displayName, "displayName");
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Participant)) return false;
            Participant that = (Participant) o;
            return id.equals(that.id) && displayName.equals(that.displayName);
        }

        @Override
        public int hashCode() {
            return Objects.hash(id, displayName);
        }
    }

    /** One chronological message or mail entry in a conversation. */
    public static final class Entry {
        public final String entryId;
        public final String senderId;
        public final String text;
        public final long sentAtUnixMs;
        public final String replyThreadId;
        public final List<String> primaryRecipientIds;

        public Entry(
                String entryId,
                String senderId,
                String text,
                long sentAtUnixMs,
                String replyThreadId,
                List<String> primaryRecipientIds) {
            this.entryId = Objects.requireNonNull(entryId, "entryId");
            this.senderId = Objects.requireNonNull(senderId, "senderId");
            this.text = Objects.requireNonNull(text, "text");
            this.sentAtUnixMs = sentAtUnixMs;
            this.replyThreadId = (replyThreadId == null || replyThreadId.isEmpty()) ? null : replyThreadId;
            this.primaryRecipientIds = Collections.unmodifiableList(new ArrayList<>(primaryRecipientIds));
        }

        @Override
        public boolean equals(Object o) {
            if (this == o) return true;
            if (!(o instanceof Entry)) return false;
            Entry that = (Entry) o;
            return sentAtUnixMs == that.sentAtUnixMs
                    && entryId.equals(that.entryId)
                    && senderId.equals(that.senderId)
                    && text.equals(that.text)
                    && Objects.equals(replyThreadId, that.replyThreadId)
                    && primaryRecipientIds.equals(that.primaryRecipientIds);
        }

        @Override
        public int hashCode() {
            return Objects.hash(entryId, senderId, text, sentAtUnixMs, replyThreadId, primaryRecipientIds);
        }
    }

    public final long contentHash;
    public final int kind;
    public final int flags;
    public final String threadId;
    public final String responseSubject;
    public final List<String> selfIdentifiers;
    public final List<String> primaryRecipientIdentifiers;
    public final List<String> secondaryRecipientIdentifiers;
    public final List<Participant> participants;
    public final List<Entry> entries;

    public NvConversationContext(
            long contentHash,
            int kind,
            int flags,
            String threadId,
            String responseSubject,
            List<String> selfIdentifiers,
            List<String> primaryRecipientIdentifiers,
            List<String> secondaryRecipientIdentifiers,
            List<Participant> participants,
            List<Entry> entries) {
        this.contentHash = contentHash;
        this.kind = kind;
        this.flags = flags;
        this.threadId = Objects.requireNonNull(threadId, "threadId");
        this.responseSubject = Objects.requireNonNull(responseSubject, "responseSubject");
        this.selfIdentifiers = Collections.unmodifiableList(new ArrayList<>(selfIdentifiers));
        this.primaryRecipientIdentifiers = Collections.unmodifiableList(new ArrayList<>(primaryRecipientIdentifiers));
        this.secondaryRecipientIdentifiers =
                Collections.unmodifiableList(new ArrayList<>(secondaryRecipientIdentifiers));
        this.participants = Collections.unmodifiableList(new ArrayList<>(participants));
        this.entries = Collections.unmodifiableList(new ArrayList<>(entries));
    }

    public boolean isJunk() {
        return (flags & FLAG_IS_JUNK) != 0;
    }

    public boolean responseHasCustomSignature() {
        return (flags & FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE) != 0;
    }

    @Override
    public boolean equals(Object o) {
        if (this == o) return true;
        if (!(o instanceof NvConversationContext)) return false;
        NvConversationContext that = (NvConversationContext) o;
        return contentHash == that.contentHash
                && kind == that.kind
                && flags == that.flags
                && threadId.equals(that.threadId)
                && responseSubject.equals(that.responseSubject)
                && selfIdentifiers.equals(that.selfIdentifiers)
                && primaryRecipientIdentifiers.equals(that.primaryRecipientIdentifiers)
                && secondaryRecipientIdentifiers.equals(that.secondaryRecipientIdentifiers)
                && participants.equals(that.participants)
                && entries.equals(that.entries);
    }

    @Override
    public int hashCode() {
        return Objects.hash(
                contentHash,
                kind,
                flags,
                threadId,
                responseSubject,
                selfIdentifiers,
                primaryRecipientIdentifiers,
                secondaryRecipientIdentifiers,
                participants,
                entries);
    }

    /**
     * Resolves and decodes {@code bytes}, returning {@code null} whenever {@code secure} is
     * {@code true} so password fields never leak conversation context to Android keyboards or AI.
     */
    public static NvConversationContext resolve(byte[] bytes, boolean secure) {
        if (secure || bytes == null || bytes.length == 0) return null;
        return decode(bytes);
    }

    /** Validates and decodes raw little-endian {@code nv.res.conversation_context} bytes. */
    public static NvConversationContext decode(byte[] bytes) {
        if (bytes == null || bytes.length < HEADER_WORDS * 4 || (bytes.length & 3) != 0) return null;
        final int totalWords = bytes.length >>> 2;
        if (totalWords > MAX_WORDS) return null;

        final long hashLo = Integer.toUnsignedLong(readU32LE(bytes, 0));
        final long hashHi = Integer.toUnsignedLong(readU32LE(bytes, 1));
        final long storedHash = hashLo | (hashHi << 32);
        final int kind = readU32LE(bytes, 2);
        final int flags = readU32LE(bytes, 3);
        if (kind != KIND_MESSAGE && kind != KIND_MAIL) return null;
        if ((flags & ~KNOWN_FLAGS_MASK) != 0) return null;

        final int selfCount = readU32LE(bytes, 4);
        final int primaryCount = readU32LE(bytes, 5);
        final int secondaryCount = readU32LE(bytes, 6);
        final int participantCount = readU32LE(bytes, 7);
        final int entryCount = readU32LE(bytes, 8);
        if (selfCount < 0 || selfCount > MAX_IDS
                || primaryCount < 0 || primaryCount > MAX_IDS
                || secondaryCount < 0 || secondaryCount > MAX_IDS
                || participantCount < 0 || participantCount > MAX_PARTICIPANTS
                || entryCount < 0 || entryCount > MAX_ENTRIES) {
            return null;
        }

        final int hashOffset = HASH_START_WORD * 4;
        final long computedHash = Xxh64.hash(bytes, hashOffset, bytes.length - hashOffset, KIND.value());
        if (storedHash != computedHash) return null;

        final int[] pos = {HEADER_WORDS};
        final CharsetDecoder utf8 = StandardCharsets.UTF_8.newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT);

        final String threadId = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
        final String responseSubject = readStrWords(bytes, totalWords, pos, MAX_TEXT_BYTES, utf8);
        if (threadId == null || responseSubject == null) return null;

        final List<String> selfIds = readStrList(bytes, totalWords, pos, selfCount, MAX_ID_BYTES, utf8);
        final List<String> primaryIds = readStrList(bytes, totalWords, pos, primaryCount, MAX_ID_BYTES, utf8);
        final List<String> secondaryIds = readStrList(bytes, totalWords, pos, secondaryCount, MAX_ID_BYTES, utf8);
        if (selfIds == null || primaryIds == null || secondaryIds == null) return null;

        final List<Participant> participants = new ArrayList<>(participantCount);
        for (int i = 0; i < participantCount; i++) {
            final String id = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
            final String name = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
            if (id == null || name == null) return null;
            participants.add(new Participant(id, name));
        }

        final List<Entry> entries = new ArrayList<>(entryCount);
        for (int i = 0; i < entryCount; i++) {
            if (3 > totalWords - pos[0]) return null;
            final long tsLo = Integer.toUnsignedLong(readU32LE(bytes, pos[0]));
            final long tsHi = Integer.toUnsignedLong(readU32LE(bytes, pos[0] + 1));
            final int rc = readU32LE(bytes, pos[0] + 2);
            if (rc < 0 || rc > MAX_IDS) return null;
            pos[0] += 3;
            final long sentAtUnixMs = tsLo | (tsHi << 32);
            final String entryId = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
            final String senderId = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
            final String text = readStrWords(bytes, totalWords, pos, MAX_TEXT_BYTES, utf8);
            final String replyRaw = readStrWords(bytes, totalWords, pos, MAX_ID_BYTES, utf8);
            if (entryId == null || senderId == null || text == null || replyRaw == null) return null;
            final List<String> recips = readStrList(bytes, totalWords, pos, rc, MAX_ID_BYTES, utf8);
            if (recips == null) return null;
            entries.add(new Entry(entryId, senderId, text, sentAtUnixMs, replyRaw, recips));
        }

        if (pos[0] != totalWords) return null;
        return new NvConversationContext(
                storedHash,
                kind,
                flags,
                threadId,
                responseSubject,
                selfIds,
                primaryIds,
                secondaryIds,
                participants,
                entries);
    }

    /** Decodes from a {@link ByteBuffer} without mutating its position or limit. */
    public static NvConversationContext decode(ByteBuffer buffer) {
        if (buffer == null) return null;
        final ByteBuffer dup = buffer.duplicate();
        final byte[] copy = new byte[dup.remaining()];
        dup.get(copy);
        return decode(copy);
    }

    /** Encodes this context into canonical little-endian {@code nv.res.conversation_context} bytes. */
    public byte[] encode() {
        if ((kind != KIND_MESSAGE && kind != KIND_MAIL)
                || (flags & ~KNOWN_FLAGS_MASK) != 0
                || selfIdentifiers.size() > MAX_IDS
                || primaryRecipientIdentifiers.size() > MAX_IDS
                || secondaryRecipientIdentifiers.size() > MAX_IDS
                || participants.size() > MAX_PARTICIPANTS
                || entries.size() > MAX_ENTRIES) {
            return null;
        }
        final IntList words = new IntList(HEADER_WORDS + 32);
        words.add(0);
        words.add(0);
        words.add(kind);
        words.add(flags);
        words.add(selfIdentifiers.size());
        words.add(primaryRecipientIdentifiers.size());
        words.add(secondaryRecipientIdentifiers.size());
        words.add(participants.size());
        words.add(entries.size());

        if (!appendStrWords(words, threadId, MAX_ID_BYTES)
                || !appendStrWords(words, responseSubject, MAX_TEXT_BYTES)) {
            return null;
        }
        for (String s : selfIdentifiers) if (!appendStrWords(words, s, MAX_ID_BYTES)) return null;
        for (String s : primaryRecipientIdentifiers) if (!appendStrWords(words, s, MAX_ID_BYTES)) return null;
        for (String s : secondaryRecipientIdentifiers) if (!appendStrWords(words, s, MAX_ID_BYTES)) return null;
        for (Participant p : participants) {
            if (!appendStrWords(words, p.id, MAX_ID_BYTES)
                    || !appendStrWords(words, p.displayName, MAX_ID_BYTES)) {
                return null;
            }
        }
        for (Entry e : entries) {
            if (e.primaryRecipientIds.size() > MAX_IDS) return null;
            words.add((int) e.sentAtUnixMs);
            words.add((int) (e.sentAtUnixMs >>> 32));
            words.add(e.primaryRecipientIds.size());
            if (!appendStrWords(words, e.entryId, MAX_ID_BYTES)
                    || !appendStrWords(words, e.senderId, MAX_ID_BYTES)
                    || !appendStrWords(words, e.text, MAX_TEXT_BYTES)
                    || !appendStrWords(words, e.replyThreadId == null ? "" : e.replyThreadId, MAX_ID_BYTES)) {
                return null;
            }
            for (String r : e.primaryRecipientIds) {
                if (!appendStrWords(words, r, MAX_ID_BYTES)) return null;
            }
            if (words.size > MAX_WORDS) return null;
        }
        if (words.size > MAX_WORDS) return null;

        final byte[] out = new byte[words.size * 4];
        for (int i = 0; i < words.size; i++) {
            writeU32LE(out, i * 4, words.data[i]);
        }
        final int hashOffset = HASH_START_WORD * 4;
        final long digest = Xxh64.hash(out, hashOffset, out.length - hashOffset, KIND.value());
        writeU32LE(out, 0, (int) digest);
        writeU32LE(out, 4, (int) (digest >>> 32));
        return out;
    }

    /**
     * Builds an Android API 29+ {@link ConversationActions.Request} from this decoded
     * {@code nv.res.conversation_context} for on-device Smart Replies and suggested actions.
     */
    @TargetApi(Build.VERSION_CODES.Q)
    public ConversationActions.Request toConversationActionsRequest(int maxSuggestions) {
        final Set<String> selfSet = new HashSet<>(selfIdentifiers);
        final Map<String, String> nameById = new HashMap<>(participants.size());
        for (Participant p : participants) {
            nameById.put(p.id, p.displayName);
        }

        final List<ConversationActions.Message> messages = new ArrayList<>(entries.size());
        for (Entry e : entries) {
            final Person author;
            if (selfSet.contains(e.senderId)) {
                author = ConversationActions.Message.PERSON_USER_SELF;
            } else {
                final String displayName = nameById.getOrDefault(e.senderId, e.senderId);
                author = new Person.Builder()
                        .setKey(e.senderId)
                        .setName(displayName)
                        .build();
            }
            final ConversationActions.Message.Builder mb =
                    new ConversationActions.Message.Builder(author).setText(e.text);
            if (e.sentAtUnixMs != 0L) {
                mb.setReferenceTime(ZonedDateTime.ofInstant(
                        Instant.ofEpochMilli(e.sentAtUnixMs), ZoneOffset.UTC));
            }
            messages.add(mb.build());
        }

        final ConversationActions.Request.Builder rb = new ConversationActions.Request.Builder(messages);
        if (maxSuggestions > 0) {
            rb.setMaxSuggestions(maxSuggestions);
        }
        return rb.build();
    }

    /**
     * Requests on-device Smart Replies / conversation actions via Android's
     * {@link TextClassificationManager} on API 29+ (returns {@code null} on older Android versions
     * or when no classifier is available). Call off the main thread.
     */
    public ConversationActions suggestConversationActions(Context context, int maxSuggestions) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q || context == null) return null;
        final TextClassificationManager mgr =
                context.getSystemService(TextClassificationManager.class);
        if (mgr == null) return null;
        final TextClassifier classifier = mgr.getTextClassifier();
        return classifier.suggestConversationActions(toConversationActionsRequest(maxSuggestions));
    }

    private static int readU32LE(byte[] b, int wordIndex) {
        final int off = wordIndex << 2;
        return (b[off] & 0xFF)
                | ((b[off + 1] & 0xFF) << 8)
                | ((b[off + 2] & 0xFF) << 16)
                | ((b[off + 3] & 0xFF) << 24);
    }

    private static void writeU32LE(byte[] b, int off, int v) {
        b[off] = (byte) (v & 0xFF);
        b[off + 1] = (byte) ((v >>> 8) & 0xFF);
        b[off + 2] = (byte) ((v >>> 16) & 0xFF);
        b[off + 3] = (byte) ((v >>> 24) & 0xFF);
    }

    private static String readStrWords(
            byte[] bytes, int totalWords, int[] pos, int maxBytes, CharsetDecoder utf8) {
        if (pos[0] >= totalWords) return null;
        final int byteLen = readU32LE(bytes, pos[0]);
        if (byteLen < 0 || byteLen > maxBytes) return null;
        final int paddedWords = (byteLen + 3) >>> 2;
        if (1 + paddedWords > totalWords - pos[0]) return null;
        final int dataOff = (pos[0] + 1) << 2;
        final int paddedBytes = paddedWords << 2;
        for (int pad = byteLen; pad < paddedBytes; pad++) {
            if (bytes[dataOff + pad] != 0) return null;
        }
        try {
            utf8.reset();
            final CharBuffer chars = utf8.decode(ByteBuffer.wrap(bytes, dataOff, byteLen));
            pos[0] += 1 + paddedWords;
            return chars.toString();
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    private static List<String> readStrList(
            byte[] bytes, int totalWords, int[] pos, int count, int maxBytes, CharsetDecoder utf8) {
        final List<String> list = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            final String s = readStrWords(bytes, totalWords, pos, maxBytes, utf8);
            if (s == null) return null;
            list.add(s);
        }
        return list;
    }

    private static boolean appendStrWords(IntList words, String text, int maxBytes) {
        final byte[] utf8 = text.getBytes(StandardCharsets.UTF_8);
        if (utf8.length > maxBytes) return false;
        words.add(utf8.length);
        final int paddedWords = (utf8.length + 3) >>> 2;
        for (int w = 0; w < paddedWords; w++) {
            final int i = w << 2;
            final int b0 = i < utf8.length ? (utf8[i] & 0xFF) : 0;
            final int b1 = (i + 1) < utf8.length ? (utf8[i + 1] & 0xFF) : 0;
            final int b2 = (i + 2) < utf8.length ? (utf8[i + 2] & 0xFF) : 0;
            final int b3 = (i + 3) < utf8.length ? (utf8[i + 3] & 0xFF) : 0;
            words.add(b0 | (b1 << 8) | (b2 << 16) | (b3 << 24));
        }
        return true;
    }

    private static final class IntList {
        int[] data;
        int size;

        IntList(int cap) {
            this.data = new int[cap];
        }

        void add(int v) {
            if (size == data.length) {
                int[] next = new int[data.length * 2];
                System.arraycopy(data, 0, next, 0, size);
                data = next;
            }
            data[size++] = v;
        }
    }
}
