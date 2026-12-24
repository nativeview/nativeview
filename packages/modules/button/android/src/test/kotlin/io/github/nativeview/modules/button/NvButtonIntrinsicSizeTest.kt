package io.github.nativeview.modules.button

import io.github.nativeview.host.LeafMeasure
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.generated.NvRuntimeAbi
import io.github.nativeview.modules.button.generated.NvButtonTables
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

class NvButtonIntrinsicSizeTest {
    private val textMeasurer = NativeRuntime.TextMeasurer { text, fontSize, _, _, out ->
        out[0] = text.length * fontSize * 0.5f
        out[1] = fontSize * 1.2f
    }

    private fun measure(label: String, loading: Boolean): FloatArray {
        val bytes = label.toByteArray()
        val row = IntArray(NvButtonTables.Button.WORDS)
        row[NvButtonTables.Button.SIZE.word] = row[NvButtonTables.Button.SIZE.word] or (1 shl NvButtonTables.Button.SIZE.shift)
        row[NvButtonTables.Button.LABEL.word + 1] = bytes.size
        if (loading) {
            row[NvButtonTables.Button.LOADING.word] =
                row[NvButtonTables.Button.LOADING.word] or (1 shl NvButtonTables.Button.LOADING.shift)
        }
        val input = LeafMeasure.Input().apply {
            set(
                1, 0, Float.NaN, Float.NaN, 0f, 0f,
                NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT, NvRuntimeAbi.AVAIL_SPACE_MAX_CONTENT,
                0f, 0f, 0f, Float.NaN, 14f, 400, row, ByteBuffer.wrap(bytes),
            )
        }
        return FloatArray(2).also { assertTrue(NvButtonIntrinsicSize().measure(textMeasurer, input, it)) }
    }

    @Test
    fun loadingKeepsTheMeasuredSize() {
        for (label in listOf("Save changes", "i", "")) {
            assertArrayEquals(label, measure(label, loading = false), measure(label, loading = true), 0f)
        }
    }
}
