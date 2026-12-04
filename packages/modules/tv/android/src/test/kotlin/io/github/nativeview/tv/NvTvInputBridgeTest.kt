package io.github.nativeview.tv

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class NvTvInputBridgeTest {
    @Test
    fun mapsAllAndroidTvAndGamepadKeycodesDeterministically() {
        assertEquals(NvTvAction.DPAD_UP, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_DPAD_UP))
        assertEquals(NvTvAction.DPAD_DOWN, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_DPAD_DOWN))
        assertEquals(NvTvAction.DPAD_LEFT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_DPAD_LEFT))
        assertEquals(NvTvAction.DPAD_RIGHT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_DPAD_RIGHT))

        // Select aliases
        assertEquals(NvTvAction.SELECT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_DPAD_CENTER))
        assertEquals(NvTvAction.SELECT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_ENTER))
        assertEquals(NvTvAction.SELECT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_NUMPAD_ENTER))
        assertEquals(NvTvAction.SELECT, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_BUTTON_A))

        // Back aliases
        assertEquals(NvTvAction.BACK, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_BACK))
        assertEquals(NvTvAction.BACK, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_ESCAPE))
        assertEquals(NvTvAction.BACK, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_BUTTON_B))

        // Media & channel keys
        assertEquals(NvTvAction.PLAY_PAUSE, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_MEDIA_PLAY_PAUSE))
        assertEquals(NvTvAction.MENU, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_MENU))
        assertEquals(NvTvAction.CHANNEL_UP, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_CHANNEL_UP))
        assertEquals(NvTvAction.CHANNEL_DOWN, NvTvKeyMapper.mapKeyCode(NvTvKeyMapper.KEYCODE_CHANNEL_DOWN))

        // Unmapped keycodes return null
        assertNull(NvTvKeyMapper.mapKeyCode(0))
        assertNull(NvTvKeyMapper.mapKeyCode(29)) // KEYCODE_A
        assertNull(NvTvKeyMapper.mapKeyCode(-1))

        // Action code roundtrip & directional helper
        for (action in NvTvAction.entries) {
            assertEquals(action, NvTvAction.fromCode(action.code))
        }
        assertNull(NvTvAction.fromCode(999))
        assertTrue(NvTvKeyMapper.isDirectional(NvTvAction.DPAD_UP))
        assertTrue(NvTvKeyMapper.isDirectional(NvTvAction.DPAD_DOWN))
        assertTrue(NvTvKeyMapper.isDirectional(NvTvAction.DPAD_LEFT))
        assertTrue(NvTvKeyMapper.isDirectional(NvTvAction.DPAD_RIGHT))
        assertFalse(NvTvKeyMapper.isDirectional(NvTvAction.SELECT))
        assertFalse(NvTvKeyMapper.isDirectional(NvTvAction.BACK))
    }

    @Test
    fun typedKeyDownEncodingAndEventRingRoundtripMatchRustWireLayoutByteForByte() {
        val bridge = NvTvInputBridge()
        val ringBytes = bridge.encodeKeyDownToRing(
            surfaceId = 3,
            nodeId = 42,
            keyCode = NvTvKeyMapper.KEYCODE_DPAD_RIGHT,
            timestampUs = 0x0011223344556677L,
            meta = true,
            ctrl = false,
            shift = true,
            alt = true,
        )
        assertNotNull(ringBytes)
        val encoded = ringBytes!!

        val decodedEvents = NvTvEventRingWire.decode(encoded)
        assertEquals(1, decodedEvents.size)
        val evt = decodedEvents[0]
        assertEquals(3, evt.surfaceId)
        assertEquals(42, evt.nodeId)
        assertEquals(0x0011223344556677L, evt.timestampUs)
        assertEquals("ArrowRight", evt.key)
        assertEquals("ArrowRight", evt.code)
        assertEquals(NvTvKeyMapper.KEYCODE_DPAD_RIGHT, evt.keyCode)
        assertTrue(evt.meta)
        assertFalse(evt.ctrl)
        assertTrue(evt.shift)
        assertTrue(evt.alt)
        assertFalse(evt.repeat)

        // Verify little-endian NV0V v2 envelope bytes directly
        val buf = ByteBuffer.wrap(encoded).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals('N'.code.toByte(), buf.get())
        assertEquals('V'.code.toByte(), buf.get())
        assertEquals('E'.code.toByte(), buf.get())
        assertEquals('V'.code.toByte(), buf.get())
        assertEquals(2.toShort(), buf.short)
        assertEquals(1, buf.int) // event_count
        assertEquals("ArrowRight".length, buf.int) // bytes_len (code in arena; key inlined)
        assertEquals(0x0011223344556677L, buf.long) // timestamp
        assertEquals(NvTvEventRingWire.TABLE_INTERACTION, buf.long) // table
        assertEquals(3, buf.int) // surface
        assertEquals(42, buf.int) // node
        assertEquals(NvTvEventRingWire.EVENT_ID_KEY_DOWN, buf.int) // event
        val flags = buf.int
        assertEquals(
            NvTvEventRingWire.KEY_MOD_META or NvTvEventRingWire.KEY_MOD_SHIFT or NvTvEventRingWire.KEY_MOD_ALT,
            flags and 0x1F,
        )
        assertTrue((flags and NvTvEventRingWire.FLAG_INLINE_KEY_UTF8) != 0)
        assertEquals(NvTvKeyMapper.KEYCODE_DPAD_RIGHT, buf.int)

        // Malformed EventRing rejected strictly
        assertThrows(IllegalArgumentException::class.java) { NvTvEventRingWire.decode(byteArrayOf(1, 0)) }
        assertThrows(IllegalArgumentException::class.java) {
            NvTvEventRingWire.decode(encoded + byteArrayOf(0x00))
        }
        // Conflicting INLINE_KEY_UTF8 | KEY_SPLIT_BYTES rejected
        val conflicting = encoded.copyOf()
        ByteBuffer.wrap(conflicting).order(ByteOrder.LITTLE_ENDIAN)
            .putInt(14 + 28, NvTvEventRingWire.FLAG_INLINE_KEY_UTF8 or NvTvEventRingWire.FLAG_KEY_SPLIT_BYTES)
        assertThrows(IllegalArgumentException::class.java) { NvTvEventRingWire.decode(conflicting) }
        // Invalid UTF-8 in code arena rejected strictly
        val badUtf8 = encoded.copyOf()
        badUtf8[badUtf8.size - 2] = 0xFF.toByte()
        badUtf8[badUtf8.size - 1] = 0xFE.toByte()
        assertThrows(IllegalArgumentException::class.java) { NvTvEventRingWire.decode(badUtf8) }
    }

    @Test
    fun repeatKeyThrottlingFiltersRapidRepeatsAndAllowsFreshPresses() {
        val bridge = NvTvInputBridge(repeatThrottleUs = 100_000L)

        // Initial press (repeatCount = 0) always accepted
        val first = bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 0, timestampUs = 1_000_000L)
        assertNotNull(first)

        // Rapid repeats within 100ms throttled
        assertNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 1, timestampUs = 1_030_000L))
        assertNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 2, timestampUs = 1_099_999L))

        // Repeat on a different action is independent and accepted
        assertNotNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_RIGHT, repeatCount = 1, timestampUs = 1_050_000L))

        // Repeat at exact 100ms boundary accepted
        val afterWindow = bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 3, timestampUs = 1_100_000L)
        assertNotNull(afterWindow)

        // Next rapid repeat after 1_100_000L is throttled again
        assertNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 4, timestampUs = 1_150_000L))

        // Fresh press (repeatCount = 0) bypasses repeat throttle immediately
        assertNotNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 0, timestampUs = 1_160_000L))

        // Reset clears throttle state
        bridge.resetThrottle()
        assertNotNull(bridge.onKeyDown(1, 10, NvTvKeyMapper.KEYCODE_DPAD_DOWN, repeatCount = 1, timestampUs = 1_165_000L))

        // Batch encoding multiple TV actions into one EventRing
        val batch = bridge.encodeBatchToRing(
            listOf(
                bridge.encodeAction(1, 5, NvTvAction.SELECT, timestampUs = 10L),
                bridge.encodeAction(1, 5, NvTvAction.BACK, timestampUs = 20L),
                bridge.encodeAction(1, 5, NvTvAction.PLAY_PAUSE, timestampUs = 30L),
            ),
        )
        val decoded = NvTvEventRingWire.decode(batch)
        assertEquals(3, decoded.size)
        assertEquals("Select", decoded[0].key)
        assertEquals("Back", decoded[1].key)
        assertEquals("MediaPlayPause", decoded[2].key)
    }

    @Test
    fun computesStandardFivePercentTvOverscanSafeAreaInsets() {
        val standard = NvTvOverscanInsets.STANDARD_1080P
        assertEquals(48f, standard.leftDp, 1e-4f)
        assertEquals(48f, standard.rightDp, 1e-4f)
        assertEquals(27f, standard.topDp, 1e-4f)
        assertEquals(27f, standard.bottomDp, 1e-4f)
        assertEquals(864f, standard.safeWidthDp(960f), 1e-4f)
        assertEquals(486f, standard.safeHeightDp(540f), 1e-4f)

        val from1080p = NvTvOverscanInsets.forViewportPx(1920, 1080, density = 2.0f)
        assertEquals(standard, from1080p)

        val from4k = NvTvOverscanInsets.forViewportPx(3840, 2160, density = 4.0f)
        assertEquals(standard, from4k)

        val invalid = NvTvOverscanInsets.forViewportDp(Float.NaN, -100f)
        assertEquals(0f, invalid.leftDp, 1e-4f)
        assertEquals(0f, invalid.topDp, 1e-4f)
    }

    @Test
    fun detectsAndroidTvLeanbackAndFireTvEnvironmentsDeterministically() {
        assertFalse(NvTvEnvironmentDetector.isTvEnvironment(NvTvEnvironmentSignals()))

        assertTrue(
            NvTvEnvironmentDetector.isTvEnvironment(
                NvTvEnvironmentSignals(hasLeanbackFeature = true),
            ),
        )
        assertTrue(
            NvTvEnvironmentDetector.isTvEnvironment(
                NvTvEnvironmentSignals(hasLeanbackOnlyFeature = true),
            ),
        )
        assertTrue(NvTvEnvironmentDetector.isTelevisionUiMode(0x20 or 0x04))
        assertFalse(NvTvEnvironmentDetector.isTelevisionUiMode(0x20 or 0x01))
        assertTrue(
            NvTvEnvironmentDetector.isTvEnvironment(
                NvTvEnvironmentSignals(uiMode = 0x24),
            ),
        )
        assertTrue(
            NvTvEnvironmentDetector.isTvEnvironment(
                NvTvEnvironmentSignals(manufacturer = "Amazon", model = "AFTKA"),
            ),
        )
        assertFalse(
            NvTvEnvironmentDetector.isTvEnvironment(
                NvTvEnvironmentSignals(manufacturer = "Amazon", model = "KFTRWI"),
            ),
        )
    }
}
