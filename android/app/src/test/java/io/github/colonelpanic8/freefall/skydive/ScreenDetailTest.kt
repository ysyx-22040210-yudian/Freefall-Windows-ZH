package io.github.colonelpanic8.freefall.skydive

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer

class ScreenDetailTest {
    @Test
    fun `contrast stays local in screen coordinates after the padded video buffer is released`() {
        val display = SkydiveDisplay(128, 80, 320, 240)
        val stride = 144
        val offset = 11
        val image = ByteArray(stride * display.height + offset)
        for (y in 24 until 56) {
            val row = offset + y * stride
            image.fill(220.toByte(), row + 84, row + 108)
        }
        val luma = ByteBuffer.wrap(image).apply { position(offset) }
        val detail = ScreenDetail(display, luma, stride)
        assertEquals(offset, luma.position())
        image.fill(0)
        assertTrue(detail.count(190, 55, 300, 190) > 0)
        assertEquals(0, detail.count(0, 0, 190, 240))
        assertEquals(0, detail.count(190, 190, 320, 240))
        assertEquals(detail.count(190, 55, 300, 190), detail.count(0, 0, 320, 240))
    }

    @Test
    fun `gentle shading does not count as text`() {
        val display = SkydiveDisplay(160, 240, 1008, 2244)
        val gradient = ByteArray(160 * 240) { i -> (i / 160).toByte() }
        assertEquals(0, ScreenDetail(display, ByteBuffer.wrap(gradient), 160).count(0, 0, 1008, 2244))
    }
}
