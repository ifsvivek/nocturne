// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.MediaSource
import io.github.ifsvivek.nocturne.core.TICKS_PER_MS
import io.github.ifsvivek.nocturne.core.formatRuntime
import io.github.ifsvivek.nocturne.core.formatTime
import io.github.ifsvivek.nocturne.core.resumeMs

@Composable
fun DetailScreen(vm: Model, id: String) = Loaded(vm, load(vm, "item/$id") { it.item(id) }, Modifier.fillMaxSize().padding(top = 80.dp)) { i ->
    val tv = LocalTv.current
    val series = i.type == "Series"
    val episodes = if (series) load(vm, "episodes/$id") { it.episodes(id) }.data.orEmpty() else emptyList()
    val seasons = if (series) load(vm, "seasons/$id") { it.seasons(id) }.data.orEmpty() else emptyList()
    val extras = load(vm, "extras/$id") { it.extras(id) }.data.orEmpty()
    val trailers = load(vm, "trailers/$id") { it.trailers(id) }.data.orEmpty()
    val similar = if (i.type == "Episode") emptyList() else load(vm, "similar/$id") { it.similar(id) }.data.orEmpty()
    // The episode a show goes on with: a started one, else the first unwatched, else the first.
    val upNext = episodes.filter { it.parentIndex != 0 }.let { e -> e.firstOrNull { it.progress > 0 } ?: e.firstOrNull { !it.userData.played } ?: e.firstOrNull() }
    var source by rememberSaveable(id) { mutableStateOf<String?>(null) }
    var season by rememberSaveable(id) { mutableStateOf<String?>(null) }
    var panel by remember { mutableStateOf(false) }
    val chosen = i.sources.firstOrNull { it.id == source } ?: i.sources.firstOrNull()

    Box(Modifier.fillMaxSize()) {
        LazyColumn(Modifier.fillMaxSize().testTag("detail"), contentPadding = PaddingValues(bottom = LocalPagePadding.current.calculateBottomPadding()), verticalArrangement = Arrangement.spacedBy(16.dp)) {
            item(key = "head") {
                PictureHead(vm, i, if (tv) 380 else 420) {
                    Column(Modifier.widthIn(max = 620.dp), Arrangement.spacedBy(12.dp)) {
                        if (i.type == "Episode") Line(listOfNotNull(i.seriesName, i.episodeCode).joinToString("  "), Type.bodyStrong)
                        Title(i.name)
                        Facts(i)
                        if (tv) i.overview?.let { Line(it, max = 3, color = LocalLook.current.text) }
                        Actions(vm, i, upNext, trailers.firstOrNull(), chosen?.id) { panel = true }
                    }
                }
            }
            item(key = "about") {
                Column(Modifier.padding(horizontal = pagePad).widthIn(max = 760.dp), Arrangement.spacedBy(12.dp)) {
                    i.taglines.firstOrNull()?.takeIf { it.isNotBlank() }?.let { Line(it, Type.bodyStrong, LocalLook.current.text) }
                    if (!tv) i.overview?.let { Line(it) }
                    if (i.sources.size > 1) {
                        Row(Modifier.horizontalScroll(rememberScrollState()), Arrangement.spacedBy(8.dp)) {
                            i.sources.forEachIndexed { n, s -> Chip(s.name?.ifBlank { null } ?: "Version ${n + 1}", s.id == chosen?.id) { source = s.id } }
                        }
                    }
                    chosen?.let { Line(describe(it), Type.caption.copy(fontFamily = FontFamily.Monospace), modifier = Modifier.testTag("tech")) }
                }
            }
            if (series) {
                val now = season ?: upNext?.seasonId ?: seasons.firstOrNull()?.id
                item(key = "seasons") {
                    if (seasons.size > 1) {
                        Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pagePad, vertical = 4.dp), Arrangement.spacedBy(8.dp)) {
                            for (s in seasons) Chip(s.name, s.id == now) { season = s.id }
                        }
                    } else {
                        RailTitle("Episodes")
                    }
                }
                val shown = episodes.filter { now == null || it.seasonId == now }
                if (tv) item(key = "episodes") { Shelf(null, shown, Item::id) { e -> WideCard(vm, e, Modifier.width(wideWidth), e.name, e.episodeCode) } }
                else items(shown, key = { it.id }) { EpisodeRow(vm, it) }
            }
            item(key = "chapters") {
                Shelf("Chapters", i.chapters.filter { i.isPlayable }, { it.startTicks }) { c ->
                    Tap({ vm.open(Screen.Player(at(i, c.startTicks), chosen?.id)) }, color = LocalLook.current.raised) {
                        Column(Modifier.width(150.dp).padding(12.dp)) {
                            Text(c.name ?: "Chapter", style = Type.control, maxLines = 1)
                            Line(formatTime(c.startTicks / TICKS_PER_MS), Type.caption)
                        }
                    }
                }
            }
            item(key = "cast") {
                Shelf("Cast and crew", i.people.distinctBy { it.id }, { it.id }) { p ->
                    Tap({ vm.open(Screen.Cast(p.id, p.name)) }) {
                        Column(Modifier.width(104.dp).padding(8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                            Box(Modifier.size(80.dp)) {
                                androidx.compose.material3.Surface(Modifier.fillMaxSize(), CircleShape) {
                                    Art(p.imageTag?.let { t -> vm.client?.let { Picture(it.image(p.id, "Primary", t, 200), null) } }, p.name.split(' ').mapNotNull { it.firstOrNull() }.take(2).joinToString(""), Modifier.aspectRatio(1f))
                                }
                            }
                            Text(p.name, Modifier.padding(top = 8.dp), style = Type.caption, maxLines = 1, textAlign = TextAlign.Center)
                            Line(p.role?.ifBlank { null } ?: p.type, Type.caption, max = 1)
                        }
                    }
                }
            }
            item(key = "extras") { Shelf("Trailers and extras", trailers + extras, Item::id) { x -> WideCard(vm, x, Modifier.width(wideWidth), sub = x.runTimeTicks?.let(::formatRuntime)) { vm.open(Screen.Player(x)) } } }
            item(key = "similar") { Shelf("More like this", similar, Item::id) { PosterCard(vm, it, Modifier.width(posterWidth)) } }
        }
        if (!tv) OnPicture(vm) { IconBtn(Icons.Back, "Back", Modifier.padding(start = 8.dp, top = LocalPagePadding.current.calculateTopPadding()), onClick = vm::back) }
    }
    if (panel) PlaylistPanel(vm, i) { panel = false }
}

/** The same item, started at another place. */
private fun at(i: Item, ticks: Long) = i.copy(userData = i.userData.copy(positionTicks = ticks, played = false))

private fun describe(s: MediaSource): String = listOfNotNull(
    s.container?.substringBefore(',')?.uppercase(),
    s.video?.let { v -> listOfNotNull(v.codec?.uppercase(), v.height?.let { "${v.width}x$it" }).joinToString(" ") },
    s.audio.firstOrNull()?.let { a -> listOfNotNull(a.codec?.uppercase(), a.channels?.let { "$it ch" }).joinToString(" ") },
    s.size?.let { if (it >= 1_000_000_000) "%.1f GB".format(it / 1e9) else "%.0f MB".format(it / 1e6) },
    s.subtitles.size.takeIf { it > 0 }?.let { if (it == 1) "1 subtitle" else "$it subtitles" },
).joinToString("  ·  ")

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Actions(vm: Model, i: Item, upNext: Item?, trailer: Item?, source: String?, playlist: () -> Unit) {
    val target = if (i.type == "Series") upNext else i.takeIf { it.isPlayable }
    val resume = target != null && resumeMs(target) > 0
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        if (target != null) {
            val code = if (i.type == "Series") target.episodeCode?.let { " $it" }.orEmpty() else ""
            Btn((if (resume) "Resume" else "Play") + code, Icons.Play, Modifier.testTag("play"), primary = true) { vm.open(Screen.Player(target, source.takeIf { target === i })) }
            if (resume) Btn("From the start") { vm.open(Screen.Player(target, source.takeIf { target === i }, fromStart = true)) }
        }
        trailer?.let { t -> Btn("Trailer") { vm.open(Screen.Player(t)) } }
        val u = i.userData
        IconBtn(Icons.Check, if (u.played) "Mark as unwatched" else "Mark as watched", Modifier.testTag("watched"), u.played) { vm.act(if (u.played) "Marked as unwatched" else "Marked as watched") { it.setPlayed(i.id, !u.played) } }
        IconBtn(if (u.favourite) Icons.Heart else Icons.HeartLine, if (u.favourite) "Remove from favourites" else "Add to favourites", Modifier.testTag("favourite"), u.favourite) { vm.act { it.setFavourite(i.id, !u.favourite) } }
        if (i.isPlayable) IconBtn(Icons.Add, "Add to playlist", onClick = playlist)
    }
}

@Composable
private fun EpisodeRow(vm: Model, e: Item) = Tap({ vm.open(e) }, Modifier.padding(horizontal = 12.dp).fillMaxWidth()) {
    Row(Modifier.padding(8.dp), Arrangement.spacedBy(12.dp)) {
        WideCardPicture(vm, e, Modifier.width(140.dp))
        Column(Modifier.weight(1f), Arrangement.spacedBy(2.dp)) {
            Text("${e.index ?: ""}  ${e.name}".trim(), style = Type.bodyStrong, maxLines = 1)
            e.runTimeTicks?.let { Line(formatRuntime(it), Type.caption) }
            e.overview?.let { Line(it, Type.caption, max = 2) }
        }
    }
}

@Composable
private fun PlaylistPanel(vm: Model, i: Item, close: () -> Unit) {
    val lists = load(vm, "playlists") { it.playlists() }
    var name by remember { mutableStateOf("") }
    fun create() {
        if (name.isBlank()) return
        vm.act("Added to ${name.trim()}") { it.createPlaylist(name.trim(), i.id) }
        close()
    }
    Pick<Item>("Add to playlist", lists.data.orEmpty(), null, { it.name }, close, extra = {
        Column(Modifier.padding(12.dp), Arrangement.spacedBy(8.dp)) {
            Field(name, { name = it }, "New playlist", "", action = ImeAction.Done) { create() }
            Btn("Create", primary = true) { create() }
        }
    }) { p -> vm.act("Added to ${p.name}") { it.addToPlaylist(p.id, i.id) } }
}
