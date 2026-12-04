package io.github.nativeview.modules.image;

import io.github.nativeview.host.BinCodecException;
import io.github.nativeview.host.Key64;
import io.github.nativeview.modules.image.generated.NvImageTables;
import org.junit.jupiter.api.Test;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

final class ImageSourceTest {
    private static ByteBuffer wire(int tag, byte[] payload, int declaredLen, int extraBytes) {
        final int padded = (payload.length + 3) & ~3;
        final ByteBuffer b = ByteBuffer.allocate(8 + padded + extraBytes).order(ByteOrder.LITTLE_ENDIAN);
        b.putInt(tag);
        b.putInt(declaredLen);
        b.put(payload);
        b.position(0);
        return b;
    }

    private static ImageSource source(int tag, String payload) {
        final byte[] raw = payload.getBytes(StandardCharsets.UTF_8);
        return ImageSource.decode(wire(tag, raw, raw.length, 0));
    }

    @Test
    void decodesUrlAndEncodedBytesAndRejectsMalformedWire() {
        final byte[] url = "https://example.com/a.png".getBytes(StandardCharsets.UTF_8);
        final ImageSource u = ImageSource.decode(wire(0, url, url.length, 0));
        assertEquals("https://example.com/a.png", u.url);
        assertNull(u.encoded);

        final ImageSource e = ImageSource.decode(wire(1, new byte[] {(byte) 0x89, 'P'}, 2, 0));
        assertNull(e.url);
        assertNotNull(e.encoded);
        assertArrayEquals(new byte[] {(byte) 0x89, 'P'}, e.bytes());

        final ByteBuffer badPad = wire(1, new byte[] {1}, 1, 0);
        badPad.put(11, (byte) 1);
        assertEquals(BinCodecException.Kind.TRAILING_BYTES,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(badPad)).kind());

        final ByteBuffer unaligned = ByteBuffer.allocate(9).order(ByteOrder.LITTLE_ENDIAN);
        unaligned.putInt(1).putInt(1).put((byte) 7).position(0);
        assertEquals(BinCodecException.Kind.TRUNCATED,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(unaligned)).kind());

        assertEquals(BinCodecException.Kind.TRUNCATED,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(wire(0, url, url.length + 4, 0))).kind());
        assertEquals(BinCodecException.Kind.TRAILING_BYTES,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(wire(0, url, url.length, 3))).kind());
        assertEquals(BinCodecException.Kind.INVALID_TAG,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(wire(2, url, url.length, 0))).kind());
        assertEquals(BinCodecException.Kind.INVALID_UTF8,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(wire(0, new byte[] {(byte) 0xC0, (byte) 0xAF}, 2, 0))).kind());
        assertEquals(BinCodecException.Kind.TRUNCATED,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(ByteBuffer.allocate(7))).kind());
        assertEquals(BinCodecException.Kind.TRUNCATED,
                assertThrows(BinCodecException.class, () -> ImageSource.decode(wire(1, new byte[0], -1, 0))).kind());

        assertTrue(ImageSource.KIND.equals(Key64.of("nv.res.image_src")));
        assertTrue(ImageSource.KIND.equals(NvImageTables.Image.SRC_RESOURCE_KIND));
    }

    @Test
    void decodesStrictBase64AndDataUrls() {
        assertEquals("Man", new String(ImageSource.base64("TWFu", 0), StandardCharsets.ISO_8859_1));
        assertEquals("Ma", new String(ImageSource.base64("TWE=", 0), StandardCharsets.ISO_8859_1));
        assertEquals("M", new String(ImageSource.base64("TQ==", 0), StandardCharsets.ISO_8859_1));
        assertEquals("Man", new String(ImageSource.base64("TW Fu\n", 0), StandardCharsets.ISO_8859_1));
        assertNull(ImageSource.base64("TWF", 0));
        assertNull(ImageSource.base64("TWB=", 0));
        assertNull(ImageSource.base64("TR==", 0));
        assertNull(ImageSource.base64("TW=A", 0));
        assertNull(ImageSource.base64("TW$A", 0));
        assertArrayEquals(new byte[] {'M', 'a', 'n'}, source(0, "DATA:IMAGE/PNG;BASE64,TWFu").bytes());
        assertNull(source(0, "asset://logo.png").bytes());
        assertNull(source(0, "data:text/plain;base64,TWFu").bytes());
    }
}
