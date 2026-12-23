// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** A server sends more, and sometimes less, than the API document says: unknown fields are ignored and every field here has a default. */
val lenientJson = Json {
    ignoreUnknownKeys = true
    coerceInputValues = true
    explicitNulls = false
    isLenient = true
    encodeDefaults = true
}

const val TICKS_PER_MS = 10_000L

@Serializable
data class PublicInfo(
    @SerialName("Id") val id: String = "",
    @SerialName("ServerName") val name: String = "",
    @SerialName("Version") val version: String = "",
)

@Serializable
data class User(@SerialName("Id") val id: String = "", @SerialName("Name") val name: String = "")

@Serializable
data class AuthResult(
    @SerialName("User") val user: User = User(),
    @SerialName("AccessToken") val token: String = "",
    @SerialName("ServerId") val serverId: String = "",
)

@Serializable
data class QuickConnect(
    @SerialName("Authenticated") val approved: Boolean = false,
    @SerialName("Secret") val secret: String = "",
    @SerialName("Code") val code: String = "",
)

@Serializable
data class UserData(
    @SerialName("PlaybackPositionTicks") val positionTicks: Long = 0,
    @SerialName("PlayedPercentage") val percent: Double? = null,
    @SerialName("Played") val played: Boolean = false,
    @SerialName("IsFavorite") val favourite: Boolean = false,
    @SerialName("UnplayedItemCount") val unplayed: Int? = null,
)

@Serializable
data class Person(
    @SerialName("Id") val id: String = "",
    @SerialName("Name") val name: String = "",
    @SerialName("Role") val role: String? = null,
    @SerialName("Type") val type: String = "",
    @SerialName("PrimaryImageTag") val imageTag: String? = null,
)

@Serializable
data class Chapter(@SerialName("StartPositionTicks") val startTicks: Long = 0, @SerialName("Name") val name: String? = null)

@Serializable
data class Stream(
    @SerialName("Index") val index: Int = 0,
    @SerialName("Type") val type: String = "",
    @SerialName("Codec") val codec: String? = null,
    @SerialName("Language") val language: String? = null,
    @SerialName("DisplayTitle") val displayTitle: String? = null,
    @SerialName("Title") val title: String? = null,
    @SerialName("IsDefault") val isDefault: Boolean = false,
    @SerialName("IsForced") val isForced: Boolean = false,
    @SerialName("IsExternal") val isExternal: Boolean = false,
    @SerialName("DeliveryUrl") val deliveryUrl: String? = null,
    @SerialName("Width") val width: Int? = null,
    @SerialName("Height") val height: Int? = null,
    @SerialName("Channels") val channels: Int? = null,
) {
    val label: String get() = displayTitle ?: title ?: language ?: "$type $index"
}

/** `TranscodingUrl` is left out on purpose: NOCTURNE plays files as they are, so the app has no way to follow one. */
@Serializable
data class MediaSource(
    @SerialName("Id") val id: String = "",
    @SerialName("Name") val name: String? = null,
    @SerialName("Container") val container: String? = null,
    @SerialName("Size") val size: Long? = null,
    @SerialName("Bitrate") val bitrate: Long? = null,
    @SerialName("RunTimeTicks") val runTimeTicks: Long? = null,
    @SerialName("MediaStreams") val streams: List<Stream> = emptyList(),
) {
    val video get() = streams.firstOrNull { it.type == "Video" }
    val audio get() = streams.filter { it.type == "Audio" }
    val subtitles get() = streams.filter { it.type == "Subtitle" }
}

@Serializable
data class Item(
    @SerialName("Id") val id: String = "",
    @SerialName("Name") val name: String = "",
    @SerialName("Type") val type: String = "",
    @SerialName("CollectionType") val collectionType: String? = null,
    @SerialName("PlaylistItemId") val playlistItemId: String? = null,
    @SerialName("SeriesId") val seriesId: String? = null,
    @SerialName("SeriesName") val seriesName: String? = null,
    @SerialName("SeasonId") val seasonId: String? = null,
    @SerialName("IndexNumber") val index: Int? = null,
    @SerialName("ParentIndexNumber") val parentIndex: Int? = null,
    @SerialName("ProductionYear") val year: Int? = null,
    @SerialName("Overview") val overview: String? = null,
    @SerialName("Taglines") val taglines: List<String> = emptyList(),
    @SerialName("Genres") val genres: List<String> = emptyList(),
    @SerialName("OfficialRating") val officialRating: String? = null,
    @SerialName("CommunityRating") val rating: Double? = null,
    @SerialName("RunTimeTicks") val runTimeTicks: Long? = null,
    @SerialName("ChildCount") val childCount: Int? = null,
    /** Files a film is split over; the ones after the first are asked for with [Client.parts]. */
    @SerialName("PartCount") val partCount: Int? = null,
    @SerialName("ImageTags") val imageTags: Map<String, String?> = emptyMap(),
    @SerialName("BackdropImageTags") val backdropTags: List<String> = emptyList(),
    @SerialName("ImageBlurHashes") val blurHashes: Map<String, Map<String, String?>?> = emptyMap(),
    @SerialName("ParentBackdropItemId") val parentBackdropId: String? = null,
    @SerialName("ParentBackdropImageTags") val parentBackdropTags: List<String> = emptyList(),
    @SerialName("SeriesPrimaryImageTag") val seriesPrimaryTag: String? = null,
    @SerialName("UserData") val userData: UserData = UserData(),
    @SerialName("People") val people: List<Person> = emptyList(),
    @SerialName("Chapters") val chapters: List<Chapter> = emptyList(),
    @SerialName("MediaSources") val sources: List<MediaSource> = emptyList(),
) {
    val isPlayable get() = type in setOf("Movie", "Episode", "Video", "Trailer", "MusicVideo")

    /** `S1 E2`, for an episode with numbers. */
    val episodeCode get() = if (type == "Episode" && index != null) "S${parentIndex ?: 1} E$index" else null

    /** Watched share, 0 to 1; 0 when there is nothing to resume. */
    val progress: Float
        get() {
            val total = runTimeTicks ?: 0
            return if (total <= 0 || userData.positionTicks <= 0) 0f else (userData.positionTicks.toDouble() / total).toFloat().coerceIn(0f, 1f)
        }
}

@Serializable
data class ItemList(@SerialName("Items") val items: List<Item> = emptyList(), @SerialName("TotalRecordCount") val total: Int = 0)

@Serializable
data class PlaybackInfo(
    @SerialName("MediaSources") val sources: List<MediaSource> = emptyList(),
    @SerialName("PlaySessionId") val sessionId: String? = null,
)

@Serializable
data class Segment(
    @SerialName("Type") val type: String = "",
    @SerialName("StartTicks") val startTicks: Long = 0,
    @SerialName("EndTicks") val endTicks: Long = 0,
) {
    val isIntro get() = type == "Intro" || type == "Recap"
    val isOutro get() = type == "Outro"
    operator fun contains(ms: Long) = ms * TICKS_PER_MS in startTicks until endTicks
}

@Serializable
data class SegmentList(@SerialName("Items") val items: List<Segment> = emptyList())

@Serializable
internal data class Created(@SerialName("Id") val id: String = "")
