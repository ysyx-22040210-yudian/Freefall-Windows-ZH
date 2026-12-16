package io.github.colonelpanic8.freefall.skydive

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.webrtc.RTCStats
import org.webrtc.RTCStatsReport
import java.math.BigInteger

class SkydiveMediaStatsTest {
    @Test
    fun `only outbound streams and the audio source count`() {
        val items =
            listOf(
                RTCStats(0, "outbound-rtp", "v1", mapOf("kind" to "video", "framesSent" to 9L)),
                RTCStats(0, "outbound-rtp", "v2", mapOf("kind" to "video", "framesSent" to 2)),
                RTCStats(0, "outbound-rtp", "a", mapOf("kind" to "audio", "packetsSent" to BigInteger.TEN)),
                RTCStats(0, "media-source", "mic", mapOf("kind" to "audio", "totalAudioEnergy" to 0.24)),
                RTCStats(0, "remote-outbound-rtp", "other", mapOf("kind" to "audio", "packetsSent" to 999L)),
            )
        val stats = SkydiveMediaStats.from(RTCStatsReport(0, items.associateBy { it.id }))
        assertEquals(SkydiveMediaStats(11, 10, true), stats)
        assertNull(stats.problem(listening = true, localSignal = false))
    }

    @Test
    fun `new microphone samples override stale silence and missing stats cannot prove failure`() {
        val silence = SkydiveMediaStats(5, 10, false)
        assertEquals("No microphone signal", silence.problem(listening = true, localSignal = false))
        assertNull(silence.problem(listening = true, localSignal = true))
        assertNull(SkydiveMediaStats.from(RTCStatsReport(0, emptyMap())).problem(listening = true, localSignal = false))
        val noAudio = silence.copy(sentAudioPackets = 0)
        assertNull(noAudio.problem(listening = false, localSignal = false))
        assertEquals("No audio sent", noAudio.problem(listening = true, localSignal = true))
        assertEquals("No video sent", noAudio.copy(sentFrames = 0).problem(listening = false, localSignal = false))
    }
}
