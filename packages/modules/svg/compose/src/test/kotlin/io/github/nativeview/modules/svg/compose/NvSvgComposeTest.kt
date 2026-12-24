package io.github.nativeview.modules.svg.compose

import io.github.nativeview.modules.svg.SvgFixture
import io.github.nativeview.modules.svg.generated.NvSvgPicture
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class NvSvgComposeTest {
    @Test
    fun painterAndFixtureValidateCleanly() {
        val bytes = SvgFixture.picture
        assertTrue(bytes.isNotEmpty())
        assertNull(NvSvgPicture.validate(bytes))
        val painter = NvSvgPainter()
        assertNotNull(painter)
    }
}
