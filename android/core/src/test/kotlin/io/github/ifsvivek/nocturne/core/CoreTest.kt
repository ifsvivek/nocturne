// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import kotlin.concurrent.thread
import kotlin.math.abs

class CoreTest {
    @Test
    fun addressesAreTriedInOrder() {
        assertEquals(listOf("https://nas.lan:8099", "http://nas.lan:8099", "https://nas.lan", "http://nas.lan"), candidates(" nas.lan/ "))
        assertEquals(listOf("https://10.0.0.2:18099", "http://10.0.0.2:18099"), candidates("10.0.0.2:18099"))
        assertEquals(listOf("http://10.0.0.2:8096"), candidates("HTTP://10.0.0.2:8096"))
        assertEquals(listOf("https://media.example.org:8099/tv", "https://media.example.org/tv"), candidates("https://media.example.org/tv"))
        assertEquals("http://[fd00::1]:8099", candidates("[fd00::1]")[1])
        assertEquals(emptyList<String>(), candidates("  "))
        assertEquals(emptyList<String>(), candidates("ftp://x"))
    }

    private fun ep(id: String, season: Int, n: Int) = Item(id = id, type = "Episode", parentIndex = season, index = n)

    @Test
    fun theNextEpisodeSkipsSpecials() {
        val all = listOf(ep("s", 0, 1), ep("a", 1, 1), ep("b", 1, 2), ep("c", 2, 1))
        assertEquals("b", nextEpisode(all, all[1])?.id)
        assertEquals("c", nextEpisode(all, all[2])?.id)
        assertNull(nextEpisode(all, all[3]))
        assertNull("a special is not followed by the first season", nextEpisode(all, all[0]))
        assertNull(nextEpisode(all, ep("x", 1, 1)))
    }

    @Test
    fun aSeasonHasItsEpisodesWhateverTheirIds() {
        val all = listOf(ep("s", 0, 1), ep("a", 1, 1), ep("b", 1, 2)).map { it.copy(seasonId = "another id") } + Item(id = "x", type = "Episode", seasonId = "s1")
        assertEquals(listOf("s"), episodesOf(Item(id = "s0", index = 0), all).map { it.id })
        assertEquals("one without a number goes by the id", listOf("a", "b", "x"), episodesOf(Item(id = "s1", index = 1), all).map { it.id })
        assertEquals(all, episodesOf(null, all))
    }

    @Test
    fun theCountdownStartsWithTheCreditsOrNearTheEnd() {
        val outro = listOf(Segment("Outro", 900_000 * TICKS_PER_MS, 1_000_000 * TICKS_PER_MS))
        assertNull(nextCountdown(899_000, 1_000_000, outro))
        assertEquals(100, nextCountdown(900_000, 1_000_000, outro))
        assertNull(nextCountdown(979_000, 1_000_000, emptyList()))
        assertEquals(20, nextCountdown(980_000, 1_000_000, emptyList()))
        assertEquals("a short clip shows it for its last quarter", 2, nextCountdown(6_500, 8_000, emptyList()))
        assertNull("credits marked in the first half are no credits", nextCountdown(100_000, 1_000_000, listOf(Segment("Outro", 0, 5))))
        assertNull(nextCountdown(0, 0, emptyList()))
    }

    @Test
    fun resumeIgnoresTheVeryStartAndTheVeryEnd() {
        fun at(ms: Long, played: Boolean = false) = resumeMs(Item(runTimeTicks = 100_000 * TICKS_PER_MS, userData = UserData(ms * TICKS_PER_MS, played = played)))
        assertEquals(0, at(1_000))
        assertEquals(50_000, at(50_000))
        assertEquals(0, at(96_000))
        assertEquals(0, at(50_000, played = true))
    }

    @Test
    fun timesRead() {
        assertEquals("0:05", formatTime(5_400))
        assertEquals("1:01:01", formatTime(3_661_000))
        assertEquals("1 h 30 min", formatRuntime(5_400_000 * TICKS_PER_MS))
        assertEquals("12 s", formatRuntime(12_000 * TICKS_PER_MS))
    }

    /** The example hash of blurha.sh; the averages come from its DC value. */
    @Test
    fun blurhashDecodes() {
        val px = blurhash("LEHV6nWB2yk8pyo0adR*.7kCMdnj", 32, 32)!!
        assertEquals(1024, px.size)
        val dc = "HV6n".fold(0) { a, c -> a * 83 + "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".indexOf(c) }
        val red = px.map { it shr 16 and 255 }.average()
        assertTrue("$red", abs(red - (dc shr 16 and 255)) < 20)
        assertNull(blurhash("LEHV6nWB2yk8pyo0adR*.7kCMdn", 4, 4))
        assertNull(blurhash("no blur hash", 4, 4))
        assertNull(blurhash("", 4, 4))
    }

    @Test
    fun discoveryReadsAnswersAndIgnoresNoise() {
        val lo = InetAddress.getLoopbackAddress()
        DatagramSocket(0, lo).use { srv ->
            thread(isDaemon = true) {
                val p = DatagramPacket(ByteArray(100), 100)
                srv.receive(p)
                assertEquals("Who is JellyfinServer?", String(p.data, 0, p.length))
                for (m in listOf("junk", """{"Address":"no url","Id":"b"}""", """{"Address":"http://10.0.0.9:8099","Id":"abc","Name":"NOCTURNE","EndpointAddress":null}"""))
                    srv.send(DatagramPacket(m.toByteArray(), m.length, p.address, p.port))
            }
            val f = discover(500, lo, srv.localPort)
            assertEquals(listOf(Found("http://10.0.0.9:8099", "abc", "NOCTURNE")), f)
        }
    }

    @Test
    fun aWrongShapeDoesNotCrashOnNulls() {
        val i = lenientJson.decodeFromString<Item>("""{"Id":"a","Name":null,"UserData":null,"People":null,"Unknown":{"x":[1]},"ImageBlurHashes":{"Primary":{"local":"h"}}}""")
        assertEquals("", i.name)
        assertNotNull(i.userData)
    }
}
