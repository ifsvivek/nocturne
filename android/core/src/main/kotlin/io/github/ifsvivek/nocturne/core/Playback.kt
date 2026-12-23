// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

const val UNSUPPORTED = "This format is not supported on this device"

/** What the player opens. Whether the device decodes it is found out by trying (the message is [UNSUPPORTED]): the server never converts anything. */
fun playbackInfoBody(userId: String, sourceId: String?): JsonObject = buildJsonObject {
    put("UserId", userId)
    sourceId?.let { put("MediaSourceId", it) }
    put("EnableDirectPlay", true)
    put("EnableDirectStream", true)
    put("EnableTranscoding", false)
    putJsonObject("DeviceProfile") {
        put("Name", "NOCTURNE Android")
        putJsonArray("DirectPlayProfiles") {
            addJsonObject {
                put("Type", "Video")
                put("Container", "mp4,m4v,mov,mkv,webm,ts,m2ts,mpegts,avi,flv,ogv,3gp")
            }
            addJsonObject { put("Type", "Audio") }
        }
        putJsonArray("TranscodingProfiles") {}
        putJsonArray("SubtitleProfiles") {
            for ((format, method) in listOf("vtt" to "External", "srt" to "External", "ass" to "External", "subrip" to "Embed", "ass" to "Embed", "ssa" to "Embed", "pgssub" to "Embed", "dvdsub" to "Embed", "dvbsub" to "Embed")) {
                addJsonObject {
                    put("Format", format)
                    put("Method", method)
                }
            }
        }
    }
}

/** The body of the `/Sessions/Playing` reports. */
fun reportBody(itemId: String, sourceId: String?, sessionId: String?, positionMs: Long, paused: Boolean): JsonObject = buildJsonObject {
    put("ItemId", itemId)
    sourceId?.let { put("MediaSourceId", it) }
    sessionId?.let { put("PlaySessionId", it) }
    put("PositionTicks", positionMs.coerceAtLeast(0) * TICKS_PER_MS)
    put("IsPaused", paused)
    put("CanSeek", true)
    put("PlayMethod", "DirectPlay")
}

/** Where to start: a saved position, unless so little or so much was watched that starting over is what people mean. */
fun resumeMs(item: Item): Long {
    val ms = item.userData.positionTicks / TICKS_PER_MS
    val total = (item.runTimeTicks ?: 0) / TICKS_PER_MS
    return if (item.userData.played || ms < 2_000 || (total > 0 && ms >= total * 95 / 100)) 0 else ms
}

/** Seconds until the next episode starts by itself, or null while the prompt should not show. It shows from the start of the credits, else for the last [windowMs]. */
fun nextCountdown(positionMs: Long, durationMs: Long, segments: List<Segment>, windowMs: Long = 20_000): Int? {
    if (durationMs <= 0 || positionMs < durationMs / 2) return null
    val outro = segments.firstOrNull { it.isOutro }?.let { it.startTicks / TICKS_PER_MS }?.takeIf { it > durationMs / 2 }
    val from = minOf(outro ?: Long.MAX_VALUE, durationMs - windowMs.coerceAtMost(durationMs / 4))
    return if (positionMs < from) null else ((durationMs - positionMs + 999) / 1000).toInt().coerceAtLeast(0)
}

/** The episode after [current] in a show's list, which is in order; specials (season 0) never follow a normal episode. */
fun nextEpisode(all: List<Item>, current: Item): Item? {
    val i = all.indexOfFirst { it.id == current.id }
    if (i < 0) return null
    return all.drop(i + 1).firstOrNull { (it.parentIndex == 0) == (current.parentIndex == 0) }
}

/** The episodes of [season]. By its number first: a gateway that has just read its library can name one season by two ids. */
fun episodesOf(season: Item?, all: List<Item>): List<Item> =
    if (season == null) all else all.filter { if (season.index != null && it.parentIndex != null) it.parentIndex == season.index else it.seasonId == season.id }

fun formatTime(ms: Long): String {
    val s = ms.coerceAtLeast(0) / 1000
    return if (s >= 3600) "%d:%02d:%02d".format(s / 3600, s / 60 % 60, s % 60) else "%d:%02d".format(s / 60, s % 60)
}

fun formatRuntime(ticks: Long): String {
    val min = (ticks / TICKS_PER_MS / 1000 + 30) / 60
    return when {
        min >= 60 -> "${min / 60} h ${min % 60} min"
        min > 0 -> "$min min"
        else -> "${ticks / TICKS_PER_MS / 1000} s"
    }
}
