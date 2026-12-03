package dev.nve.compose

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test

class NveStandardAndroidComponentsTest {
    @Test
    fun standardPackRegistersSvgAndCanvasForComposeAndAndroidViews() {
        val compose = NveStandardAndroidComponents.composeRegistry()
        val android = NveStandardAndroidComponents.androidRegistry()
        assertEquals(2, compose.size)
        assertEquals(2, android.size())
    }
}
