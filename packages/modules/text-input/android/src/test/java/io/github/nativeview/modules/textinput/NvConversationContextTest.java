package io.github.nativeview.modules.textinput;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertNotEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertNull;
import static org.junit.Assert.assertTrue;

import io.github.nativeview.host.Xxh64;
import io.github.nativeview.modules.textinput.generated.NvTextInputTables.TextInput;

import org.junit.Test;

import java.util.Arrays;
import java.util.Collections;

public final class NvConversationContextTest {
    @Test
    public void roundtripMessageAndMailPayloads() {
        assertEquals(
                Xxh64.constId("nv.res.conversation_context"),
                TextInput.CONVERSATION_CONTEXT_RESOURCE_KIND.value());

        NvConversationContext mail = new NvConversationContext(
                0L,
                NvConversationContext.KIND_MAIL,
                NvConversationContext.FLAG_RESPONSE_HAS_CUSTOM_SIGNATURE,
                "mail-thread-9",
                "Re: Q4 Architecture Review",
                Collections.singletonList("lead@corp.dev"),
                Collections.singletonList("eng@corp.dev"),
                Collections.singletonList("cc@corp.dev"),
                Arrays.asList(
                        new NvConversationContext.Participant("lead@corp.dev", "Jordan Lee"),
                        new NvConversationContext.Participant("eng@corp.dev", "Samira 日本語 🌅")),
                Collections.singletonList(new NvConversationContext.Entry(
                        "m-1",
                        "eng@corp.dev",
                        "Benchmarks attached! 🚀",
                        1_744_000_123_456L,
                        "sub-1",
                        Arrays.asList("lead@corp.dev", "cc@corp.dev"))));

        byte[] wire = mail.encode();
        assertNotNull(wire);
        NvConversationContext decoded = NvConversationContext.decode(wire);
        assertNotNull(decoded);
        assertNotEquals(0L, decoded.contentHash);
        assertEquals(NvConversationContext.KIND_MAIL, decoded.kind);
        assertFalse(decoded.isJunk());
        assertTrue(decoded.responseHasCustomSignature());
        assertEquals("mail-thread-9", decoded.threadId);
        assertEquals("Re: Q4 Architecture Review", decoded.responseSubject);
        assertEquals(mail.selfIdentifiers, decoded.selfIdentifiers);
        assertEquals(mail.primaryRecipientIdentifiers, decoded.primaryRecipientIdentifiers);
        assertEquals(mail.secondaryRecipientIdentifiers, decoded.secondaryRecipientIdentifiers);
        assertEquals(mail.participants, decoded.participants);
        assertEquals(mail.entries, decoded.entries);
    }

    @Test
    public void rejectsTamperedTruncatedAndPasswordSuppressedPayloads() {
        NvConversationContext msg = new NvConversationContext(
                0L,
                NvConversationContext.KIND_MESSAGE,
                NvConversationContext.FLAG_IS_JUNK,
                "dm-1",
                "",
                Collections.singletonList("me"),
                Collections.emptyList(),
                Collections.emptyList(),
                Collections.emptyList(),
                Collections.emptyList());
        byte[] wire = msg.encode();
        assertNotNull(wire);

        assertNotNull(NvConversationContext.resolve(wire, false));
        assertNull(NvConversationContext.resolve(wire, true));
        assertNull(NvConversationContext.resolve(null, false));

        byte[] tampered = Arrays.copyOf(wire, wire.length);
        tampered[0] ^= 1;
        assertNull(NvConversationContext.decode(tampered));

        byte[] truncated = Arrays.copyOf(wire, wire.length - 4);
        assertNull(NvConversationContext.decode(truncated));

        byte[] extra = Arrays.copyOf(wire, wire.length + 4);
        assertNull(NvConversationContext.decode(extra));
    }
}
