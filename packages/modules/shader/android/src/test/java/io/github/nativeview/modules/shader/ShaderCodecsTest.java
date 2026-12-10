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
        // P2 #24: Control chars checked BEFORE whitespace emptiness so "\0" / "\u0007" never report EMPTY.
        assertEquals(
                ShaderSource.ValidationError.DISALLOWED_CONTROL_CHAR,
                ShaderSource.validateText(ShaderSource.LANG_SKSL, "\0"));
        assertEquals(
                ShaderSource.ValidationError.DISALLOWED_CONTROL_CHAR,
                ShaderSource.validateText(ShaderSource.LANG_SKSL, "\u0007"));
        assertEquals(
                ShaderSource.ValidationError.DISALLOWED_CONTROL_CHAR,
                ShaderSource.validateText(ShaderSource.LANG_SKSL, "   \0   "));
        assertEquals(
                ShaderSource.ValidationError.EMPTY,
                ShaderSource.validateText(ShaderSource.LANG_SKSL, "   \t\r\n "));

        // HLSL accepts `main` or `fs_main` outside comments, rejects comment-only / substring matches.
        assertNull(ShaderSource.validateText(
                ShaderSource.LANG_HLSL,
                "// main() {\n/* fs_main ( */\nfloat4 fs_main(float4 p : SV_Position) : SV_Target { return 1; }"));
        assertNull(ShaderSource.validateText(
                ShaderSource.LANG_HLSL,
                "float4 main(float4 p : SV_Position) : SV_Target { return 1; }"));
        assertEquals(
                ShaderSource.ValidationError.MISSING_ENTRY_POINT,
                ShaderSource.validateText(
                        ShaderSource.LANG_HLSL,
                        "// main()\n/* fs_main */\nfloat4 fs_main_helper() { return 1; }"));
        assertEquals(
                ShaderSource.ValidationError.UNBALANCED_DELIMITERS,
                ShaderSource.validateText(ShaderSource.LANG_HLSL, "float4 main() { return 1;"));
        assertEquals(
                ShaderSource.ValidationError.BINARY_TARGET_NOT_TEXT,
                ShaderSource.validateText(ShaderSource.LANG_SPIRV, "void main() {}"));

        final int[] spirv = {ShaderSource.SPIRV_MAGIC, 0x00010300, 0x00080001, 7, 0, 0x00020011, 1};
        assertNull(ShaderSource.validateSpirvWords(spirv));
        assertEquals(ShaderSource.ValidationError.EMPTY, ShaderSource.validateSpirvWords(new int[0]));
        assertEquals(ShaderSource.ValidationError.INVALID_SPIRV, ShaderSource.validateSpirvWords(new int[] {ShaderSource.SPIRV_MAGIC, 0, 0, 1}));
        assertEquals(ShaderSource.ValidationError.INVALID_SPIRV, ShaderSource.validateSpirvWords(new int[] {0xDEADBEEF, 0, 0, 1, 0}));
        assertEquals(ShaderSource.ValidationError.INVALID_SPIRV, ShaderSource.validateSpirvWords(new int[] {ShaderSource.SPIRV_MAGIC, 0, 0, 0, 0}));
        assertEquals(ShaderSource.ValidationError.INVALID_SPIRV, ShaderSource.validateSpirvWords(new int[] {ShaderSource.SPIRV_MAGIC, 0, 0, 1, 1}));
        assertEquals(ShaderSource.ValidationError.INVALID_SPIRV, ShaderSource.validateSpirvBytes(new byte[19], 0, 19));
        final int[] hugeSpv = new int[ShaderSource.MAX_SPIRV_WORDS + 1];
        hugeSpv[0] = ShaderSource.SPIRV_MAGIC;
        hugeSpv[3] = 1;
        assertEquals(ShaderSource.ValidationError.TOO_LARGE, ShaderSource.validateSpirvWords(hugeSpv));

        final byte[] encoded = new ShaderSource.Builder()
                .sksl("half4 main(float2 p) { return half4(1.0); }")
                .glslEs300("#version 300 es\nvoid main() {}")
                .wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
                .msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
                .hlsl("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }")
                .spirv(spirv)
                .encode();
        assertNotNull(encoded);
        final ShaderSource.View view = ShaderSource.View.tryDecode(encoded);
        assertNotNull(view);
        assertEquals(0xCA1076BEEC3A0C3AL, view.contentHash());
        assertTrue(view.sksl().contains("main"));
        assertTrue(view.glslEs300().contains("#version 300 es"));
        assertTrue(view.wgsl().contains("@fragment"));
        assertTrue(view.msl().contains("[[stitchable]]"));
        assertTrue(view.hlsl().contains("fs_main"));
        assertArrayEquals(spirv, view.spirvWords());
        assertEquals(spirv.length, view.spirvWordCount());
        assertEquals(spirv.length * 4, view.spirvByteBuffer().remaining());
        assertTrue(view.has(ShaderSource.LANG_HLSL));
        assertTrue(view.has(ShaderSource.LANG_SPIRV));
        assertNull(view.forLanguage(ShaderSource.LANG_SPIRV));

        assertNull(new ShaderSource.Builder().encode());
        assertNull(new ShaderSource.Builder().sksl("   ").encode());
        assertNull(new ShaderSource.Builder().sksl("half4 main(float2 p) {").encode());
        assertNull(new ShaderSource.Builder().spirv(new int[] {ShaderSource.SPIRV_MAGIC, 0, 0, 0, 0}).encode());
        assertNull(new ShaderSource.Builder().spirvBytes(new byte[19]).encode());

        // Bad mask clearing a non-empty slot rejected even with valid hash
        final byte[] badMask = encoded.clone();
        ByteBuffer.wrap(badMask).order(ByteOrder.LITTLE_ENDIAN).putInt(8, 0x1F);
        assertFalse(ShaderSource.validate(rehashSource(badMask), 0, badMask.length));

        // Non-zero spirvWordCount with BIT_SPIRV unset rejected even with valid hash
        final byte[] textOnly = new ShaderSource.Builder().hlsl("float4 main() { return 1; }").encode();
        assertNotNull(textOnly);
        final byte[] badSpvWc = textOnly.clone();
        ByteBuffer.wrap(badSpvWc).order(ByteOrder.LITTLE_ENDIAN).putInt(12, 5);
        assertFalse(ShaderSource.validate(rehashSource(badSpvWc), 0, badSpvWc.length));
    }

    /** Exact wire words produced by Rust `nativeview_shader::ShaderUniforms::write_words`. */
    static final int[] RUST_UNIFORM_WORDS = {
        0xA8B71634, 0xD47E2648, 0x0000000F, 0x40C84890, 0x03B95588, 0x00000001, 0x3F000000, 0x00000007,
        0x6F6D4175, 0x00746E75, 0x7750D1A7, 0x061F2D55, 0x00000004, 0x3DCCCCCD, 0x3E4CCCCD, 0x3E99999A,
        0x3ECCCCCD, 0x00000006, 0x74784575, 0x00006172, 0x7D62685B, 0x0A8376AE, 0x00000001, 0x3ECCCCCD,
        0x0000000B, 0x73694475, 0x73726570, 0x006E6F69, 0xD36746F1, 0x12189A17, 0x00000001, 0x3F4CCCCD,
        0x0000000A, 0x706D4175, 0x7574696C, 0x00006564, 0x233F2FBB, 0x22B39B66, 0x00000005, 0xFF28B4F0,
        0x00000008, 0x69725075, 0x7972616D, 0xDAFA7639, 0x2E023288, 0x00000001, 0x3FE00000, 0x00000006,
        0x65705375, 0x00006465, 0x40233F16, 0x91DF2F5A, 0x00000006, 0xFFFFFFF9, 0x00000005, 0x646F4D75,
        0x00000065, 0xF189C601, 0xA872ADA9, 0x00000005, 0xFFFFC8B4, 0x00000005, 0x6E695475, 0x00000074,
        0x95BBECC0, 0xC2A6ECC8, 0x00000003, 0x3E800000, 0x3F000000, 0x3F400000, 0x00000004, 0x72694475,
        0x894F8B6F, 0xC4C1D9F5, 0x00000002, 0x3E99999A, 0x3F333333, 0x00000007, 0x6E654375, 0x00726574,
        0x78A904F1, 0xE0ABAF76, 0x00000001, 0x41400000, 0x0000000A, 0x65724675, 0x6E657571, 0x00007963,
        0x3FA2FB8D, 0xE1D3390C, 0x00000005, 0xFF2040FF, 0x00000007, 0x6C6F4375, 0x0041726F, 0x5CD200FB,
        0xE244D281, 0x00000005, 0xFF80DC10, 0x00000007, 0x6C6F4375, 0x0042726F, 0x03AE4AD6, 0xE478BEC7,
        0x00000001, 0x3FA00000, 0x0000000A, 0x746E4975, 0x69736E65, 0x00007974, 0xD92BC90A, 0xE753B061,
        0x00000001, 0x42000000, 0x00000006, 0x61635375, 0x0000656C,
    };

    /** Exact 6-target wire words produced by Rust `nativeview_shader::ShaderSource::write_words`. */
    static final int[] RUST_SOURCE_WORDS = {
        0xEC3A0C3A, 0xCA1076BE, 0x0000003F, 0x00000007, 0x07230203, 0x00010300, 0x00080001, 0x00000007,
        0x00000000, 0x00020011, 0x00000001, 0x0000002B, 0x0000001E, 0x0000004B, 0x00000038, 0x0000005B,
        0x666C6168, 0x616D2034, 0x66286E69, 0x74616F6C, 0x29702032, 0x72207B20, 0x72757465, 0x6168206E,
        0x2834666C, 0x29302E31, 0x237D203B, 0x73726576, 0x206E6F69, 0x20303033, 0x760A7365, 0x2064696F,
        0x6E69616D, 0x7B202928, 0x7266407D, 0x656D6761, 0x6620746E, 0x7366206E, 0x69616D5F, 0x2029286E,
        0x40203E2D, 0x61636F6C, 0x6E6F6974, 0x20293028, 0x34636576, 0x3233663C, 0x207B203E, 0x75746572,
        0x76206E72, 0x3C346365, 0x3E323366, 0x302E3128, 0x7D203B29, 0x74735B5B, 0x68637469, 0x656C6261,
        0x68205D5D, 0x34666C61, 0x66286620, 0x74616F6C, 0x29702032, 0x72207B20, 0x72757465, 0x6168206E,
        0x2834666C, 0x68302E31, 0x7D203B29, 0x616F6C66, 0x66203474, 0x616D5F73, 0x66286E69, 0x74616F6C,
        0x6F702034, 0x203A2073, 0x505F5653, 0x7469736F, 0x296E6F69, 0x53203A20, 0x61545F56, 0x74656772,
        0x72207B20, 0x72757465, 0x6C66206E, 0x3474616F, 0x302E3128, 0x2E30202C, 0x30202C30, 0x202C302E,
        0x29302E31, 0x007D203B,
    };

    static byte[] wordsToBytes(int[] words) {
        final byte[] out = new byte[words.length * 4];
        final ByteBuffer bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN);
        for (int i = 0; i < words.length; i++) {
            bb.putInt(i * 4, words[i]);
        }
        return out;
    }

    @Test
    public void canonicalRustWireVectorsAndDefensiveBytesCopy() {
        final byte[] uBytes = wordsToBytes(RUST_UNIFORM_WORDS);
        final ShaderUniforms.View uv = ShaderUniforms.View.tryDecode(uBytes);
        assertNotNull(uv);
        assertEquals(0xD47E2648A8B71634L, uv.contentHash());
        assertEquals(15, uv.size());
        assertEquals(1.75f, uv.floatByHashOr(ShaderPresetEvaluator.U_SPEED, 0f));
        assertEquals(-7, uv.intByHashOr(Xxh64.constId("uMode"), 0));

        // P2 #25: `bytes()` returns a defensive copy so caller mutation never corrupts the view.
        final byte[] copy = uv.bytes();
        copy[0] ^= (byte) 0xFF;
        assertEquals(0xD47E2648A8B71634L, uv.contentHash());

        final byte[] sBytes = wordsToBytes(RUST_SOURCE_WORDS);
        final ShaderSource.View sv = ShaderSource.View.tryDecode(sBytes);
        assertNotNull(sv);
        assertEquals(0xCA1076BEEC3A0C3AL, sv.contentHash());
        assertEquals("half4 main(float2 p) { return half4(1.0); }", sv.sksl());
        assertEquals("#version 300 es\nvoid main() {}", sv.glslEs300());
        assertEquals("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }", sv.wgsl());
        assertEquals("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }", sv.msl());
        assertEquals("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }", sv.hlsl());
        assertArrayEquals(
                new int[] {0x07230203, 0x00010300, 0x00080001, 0x00000007, 0x00000000, 0x00020011, 0x00000001},
                sv.spirvWords());

        // Java builder emits bit-for-bit identical wire bytes to Rust.
        final byte[] javaEncoded = new ShaderSource.Builder()
                .sksl("half4 main(float2 p) { return half4(1.0); }")
                .glslEs300("#version 300 es\nvoid main() {}")
                .wgsl("@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }")
                .msl("[[stitchable]] half4 f(float2 p) { return half4(1.0h); }")
                .hlsl("float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }")
                .spirv(new int[] {0x07230203, 0x00010300, 0x00080001, 0x00000007, 0x00000000, 0x00020011, 0x00000001})
                .encode();
        assertArrayEquals(sBytes, javaEncoded);
    }
}
