package io.github.nativeview.modules.shader;

import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import io.github.nativeview.host.Xxh64;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import org.junit.jupiter.api.Test;

public class ShaderCodecsTest {
    private static byte[] rehashUniforms(byte[] bytes) {
        final byte[] copy = bytes.clone();
        final long hash = Xxh64.hash(copy, 8, copy.length - 8, ShaderUniforms.KIND.value());
        ByteBuffer.wrap(copy).order(ByteOrder.LITTLE_ENDIAN).putLong(0, hash);
        return copy;
    }

    private static byte[] rehashSource(byte[] bytes) {
        final byte[] copy = bytes.clone();
        final long hash = Xxh64.hash(copy, 8, copy.length - 8, ShaderSource.KIND.value());
        ByteBuffer.wrap(copy).order(ByteOrder.LITTLE_ENDIAN).putLong(0, hash);
        return copy;
    }

    @Test
    public void uniformsCanonicalSortSanitizeAndRoundtrip() {
        final byte[] a = new ShaderUniforms.Builder()
                .setFloat("uZeta", Float.NaN)
                .setVec2("uCenter", 0.25f, Float.POSITIVE_INFINITY)
                .setVec3("uDir", 1.0f, -0.0f, 0.5f)
                .setVec4("uRect", 0.0f, 1.0f, 2.0f, Float.NEGATIVE_INFINITY)
                .setColor("uTint", 12, 34, 56, 200)
                .setInt("uMode", -7)
                .setFloat("uAlpha", 0.75f)
                .encode();

        final byte[] b = new ShaderUniforms.Builder()
                .setFloat("uAlpha", 0.75f)
                .setInt("uMode", -7)
                .setColor("uTint", 12, 34, 56, 200)
                .setVec4("uRect", 0.0f, 1.0f, 2.0f, 0.0f)
                .setVec3("uDir", 1.0f, 0.0f, 0.5f)
                .setVec2("uCenter", 0.25f, 0.0f)
                .setFloat("uZeta", 0.0f)
                .encode();

        assertArrayEquals(a, b);
        final ShaderUniforms.View view = ShaderUniforms.View.tryDecode(a);
        assertNotNull(view);
        assertEquals(7, view.size());
        assertFalse(view.isEmpty());
        assertEquals(0.0f, view.floatByHashOr(Xxh64.constId("uZeta"), 99f));
        assertEquals(0.75f, view.floatByHashOr(Xxh64.constId("uAlpha"), 0f));
        assertEquals(-7, view.intByHashOr(Xxh64.constId("uMode"), 0));
        assertTrue(view.contains("uTint"));
        assertFalse(view.contains("uMissing"));

        final float[] v2 = new float[2];
        view.vec2ByHashOr(Xxh64.constId("uCenter"), v2, -1f, -1f);
        assertEquals(0.25f, v2[0]);
        assertEquals(0.0f, v2[1]);

        final List<Long> hashes = new ArrayList<>();
        view.forEach((h, name, tag, f0, f1, f2, f3, i0) -> hashes.add(h));
        assertEquals(7, hashes.size());
        for (int i = 1; i < hashes.size(); i++) {
            assertTrue(Long.compareUnsigned(hashes.get(i - 1), hashes.get(i)) <= 0);
        }
    }

    @Test
    public void uniformsValidationRejectsMalformedInputs() {
        assertThrows(IllegalArgumentException.class, () -> new ShaderUniforms.Builder().setFloat("", 1f));
        assertThrows(IllegalArgumentException.class, () -> new ShaderUniforms.Builder().setFloat("1bad", 1f));
        assertThrows(IllegalArgumentException.class, () -> new ShaderUniforms.Builder().setFloat("bad-name", 1f));

        final ShaderUniforms.Builder full = new ShaderUniforms.Builder();
        for (int i = 0; i < ShaderUniforms.MAX_UNIFORMS; i++) {
            full.setInt("uVar" + i, i);
        }
        assertThrows(IllegalStateException.class, () -> full.setFloat("uOverflow", 1f));
        final byte[] fullBytes = full.encode();
        assertTrue(ShaderUniforms.validate(fullBytes, 0, fullBytes.length));

        // Spoofed hash rejected
        final byte[] spoofed = fullBytes.clone();
        spoofed[0] ^= 1;
        assertFalse(ShaderUniforms.validate(spoofed, 0, spoofed.length));

        // Every truncation rejected
        for (int cut = 0; cut < fullBytes.length; cut++) {
            assertFalse(ShaderUniforms.validate(fullBytes, 0, cut), "cut=" + cut);
        }

        // Trailing word rejected even with matching hash
        final byte[] trailing = Arrays.copyOf(fullBytes, fullBytes.length + 4);
        assertFalse(ShaderUniforms.validate(rehashUniforms(trailing), 0, trailing.length));

        // Non-finite floats and -0.0 rejected on wire even with valid content hash
        final byte[] single = new ShaderUniforms.Builder().setFloat("uSpeed", 1.0f).encode();
        final int[] badBits = {
            Float.floatToRawIntBits(Float.NaN),
            Float.floatToRawIntBits(Float.POSITIVE_INFINITY),
            Float.floatToRawIntBits(Float.NEGATIVE_INFINITY),
            Float.floatToRawIntBits(-0.0f),
        };
        for (int bits : badBits) {
            final byte[] bad = single.clone();
            ByteBuffer.wrap(bad).order(ByteOrder.LITTLE_ENDIAN).putInt(6 * 4, bits);
            assertFalse(ShaderUniforms.validate(rehashUniforms(bad), 0, bad.length));
        }

        // Non-zero trailing string pad byte rejected
        final byte[] badPad = single.clone();
        badPad[badPad.length - 1] = 1;
        assertFalse(ShaderUniforms.validate(rehashUniforms(badPad), 0, badPad.length));

        // Unsorted wire order rejected
        final byte[] two = new ShaderUniforms.Builder().setFloat("uA", 1f).setFloat("uB", 2f).encode();
        final byte[] swapped = two.clone();
        System.arraycopy(two, 36, swapped, 12, 24);
        System.arraycopy(two, 12, swapped, 36, 24);
        assertFalse(ShaderUniforms.validate(rehashUniforms(swapped), 0, swapped.length));
    }

    @Test
    public void shaderSourceCommentAwareValidationAndRoundtrip() {
        final String withComments =
                "// range [0, 1) and smiley :) { not an open brace\n"
                + "/* block comment with ( and { and :) */\n"
                + "half4 main(float2 p) { return half4(1.0); }\n";
        assertNull(ShaderSource.validateText(ShaderSource.LANG_SKSL, withComments));

        final String wgslNested =
                "/* outer /* inner ( { */ still in comment :) */\n"
                + "@fragment\n"
                + "fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }\n";
        assertNull(ShaderSource.validateText(ShaderSource.LANG_WGSL, wgslNested));

        assertEquals(
                ShaderSource.ValidationError.UNBALANCED_DELIMITERS,
                ShaderSource.validateText(ShaderSource.LANG_WGSL, "/* outer /* inner */ @fragment fn fs_main() {}"));
        assertEquals(
                ShaderSource.ValidationError.MISSING_ENTRY_POINT,
                ShaderSource.validateText(
                        ShaderSource.LANG_SKSL,
                        "// half4 main(float2 p) {}\nhalf4 domain(float2 p) { return half4(1.0); }"));
        assertEquals(
                ShaderSource.ValidationError.MISSING_ENTRY_POINT,
                ShaderSource.validateText(
                        ShaderSource.LANG_GLSL_ES300,
                        "/* void main() {} */ void main_helper() {}"));
        assertEquals(
                ShaderSource.ValidationError.DISALLOWED_CONTROL_CHAR,
                ShaderSource.validateText(ShaderSource.LANG_SKSL, "// \0\nhalf4 main(float2 p) {}"));

        final byte[] encoded = new ShaderSource.Builder()
                .sksl("half4 main(float2 p) { return half4(1.0); }")
                .glslEs300("#version 300 es\nvoid main() {}")
                .wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
                .msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
                .encode();
        assertNotNull(encoded);
        final ShaderSource.View view = ShaderSource.View.tryDecode(encoded);
        assertNotNull(view);
        assertTrue(view.sksl().contains("main"));
        assertTrue(view.glslEs300().contains("#version 300 es"));
        assertTrue(view.wgsl().contains("@fragment"));
        assertTrue(view.msl().contains("[[stitchable]]"));

        assertNull(new ShaderSource.Builder().encode());
        assertNull(new ShaderSource.Builder().sksl("   ").encode());
        assertNull(new ShaderSource.Builder().sksl("half4 main(float2 p) {").encode());

        // Bad mask clearing a non-empty slot rejected even with valid hash
        final byte[] badMask = encoded.clone();
        ByteBuffer.wrap(badMask).order(ByteOrder.LITTLE_ENDIAN).putInt(8, 0x07);
        assertFalse(ShaderSource.validate(rehashSource(badMask), 0, badMask.length));
    }
}
