// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.graphics.Color as AColor
import android.content.pm.ActivityInfo
import android.media.AudioManager
import android.view.KeyEvent
import android.view.accessibility.CaptioningManager
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.displayCutoutPadding
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableLongState
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.nativeKeyCode
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.net.toUri
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.HttpDataSource
import androidx.media3.datasource.okhttp.OkHttpDataSource
import androidx.media3.exoplayer.ExoPlaybackException
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.upstream.DefaultLoadErrorHandlingPolicy
import androidx.media3.exoplayer.upstream.LoadErrorHandlingPolicy
import androidx.media3.session.MediaSession
import androidx.media3.ui.CaptionStyleCompat
import androidx.media3.ui.PlayerView
import io.github.ifsvivek.nocturne.core.Chapter
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.HttpError
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.MediaSource
import io.github.ifsvivek.nocturne.core.Segment
import io.github.ifsvivek.nocturne.core.Stream
import io.github.ifsvivek.nocturne.core.TICKS_PER_MS
import io.github.ifsvivek.nocturne.core.UNSUPPORTED
import io.github.ifsvivek.nocturne.core.formatTime
import io.github.ifsvivek.nocturne.core.nextCountdown
import io.github.ifsvivek.nocturne.core.nextEpisode
import io.github.ifsvivek.nocturne.core.reportBody
import io.github.ifsvivek.nocturne.core.resumeMs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay

private const val SEEK_MS = 10_000L
private const val REPORT_MS = 10_000L
private const val HIDE_MS = 4_000L

private class Session(val source: MediaSource, val id: String?, val segments: List<Segment>, val chapters: List<Chapter>, val next: Item?, val rest: List<Item>)

/** Why nothing plays; [again]: trying once more may help. */
private class Failure(val text: String, val again: Boolean)

/** The decoder failed although the device handles the format, so the film is not to blame. */
@OptIn(UnstableApi::class)
private fun decoderLost(e: PlaybackException) = e is ExoPlaybackException && e.type == ExoPlaybackException.TYPE_RENDERER && e.rendererFormatSupport == C.FORMAT_HANDLED &&
    e.errorCode in setOf(PlaybackException.ERROR_CODE_DECODER_INIT_FAILED, PlaybackException.ERROR_CODE_DECODING_FAILED, PlaybackException.ERROR_CODE_DECODING_RESOURCES_RECLAIMED)

/** Six tries over some 15 s ride out a server that restarts or a Wi-Fi that changes; an answer that will not change is not asked for again. */
@OptIn(UnstableApi::class)
private object Patience : DefaultLoadErrorHandlingPolicy(6) {
    override fun getRetryDelayMsFor(i: LoadErrorHandlingPolicy.LoadErrorInfo): Long =
        if (refusal(i.exception).let { it in 400..499 && it != 429 }) C.TIME_UNSET else super.getRetryDelayMsFor(i)
}

/** The HTTP status that ended a load, or 0. */
@OptIn(UnstableApi::class)
private fun refusal(e: Throwable?): Int = generateSequence(e) { it.cause }.take(8).filterIsInstance<HttpDataSource.InvalidResponseCodeException>().firstOrNull()?.responseCode ?: 0

private suspend fun prepare(c: Client, s: Screen.Player): Session = coroutineScope {
    // Only the file is needed to play; segments, chapters and the next episode are extras that may fail.
    val segments = async { runCatching { c.segments(s.item.id) }.getOrDefault(emptyList()) }
    val full = async { runCatching { c.item(s.item.id) }.getOrNull() }
    val next = async { s.item.seriesId?.let { id -> runCatching { nextEpisode(c.episodes(id), s.item) }.getOrNull() } }
    val info = c.playbackInfo(s.item.id, s.sourceId)
    val source = info.sources.firstOrNull { it.id == s.sourceId } ?: info.sources.first()
    val rest = s.rest ?: if ((full.await()?.partCount ?: 1) > 1) runCatching { c.parts(s.item.id) }.getOrDefault(emptyList()) else emptyList()
    Session(source, info.sessionId, segments.await(), full.await()?.chapters.orEmpty(), next.await(), rest)
}

private fun mime(url: String) = when (url.substringAfterLast('.').lowercase()) {
    "srt" -> MimeTypes.APPLICATION_SUBRIP
    "ass", "ssa" -> MimeTypes.TEXT_SSA
    else -> MimeTypes.TEXT_VTT
}

/** The file with the subtitle files that lie next to it. Subtitles inside the file are read by the player itself. */
private fun mediaItem(c: Client, item: Item, source: MediaSource): MediaItem = MediaItem.Builder()
    .setUri(c.streamUrl(item.id, source.id).toString().toUri())
    .setMediaMetadata(MediaMetadata.Builder().setTitle(item.name).setSubtitle(item.seriesName).build())
    .setSubtitleConfigurations(
        source.subtitles.filter { it.isExternal }.mapNotNull { s ->
            c.subtitleUrl(s)?.toString()?.let { url ->
                MediaItem.SubtitleConfiguration.Builder(url.toUri()).setId("sub:${s.index}").setMimeType(mime(url)).setLanguage(s.language).setLabel(s.label)
                    .setSelectionFlags((if (s.isDefault) C.SELECTION_FLAG_DEFAULT else 0) or (if (s.isForced) C.SELECTION_FLAG_FORCED else 0)).build()
            }
        },
    ).build()

private class Track(val label: String, val group: Tracks.Group) {
    val on get() = group.isSelected
}

/** The player's tracks of a kind under the server's names. Both list them in file order; when the counts differ the player's own names are used. */
@OptIn(UnstableApi::class)
private fun tracks(t: Tracks, kind: Int, named: List<Stream>): List<Track> {
    val groups = t.groups.filter { it.type == kind }
    fun external(g: Tracks.Group) = Regex("sub:(\\d+)").find(g.getTrackFormat(0).id.orEmpty())?.groupValues?.get(1)?.toInt()
    val inside = groups.filter { external(it) == null }
    val names = named.filter { !it.isExternal }
    return groups.map { g ->
        val f = g.getTrackFormat(0)
        val s = external(g)?.let { i -> named.firstOrNull { it.index == i } } ?: if (names.size == inside.size) names[inside.indexOf(g)] else null
        val language = (s?.language ?: f.language)?.takeIf { it.isNotBlank() && it != "und" }?.let { l -> languageName(l).ifBlank { l } }
        Triple(language, s?.label ?: f.label, g)
    }.let { all ->
        // The language says enough, unless two tracks share it.
        all.mapIndexed { i, (language, full, g) -> Track(language?.takeIf { l -> all.count { it.first == l } == 1 } ?: full ?: language ?: "Track ${i + 1}", g) }
    }
}

@Composable
fun PlayerScreen(vm: Model, s: Screen.Player) = OnPicture(vm) {
    val c = vm.client ?: return@OnPicture
    var session by remember(s) { mutableStateOf<Session?>(null) }
    var error by remember(s) { mutableStateOf<Failure?>(null) }
    var tries by remember(s) { mutableIntStateOf(0) }
    // Outlives this screen: Android builds it again when the font size changes, and after it ended the app in the background.
    val place = rememberSaveable(s.item.id, s.sourceId, s.fromStart) { mutableLongStateOf(-1L) }
    val runs = rememberSaveable(s.item.id, s.sourceId, s.fromStart) { mutableStateOf(true) }
    LaunchedEffect(s, tries) {
        try {
            session = prepare(c, s)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (e is HttpError && e.code == 401) vm.expired(c)
            error = if (e is NoSuchElementException) Failure("No file", false) else Failure(explain(e), e !is HttpError || e.code != 404)
        }
    }
    FullScreen()
    Box(Modifier.fillMaxSize().background(Color.Black)) {
        val now = session
        val failed = error
        when {
            failed != null -> Column(Modifier.align(Alignment.Center).testTag("player-error"), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
                Text(failed.text, color = LocalLook.current.text, style = Type.heading)
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    if (failed.again) Btn("Try again", Icons.Restart, Modifier.startFocus(), primary = true) { session = null; error = null; runs.value = true; tries++ }
                    Btn("Back", Icons.Back, if (failed.again) Modifier else Modifier.startFocus(), onClick = vm::back)
                }
            }
            now == null -> CircularProgressIndicator(Modifier.align(Alignment.Center), LocalLook.current.accent)
            else -> Playing(vm, c, s, now, place, runs) { error = it }
        }
    }
}

@OptIn(UnstableApi::class)
@Composable
private fun BoxScope.Playing(vm: Model, c: Client, s: Screen.Player, session: Session, place: MutableLongState, runs: MutableState<Boolean>, fail: (Failure) -> Unit) {
    val ctx = LocalContext.current
    val activity = LocalActivity.current
    val room = with(LocalDensity.current) { 112.dp.roundToPx() }
    val tv = LocalTv.current
    var playing by remember(s) { mutableStateOf(false) }
    var buffering by remember(s) { mutableStateOf(true) }
    var position by place
    var duration by remember(s) { mutableLongStateOf(0L) }
    var current by remember(s) { mutableStateOf(Tracks.EMPTY) }
    var controls by remember(s) { mutableStateOf(false) }
    var touched by remember(s) { mutableLongStateOf(0L) }
    var stay by remember(s) { mutableStateOf(false) }
    var panel by remember(s) { mutableStateOf<Int?>(null) }
    var hint by remember(s) { mutableStateOf<String?>(null) }

    val player = remember(s) {
        ExoPlayer.Builder(ctx).setMediaSourceFactory(DefaultMediaSourceFactory(OkHttpDataSource.Factory(c.http)).setLoadErrorHandlingPolicy(Patience))
            .setAudioAttributes(AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(), true)
            .setHandleAudioBecomingNoisy(true).setSeekBackIncrementMs(SEEK_MS).setSeekForwardIncrementMs(SEEK_MS).build().apply {
                val p = vm.settings
                trackSelectionParameters = trackSelectionParameters.buildUpon().apply {
                    if (p.audio.isNotEmpty()) setPreferredAudioLanguage(p.audio)
                    if (p.subtitles == SUBTITLES_OFF) setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true) else if (p.subtitles.isNotEmpty()) setPreferredTextLanguage(p.subtitles)
                }.build()
                if (position < 0) position = if (s.fromStart) 0 else resumeMs(s.item)
                setMediaItem(mediaItem(c, s.item, session.source), position)
                playWhenReady = runs.value
            }
    }

    fun body() = reportBody(s.item.id, session.source.id, session.id, player.currentPosition, !player.isPlaying)
    fun finished() {
        val next = session.next
        if (session.rest.isNotEmpty()) vm.replace(Screen.Player(session.rest.first(), fromStart = true, rest = session.rest.drop(1)))
        else if (next != null && vm.settings.autoNext && !stay) vm.replace(Screen.Player(next, fromStart = true)) else vm.back()
    }
    fun wake() {
        controls = true
        touched = System.nanoTime()
    }
    fun seek(ms: Long) {
        // Before the length is known there is no end to stay before.
        player.seekTo(if (duration > 0) ms.coerceIn(0, (duration - 500).coerceAtLeast(0)) else ms.coerceAtLeast(0))
        position = player.currentPosition
        wake()
    }

    // Android can lose a decoder in the middle of a film: its service crashes, or another app takes the decoder. A moment later there is a new one.
    var revivals by remember(player) { mutableIntStateOf(0) }
    LaunchedEffect(revivals) {
        if (revivals > 0) {
            delay(1_000)
            player.prepare()
        }
    }
    DisposableEffect(s) {
        var started = false
        var revived = 0L
        val media = MediaSession.Builder(ctx, player).setId(s.item.id + System.nanoTime()).build()
        player.addListener(object : Player.Listener {
            override fun onIsPlayingChanged(on: Boolean) {
                playing = on
                if (on && !started) {
                    started = true
                    val b = body()
                    vm.background { it.reportStart(b) }
                } else if (started) {
                    val b = body()
                    vm.background { it.reportProgress(b) }
                }
            }
            override fun onPlayWhenReadyChanged(on: Boolean, reason: Int) {
                runs.value = on
            }
            override fun onPlaybackStateChanged(state: Int) {
                buffering = state == Player.STATE_BUFFERING
                if (player.duration != C.TIME_UNSET) duration = player.duration
                if (state == Player.STATE_ENDED) finished()
            }
            override fun onTracksChanged(t: Tracks) {
                current = t
                if (t.isEmpty) return
                // More than the decoder promises (a size, a level) is still tried. A track the player cannot name at all is missing from its list, so the server's list counts too.
                if (session.source.video != null && !t.isTypeSupported(C.TRACK_TYPE_VIDEO, true)) fail(Failure(UNSUPPORTED, false))
                else if (session.source.audio.isNotEmpty() && !t.isTypeSupported(C.TRACK_TYPE_AUDIO, true)) vm.message = "Sound: $UNSUPPORTED"
            }
            override fun onPlayerError(e: PlaybackException) {
                position = player.currentPosition
                if (refusal(e) == 401) vm.expired(c)
                val lost = decoderLost(e)
                val t = System.nanoTime() / 1_000_000
                if (lost && (revived == 0L || t - revived > 30_000)) {
                    revived = t
                    revivals++
                    return
                }
                fail(
                    if (lost) Failure("Playback failed", true) else when (e.errorCode) {
                        in 3000..4999 -> Failure(UNSUPPORTED, false)
                        PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS, PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND -> Failure("File not available", true)
                        in 2000..2999 -> Failure("Connection lost", true)
                        else -> Failure("Playback failed", true)
                    },
                )
            }
        })
        player.prepare()
        onDispose {
            if (started) {
                val b = body()
                vm.stopped(b)
            }
            media.release()
            player.release()
        }
    }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { if (activity?.isChangingConfigurations != true) player.pause() }
    LaunchedEffect(player) {
        var last = 0L
        while (true) {
            delay(250)
            position = player.currentPosition
            if (player.duration != C.TIME_UNSET) duration = player.duration
            val t = System.nanoTime() / 1_000_000
            if (player.isPlaying && t - last > REPORT_MS) {
                if (last != 0L) {
                    val b = body()
                    vm.background { it.reportProgress(b) }
                }
                last = t
            }
        }
    }
    LaunchedEffect(touched, playing, panel) {
        delay(HIDE_MS)
        if (playing && panel == null) controls = false
    }
    LaunchedEffect(hint) {
        delay(800)
        hint = null
    }
    val view = LocalView.current
    DisposableEffect(playing) {
        view.keepScreenOn = playing
        onDispose { view.keepScreenOn = false }
    }

    // ---- the prompt over the picture: skip the intro, or go on with the next episode
    val intro = session.segments.firstOrNull { it.isIntro && position in it }
    val outro = session.segments.firstOrNull { it.isOutro && position in it }
    val countdown = session.next?.takeIf { session.rest.isEmpty() }?.let { nextCountdown(position, duration, session.segments) }?.takeIf { !stay }
    val prompt: Pair<String, () -> Unit>? = when {
        intro != null -> "Skip intro" to { seek(intro.endTicks / TICKS_PER_MS) }
        countdown != null -> (if (vm.settings.autoNext) "Next in $countdown s" else "Next episode") to { vm.replace(Screen.Player(session.next, fromStart = true)) }
        outro != null && session.next == null -> "Skip credits" to { seek(outro.endTicks / TICKS_PER_MS) }
        else -> null
    }

    fun leave() = when {
        controls && tv -> controls = false
        countdown != null && tv -> stay = true
        else -> vm.back()
    }
    BackHandler { leave() }

    val root = remember(s) { FocusRequester() }
    val first = remember(s) { FocusRequester() }
    LaunchedEffect(controls) { runCatching { if (controls && tv) first.requestFocus() else root.requestFocus() } }
    var held by remember(s) { mutableIntStateOf(0) }
    fun toggle() {
        if (player.isPlaying) player.pause() else player.play()
        wake()
    }

    Box(
        Modifier.fillMaxSize().focusRequester(root).testTag("player").onPreviewKeyEvent { e ->
            val code = e.key.nativeKeyCode
            val down = e.type == KeyEventType.KeyDown
            // The key that brought the controls up is still held: its repeats and its release are not for the button that has the focus now.
            if (code == held) {
                if (!down) held = 0
                if (!down || e.nativeKeyEvent.repeatCount > 0) return@onPreviewKeyEvent true
            }
            val act: (() -> Unit)? = when (code) {
                KeyEvent.KEYCODE_MEDIA_PLAY_PAUSE, KeyEvent.KEYCODE_HEADSETHOOK, KeyEvent.KEYCODE_SPACE -> ::toggle
                KeyEvent.KEYCODE_MEDIA_PLAY -> ({ player.play(); wake() })
                KeyEvent.KEYCODE_MEDIA_PAUSE -> ({ player.pause(); wake() })
                KeyEvent.KEYCODE_MEDIA_STOP -> vm::back
                // Compose would first use it to move the focus out of the row of buttons.
                KeyEvent.KEYCODE_BACK -> ::leave.takeIf { tv }
                KeyEvent.KEYCODE_MEDIA_REWIND -> ({ seek(player.currentPosition - SEEK_MS) })
                KeyEvent.KEYCODE_MEDIA_FAST_FORWARD -> ({ seek(player.currentPosition + SEEK_MS) })
                KeyEvent.KEYCODE_MEDIA_NEXT -> session.next?.let { n -> { vm.replace(Screen.Player(n, fromStart = true)) } }
                else -> if (controls) null.also { if (down) wake() } else when (code) {
                    KeyEvent.KEYCODE_DPAD_CENTER, KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> prompt?.second ?: ::toggle
                    KeyEvent.KEYCODE_DPAD_LEFT -> ({ seek(player.currentPosition - SEEK_MS) })
                    KeyEvent.KEYCODE_DPAD_RIGHT -> ({ seek(player.currentPosition + SEEK_MS) })
                    KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN -> ::wake
                    else -> null
                }
            }
            // Holding a key goes on seeking, but does not pause and play in turns or close one page after the other.
            if (act != null && down && (e.nativeKeyEvent.repeatCount == 0 || code in SEEK_KEYS)) {
                if (code !in SEEK_KEYS) held = code
                act()
            }
            act != null
        }.focusable(),
    ) {
        AndroidView({ PlayerView(it).apply { useController = false; setKeepContentOnPlayerReset(true); isFocusable = false } }, Modifier.fillMaxSize(), update = {
            it.player = player
            // Above the controls while they show; outlined text without a box, unless the user set captions up in the system.
            it.subtitleView?.setPadding(0, 0, 0, if (controls) room else 0)
            if (ctx.getSystemService(CaptioningManager::class.java)?.isEnabled != true) {
                it.subtitleView?.setStyle(CaptionStyleCompat(AColor.WHITE, AColor.TRANSPARENT, AColor.TRANSPARENT, CaptionStyleCompat.EDGE_TYPE_OUTLINE, AColor.BLACK, null))
            }
        })
        if (!tv) Gestures({ controls = !controls; touched = System.nanoTime() }, { d -> seek(player.currentPosition + d); hint = if (d < 0) "−10 s" else "+10 s" }, ::toggle) { hint = it }
        if (buffering) CircularProgressIndicator(Modifier.align(Alignment.Center), LocalLook.current.accent)
        hint?.let { Text(it, Modifier.align(Alignment.TopCenter).padding(top = 72.dp).background(LocalLook.current.glassFill, PillShape).padding(20.dp, 10.dp), LocalLook.current.text, style = Type.bodyStrong) }

        if (controls) Controls(vm, s.item, tv, playing, position, duration, first, ::toggle, ::seek, session.chapters.isNotEmpty(), { panel = it }, session.next?.let { n -> { vm.replace(Screen.Player(n, fromStart = true)) } })
        prompt?.let { (label, go) ->
            Row(Modifier.align(Alignment.BottomEnd).displayCutoutPadding().padding(end = pagePad, bottom = if (controls) 132.dp else 40.dp), Arrangement.spacedBy(8.dp)) {
                if (countdown != null && !tv) Btn("Stay") { stay = true }
                Btn(label, Icons.Next, Modifier.testTag("prompt"), primary = true, onClick = go)
            }
        }
    }

    fun choose(kind: Int, t: Track?) {
        if (t != null && !t.group.isSupported) {
            vm.message = UNSUPPORTED
            return
        }
        player.trackSelectionParameters = player.trackSelectionParameters.buildUpon().clearOverridesOfType(kind).setTrackTypeDisabled(kind, t == null).apply {
            if (t != null) setOverrideForType(TrackSelectionOverride(t.group.mediaTrackGroup, 0))
        }.build()
    }
    when (val kind = panel) {
        PANEL_CHAPTERS -> Pick("Chapters", session.chapters, session.chapters.lastOrNull { it.startTicks <= position * TICKS_PER_MS }, { "${formatTime(it.startTicks / TICKS_PER_MS)}  ${it.name ?: ""}" }, { panel = null }) { seek(it.startTicks / TICKS_PER_MS) }
        C.TRACK_TYPE_AUDIO -> tracks(current, kind, session.source.audio).let { all -> Pick("Audio", all, all.firstOrNull { it.on }, { it.label }, { panel = null }) { choose(kind, it) } }
        C.TRACK_TYPE_TEXT -> tracks(current, kind, session.source.subtitles).let { all -> Pick("Subtitles", listOf<Track?>(null) + all, all.firstOrNull { it.on }, { it?.label ?: "Off" }, { panel = null }) { choose(kind, it) } }
        else -> {}
    }
}

private const val PANEL_CHAPTERS = 100
private val SEEK_KEYS = setOf(KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_MEDIA_REWIND, KeyEvent.KEYCODE_MEDIA_FAST_FORWARD)

@Composable
private fun BoxScope.Controls(vm: Model, item: Item, tv: Boolean, playing: Boolean, position: Long, duration: Long, first: FocusRequester, toggle: () -> Unit, seek: (Long) -> Unit, chapters: Boolean, panel: (Int) -> Unit, next: (() -> Unit)?) {
    val look = LocalLook.current
    Row(Modifier.align(Alignment.TopStart).fillMaxWidth().background(Brush.verticalGradient(listOf(look.frame.copy(alpha = 0.7f), Color.Transparent))).displayCutoutPadding().padding(if (tv) 40.dp else 8.dp, if (tv) 28.dp else 8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (!tv) IconBtn(Icons.Back, "Back", onClick = vm::back)
        Column {
            Text(item.name, color = look.text, style = Type.bodyStrong, maxLines = 1)
            item.seriesName?.let { Line(listOfNotNull(it, item.episodeCode).joinToString("  "), Type.caption, max = 1) }
        }
    }
    if (!tv) IconBtn(if (playing) Icons.Pause else Icons.Play, if (playing) "Pause" else "Play", Modifier.align(Alignment.Center).testTag("playpause").background(look.glassFill, PillShape), onClick = toggle)
    Column(Modifier.align(Alignment.BottomStart).fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Transparent, look.frame.copy(alpha = 0.8f)))).displayCutoutPadding().padding(horizontal = if (tv) 48.dp else 16.dp, vertical = if (tv) 28.dp else 12.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Text(formatTime(position), Modifier.testTag("position"), look.text, style = Type.control)
            if (tv) TvBar(position, duration, seek, Modifier.weight(1f)) else PhoneBar(position, duration, seek, Modifier.weight(1f))
            Text(formatTime(duration), Modifier.testTag("duration"), look.text2, style = Type.control)
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            if (tv) IconBtn(if (playing) Icons.Pause else Icons.Play, if (playing) "Pause" else "Play", Modifier.focusRequester(first).testTag("playpause"), onClick = toggle)
            IconBtn(Icons.Audio, "Audio") { panel(C.TRACK_TYPE_AUDIO) }
            IconBtn(Icons.Tracks, "Subtitles", Modifier.testTag("subtitles")) { panel(C.TRACK_TYPE_TEXT) }
            if (chapters) IconBtn(Icons.Chapters, "Chapters") { panel(PANEL_CHAPTERS) }
            next?.let { IconBtn(Icons.Next, "Next episode", onClick = it) }
        }
    }
}

@kotlin.OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
private fun PhoneBar(position: Long, duration: Long, seek: (Long) -> Unit, modifier: Modifier) {
    val look = LocalLook.current
    var drag by remember { mutableStateOf<Float?>(null) }
    val colors = SliderDefaults.colors(thumbColor = look.accent, activeTrackColor = look.accent, inactiveTrackColor = look.track)
    Slider(
        drag ?: if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f, { drag = it }, modifier.semantics { contentDescription = "Position" }, colors = colors,
        onValueChangeFinished = { drag?.let { seek((it * duration).toLong()) }; drag = null },
        track = { SliderDefaults.Track(it, Modifier.height(4.dp), colors = colors, thumbTrackGapSize = 0.dp, drawStopIndicator = null) },
    )
}

@Composable
private fun TvBar(position: Long, duration: Long, seek: (Long) -> Unit, modifier: Modifier) {
    val look = LocalLook.current
    val source = remember { MutableInteractionSource() }
    val on by source.collectIsFocusedAsState()
    Box(
        modifier.padding(vertical = 10.dp).then(if (on) Modifier.border(Tokens.FOCUS_WIDTH.dp, look.ring, PillShape) else Modifier).padding(5.dp).onKeyEvent {
            val d = when (it.key.nativeKeyCode) {
                KeyEvent.KEYCODE_DPAD_LEFT -> -SEEK_MS
                KeyEvent.KEYCODE_DPAD_RIGHT -> SEEK_MS
                else -> return@onKeyEvent false
            }
            if (it.type == KeyEventType.KeyDown) seek(position + d)
            true
        }.focusable(interactionSource = source).semantics { contentDescription = "Position" }.height(6.dp).background(look.track, PillShape),
    ) { Box(Modifier.fillMaxWidth(if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f).height(6.dp).background(look.accent, PillShape)) }
}

/** A tap shows the controls, a double tap on a side seeks, one in the middle pauses; swiping up and down sets the brightness on the left and the volume on the right. */
@Composable
private fun Gestures(tap: () -> Unit, seekBy: (Long) -> Unit, pause: () -> Unit, hint: (String) -> Unit) {
    val ctx = LocalContext.current
    val window = LocalActivity.current!!.window
    val audio = remember { ctx.getSystemService(AudioManager::class.java) }
    Box(
        Modifier.fillMaxSize().pointerInput(Unit) {
            detectTapGestures(onTap = { tap() }, onDoubleTap = {
                when {
                    it.x < size.width / 3 -> seekBy(-SEEK_MS)
                    it.x > size.width * 2 / 3 -> seekBy(SEEK_MS)
                    else -> pause()
                }
            })
        }.pointerInput(Unit) {
            var left = false
            var level = 0f
            detectVerticalDragGestures(onDragStart = {
                left = it.x < size.width / 2
                level = if (left) window.attributes.screenBrightness.takeIf { b -> b >= 0 } ?: 0.5f
                else audio.getStreamVolume(AudioManager.STREAM_MUSIC).toFloat() / audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
            }) { _, dy ->
                level = (level - dy / size.height).coerceIn(0f, 1f)
                if (left) window.attributes = window.attributes.apply { screenBrightness = level.coerceAtLeast(0.01f) }
                else audio.setStreamVolume(AudioManager.STREAM_MUSIC, (level * audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC) + 0.5f).toInt(), 0)
                hint("${if (left) "Brightness" else "Volume"} ${(level * 100).toInt()} %")
            }
        },
    )
}

/** Landscape without system bars while the player is on screen. */
@Composable
private fun FullScreen() {
    val activity = LocalActivity.current!!
    val tv = LocalTv.current
    DisposableEffect(Unit) {
        val bars = WindowCompat.getInsetsController(activity.window, activity.window.decorView)
        if (!tv) activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        bars.hide(WindowInsetsCompat.Type.systemBars())
        onDispose {
            if (!tv) activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
            bars.show(WindowInsetsCompat.Type.systemBars())
            activity.window.attributes = activity.window.attributes.apply { screenBrightness = WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE }
        }
    }
}
