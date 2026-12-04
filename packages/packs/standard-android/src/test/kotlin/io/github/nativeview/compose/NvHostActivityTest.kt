package io.github.nativeview.compose

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class NvHostActivityTest {
    @Test
    fun launchSourcesPreferPairingThenExplicitPathThenBundledApp() {
        assertEquals(
            NvSource.Paired("ws://h:1/x", "tok"),
            NvHostActivity.sourceOf("/a.so", " ws://h:1/x ", " tok ", "/b.so"),
        )
        assertEquals(
            NvSource.App("/a.so"),
            NvHostActivity.sourceOf(" /a.so ", "  ", null, "/b.so"),
        )
        assertEquals(
            NvSource.App("/b.so"),
            NvHostActivity.sourceOf(null, null, null, "/b.so"),
        )
    }
}
