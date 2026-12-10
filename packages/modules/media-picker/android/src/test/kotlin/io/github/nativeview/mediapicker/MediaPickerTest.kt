package io.github.nativeview.mediapicker

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MediaPickerTest {
    @Test
    fun constantsMatchSpecDiscriminants() {
        assertEquals(1, MediaPickerIntents.FILTER_IMAGES)
        assertEquals(2, MediaPickerIntents.FILTER_VIDEOS)
        assertEquals(3, MediaPickerIntents.FILTER_IMAGES_AND_VIDEOS)
        assertEquals(4, MediaPickerIntents.FILTER_LIVE_PHOTOS)
        assertEquals(1, MediaPickerIntents.CAPTURE_PHOTO)
        assertEquals(2, MediaPickerIntents.CAPTURE_VIDEO)
        assertEquals(0, MediaPickerIntents.FACING_UNSPECIFIED)
        assertEquals(1, MediaPickerIntents.FACING_BACK)
        assertEquals(2, MediaPickerIntents.FACING_FRONT)
    }

    @Test
    fun sessionConfigHoldsExpectedValues() {
        val cfg = EmbeddedPhotoPickerRegistry.SessionConfig(
            filter = MediaPickerIntents.FILTER_IMAGES,
            maxSelection = 5,
            orderedSelection = true,
            continuousSelection = true,
            accentColorRgba = 0x0A84FFFF,
        )
        assertEquals(5, cfg.maxSelection)
        assertTrue(cfg.orderedSelection)
        assertTrue(cfg.continuousSelection)
        assertFalse(cfg.maxSelection == 0)
    }
}
