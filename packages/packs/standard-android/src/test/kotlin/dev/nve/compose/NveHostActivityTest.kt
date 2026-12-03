package dev.nve.compose

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class NveHostActivityTest {
    @Test
    fun launchSourcesPreferPairingThenExplicitPathThenBundledApp() {
        assertEquals(
            NveSource.Paired("ws://h:1/x", "tok"),
            NveHostActivity.sourceOf("/a.so", " ws://h:1/x ", " tok ", "/b.so"),
        )
        assertEquals(
            NveSource.App("/a.so"),
            NveHostActivity.sourceOf(" /a.so ", "  ", null, "/b.so"),
        )
        assertEquals(
            NveSource.App("/b.so"),
            NveHostActivity.sourceOf(null, null, null, "/b.so"),
        )
    }
}
