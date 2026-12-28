package com.tkshare.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VideoSizesTest {
    @Test fun keepsTheScreensShape() {
        for ((w, h) in listOf(720 to 1612, 1080 to 2400, 1440 to 3200, 1080 to 1920, 1600 to 2560, 1812 to 2176)) {
            val upright = videoSizes(w, h)
            for ((a, b) in upright) {
                assertTrue("$a x $b", a % 16 == 0 && b % 16 == 0 && a in 16..w && b in 16..minOf(h, 2304))
                assertEquals("$w x $h as $a x $b", h.toDouble() / w, b.toDouble() / a, 0.04)
            }
            assertEquals(upright.map { it.second to it.first }, videoSizes(h, w))
        }
        assertEquals(720 to 1600, videoSizes(720, 1612).first())
    }
}
