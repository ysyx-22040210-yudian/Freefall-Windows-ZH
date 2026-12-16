package io.github.colonelpanic8.freefall.skydive

import java.nio.ByteBuffer
import kotlin.math.abs

/** Row prefix sums of contrasting edges to place overlay labels over quiet screen regions. */
internal class ScreenDetail(
    private val display: SkydiveDisplay,
    luma: ByteBuffer,
    stride: Int,
) {
    private val columns = display.width / STEP
    private val rows = display.height / STEP
    private val edges = ShortArray((columns + 1) * rows)

    init {
        val above = IntArray(columns)
        for (row in 0 until rows) {
            var previous = 0
            var count = 0
            var offset = luma.position() + (row * STEP + STEP / 2) * stride + STEP / 2
            for (column in 0 until columns) {
                val value = luma.get(offset).toInt() and 255
                if ((column > 0 && abs(value - previous) >= CONTRAST) ||
                    (row > 0 && abs(value - above[column]) >= CONTRAST)
                ) {
                    count++
                }
                edges[row * (columns + 1) + column + 1] = count.toShort()
                above[column] = value
                previous = value
                offset += STEP
            }
        }
    }

    /** Bounds are in physical display pixels, with exclusive right and bottom edges. */
    fun count(
        left: Int,
        top: Int,
        right: Int,
        bottom: Int,
    ): Int {
        val w = display.screenWidth
        val h = display.screenHeight
        val x0 = left.coerceIn(0, w) * columns / w
        val x1 = (right.coerceIn(0, w) * columns + w - 1) / w
        val y0 = top.coerceIn(0, h) * rows / h
        val y1 = (bottom.coerceIn(0, h) * rows + h - 1) / h
        var total = 0
        for (row in y0 until y1) {
            val start = row * (columns + 1)
            total += edges[start + x1] - edges[start + x0]
        }
        return total
    }

    private companion object {
        const val STEP = 4
        const val CONTRAST = 32
    }
}
