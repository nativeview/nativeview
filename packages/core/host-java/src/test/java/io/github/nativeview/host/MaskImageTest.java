package io.github.nativeview.host;

import io.github.nativeview.host.generated.NvRuntimeAbi;
import io.github.nativeview.host.generated.NvTables;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

final class MaskImageTest {
    private MaskImageTest() {}

    private static int fbits(float v) {
        return Float.floatToRawIntBits(v);
    }

    private static int hdr(int tag, int mode) {
        return (tag & NvRuntimeAbi.MASK_IMAGE_TAG_MASK)
                | ((mode << NvRuntimeAbi.MASK_IMAGE_MODE_SHIFT) & NvRuntimeAbi.MASK_IMAGE_MODE_MASK);
    }

    private static byte[] words(int... ws) {
        final ByteBuffer bb = ByteBuffer.allocate(ws.length * 4).order(ByteOrder.LITTLE_ENDIAN);
        for (int w : ws) bb.putInt(w);
        return bb.array();
    }

    private static byte[] encodeImage(int mode, String uri, byte padByte) {
        final byte[] utf8 = uri.getBytes(StandardCharsets.UTF_8);
        final int uriWords = (utf8.length + 3) >>> 2;
        final byte[] out = new byte[(NvRuntimeAbi.MASK_IMAGE_IMAGE_HDR_WORDS + uriWords) * 4];
        for (int i = 0; i < out.length; i++) out[i] = padByte;
        final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        bb.putInt(0, hdr(NvRuntimeAbi.MASK_IMAGE_TAG_IMAGE, mode));
        bb.putInt(4, utf8.length);
        System.arraycopy(utf8, 0, out, 8, utf8.length);
        return out;
    }

    static void run(Check c) {
        final MaskImage lin = MaskImage.decode(words(
                hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, NvRuntimeAbi.MASK_MODE_ALPHA),
                fbits(180f), 2,
                fbits(0.25f), 0xFF000000,
                fbits(1.0f), 0x00000000));
        c.that(lin != null, "lin decoded");
        if (lin != null) {
            c.that(lin.tag == NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, "lin tag");
            c.that(!lin.isLuminance(), "lin alpha");
            c.that(lin.stopCount == 2, "lin stops");
            c.that(Math.abs(lin.stopOffset(0) - 0.25f) < 1e-6f, "lin stop0 off");
            c.that(lin.stopColor(0) == 0xFF000000, "lin stop0 color");
            c.that(lin.stopColor(1) == 0, "lin stop1 color");
        }

        final MaskImage rad = MaskImage.decode(words(
                hdr(NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL, NvRuntimeAbi.MASK_MODE_LUMINANCE),
                fbits(0.5f), fbits(0.25f), fbits(1.2f), fbits(0.8f), 2,
                fbits(0f), 0xFFFFFFFF,
                fbits(1f), 0xFF000000));
        c.that(rad != null && rad.isLuminance(), "rad decoded");

        final MaskImage con = MaskImage.decode(words(
                hdr(NvRuntimeAbi.MASK_IMAGE_TAG_CONIC, NvRuntimeAbi.MASK_MODE_ALPHA),
                fbits(-0.25f), fbits(1.5f), fbits(1.57f), 2,
                fbits(0f), 0xFF000000,
                fbits(0.5f), 0));
        c.that(con != null && con.tag == NvRuntimeAbi.MASK_IMAGE_TAG_CONIC, "con decoded");

        final MaskImage img = MaskImage.decode(encodeImage(
                NvRuntimeAbi.MASK_MODE_LUMINANCE, "data:image/svg+xml;base64,PHN2Zz4=", (byte) 0));
        c.that(img != null && img.isLuminance() && "data:image/svg+xml;base64,PHN2Zz4=".equals(img.uri), "img decoded");

        c.that(MaskImage.isValidBlendMode(NvTables.Values.BlendMode.NORMAL), "blend normal");
        c.that(MaskImage.isValidBlendMode(NvTables.Values.BlendMode.PLUS_LIGHTER), "blend plus_lighter");
        c.that(!MaskImage.isValidBlendMode(NvRuntimeAbi.OVERRIDE_MIX_BLEND_MODE_MAX + 1), "blend oob");

        c.that(MaskImage.decode(new byte[0]) == null, "empty");
        c.that(MaskImage.decode(new byte[5]) == null, "unaligned");
        c.that(MaskImage.decode(words(0x00010000 | hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), 0, 2, 0, 0, fbits(1f), 0)) == null, "reserved bits");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 2), 0, 2, 0, 0, fbits(1f), 0)) == null, "bad mode");
        c.that(MaskImage.decode(words(hdr(5, 0), 0, 2, 0, 0, fbits(1f), 0)) == null, "bad tag");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), fbits(Float.NaN), 2, 0, 0, fbits(1f), 0)) == null, "nan angle");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_RADIAL, 0), fbits(0.5f), fbits(0.5f), fbits(-0.1f), fbits(1f), 2, 0, 0, fbits(1f), 0)) == null, "neg radius");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), 0, 1, 0, 0)) == null, "too few stops");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), 0, 4097)) == null, "too many stops");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), 0, 2, fbits(0.7f), 0, fbits(0.3f), 0)) == null, "non-monotonic");
        c.that(MaskImage.decode(words(hdr(NvRuntimeAbi.MASK_IMAGE_TAG_LINEAR, 0), 0, 2, 0, 0, fbits(1f), 0, 0)) == null, "trailing word");
        c.that(MaskImage.decode(encodeImage(0, "abc", (byte) 0xFF)) == null, "nonzero pad");
        final byte[] badUtf8 = encodeImage(0, "abcd", (byte) 0);
        badUtf8[8] = (byte) 0xFF;
        c.that(MaskImage.decode(badUtf8) == null, "bad utf8");
        c.that(MaskImage.decode(encodeImage(0, "/a)b.svg", (byte) 0)) == null, "css breakout");
        c.that(MaskImage.decode(encodeImage(0, "  JaVaScRiPt:alert(1)", (byte) 0)) == null, "js scheme");
        c.that(MaskImage.decode(encodeImage(0, "</style>", (byte) 0)) == null, "tag close");
        c.that(MaskImage.decode(encodeImage(0, "\uFEFFjavascript:alert(1)", (byte) 0)) == null, "bom js");
        c.that(MaskImage.decode(encodeImage(0, "  \uFEFF/mask.png", (byte) 0)) == null, "space bom");
        c.that(MaskImage.decode(encodeImage(0, "\u00A0javascript:alert(1)", (byte) 0)) == null, "nbsp js");
        c.that(MaskImage.decode(encodeImage(0, "   ", (byte) 0)) == null, "spaces only");
        c.that(MaskImage.decode(encodeImage(0, "data:text/html,<script>alert(1)</script>", (byte) 0)) == null, "data html");
        c.that(MaskImage.decode(encodeImage(0, "  DATA: text/html;base64,PHNjcmlwdD4=", (byte) 0)) == null, "data html spaced");
        c.that(MaskImage.decode(encodeImage(0, "data:application/xhtml+xml,<svg/>", (byte) 0)) == null, "data xhtml");
    }
}
