// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import androidx.compose.foundation.background
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyGridScope
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.LibraryQuery
import io.github.ifsvivek.nocturne.core.Sort
import io.github.ifsvivek.nocturne.core.formatRuntime
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay

private class HomeData(val resume: List<Item>, val nextUp: List<Item>, val latest: List<Pair<Item, List<Item>>>) {
    val hero = (latest.flatMap { it.second } + resume + nextUp).firstOrNull { it.backdropTags.isNotEmpty() }
}

private suspend fun home(c: Client): HomeData = coroutineScope {
    val resume = async { c.resume() }
    val next = async { c.nextUp() }
    val views = c.views().filter { it.collectionType in setOf("movies", "tvshows", "homevideos", null) }
    val latest = views.map { v -> async { v to c.latest(v.id) } }.awaitAll()
    HomeData(resume.await(), next.await(), latest)
}

@Composable
fun HomeScreen(vm: Model) = Loaded(vm, load(vm, "home", ::home), Modifier.fillMaxSize().padding(top = 80.dp)) { d ->
    val pad = LocalPagePadding.current
    if (d.hero == null && d.latest.all { it.second.isEmpty() } && d.resume.isEmpty()) {
        Note("Nothing here yet. Add a library on the server and its films and shows appear here.", Modifier.padding(top = 120.dp), "Refresh", vm::refresh)
    } else {
        LazyColumn(Modifier.fillMaxSize().testTag("home"), contentPadding = PaddingValues(top = if (d.hero == null) pad.calculateTopPadding() else 0.dp, bottom = pad.calculateBottomPadding()), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            d.hero?.let { item(key = "hero") { Hero(vm, it) } }
            item(key = "resume") { Shelf("Continue watching", d.resume, Item::id) { WideCard(vm, it, Modifier.width(wideWidth)) } }
            item(key = "next") { Shelf("Next up", d.nextUp, Item::id) { WideCard(vm, it, Modifier.width(wideWidth)) } }
            items(d.latest, key = { it.first.id }) { (view, all) ->
                Shelf("Latest in ${view.name}", all, Item::id) { PosterCard(vm, it, Modifier.width(posterWidth)) }
            }
        }
    }
}

/** What is drawn on a picture stays dark in both modes. */
@Composable
fun OnPicture(vm: Model, content: @Composable () -> Unit) {
    val pair = Tokens.accents.firstOrNull { it.id == vm.settings.accent } ?: Tokens.accents.first()
    val dark = remember(pair, vm.settings.glass) { Look(true, pair, vm.settings.glass) }
    CompositionLocalProvider(LocalLook provides dark, content = content)
}

@Composable
fun PictureHead(vm: Model, i: Item, height: Int, content: @Composable () -> Unit) = OnPicture(vm) {
    val look = LocalLook.current
    Box(Modifier.fillMaxWidth().height(height.dp).background(look.frame)) {
        Art(vm.client?.backdrop(i), "", Modifier.fillMaxSize())
        Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0f to look.frame.copy(alpha = 0.45f), 0.3f to Color.Transparent, 0.55f to look.frame.copy(alpha = 0.35f), 1f to look.frame)))
        if (LocalTv.current) Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(0f to look.frame.copy(alpha = 0.85f), 0.6f to Color.Transparent)))
        Box(Modifier.align(Alignment.BottomStart).padding(horizontal = pagePad, vertical = 16.dp)) { content() }
    }
}

@Composable
private fun Hero(vm: Model, i: Item) {
    val tv = LocalTv.current
    PictureHead(vm, i, if (tv) 400 else 460) {
        Column(Modifier.widthIn(max = 560.dp), Arrangement.spacedBy(12.dp)) {
            if (!tv) Mark(32.dp)
            Title(i.name)
            Facts(i)
            i.overview?.let { Line(it, max = if (tv) 2 else 3, color = Color(Tokens.dark.text)) }
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                if (i.isPlayable) Btn(if (i.progress > 0) "Resume" else "Play", Icons.Play, primary = true) { vm.open(Screen.Player(i)) }
                Btn("Details") { vm.open(i) }
            }
        }
    }
}

/** The film title of a page: heavy capitals, one per screen. */
@Composable
fun Title(text: String) = Text(
    text.uppercase(), Modifier.testTag("title").semantics { heading() }, LocalLook.current.text,
    style = if (LocalTv.current) Type.heroTv else Type.hero, maxLines = 3, overflow = TextOverflow.Ellipsis,
)

@Composable
fun Facts(i: Item) {
    val look = LocalLook.current
    Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
        i.rating?.takeIf { it > 0 }?.let {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                Icon(Icons.Star, "Rating", Modifier.width(14.dp), tint = look.accentText)
                Text("%.1f".format(it), color = look.text, style = Type.control)
            }
        }
        for (f in listOfNotNull(i.year?.toString(), i.runTimeTicks?.takeIf { it > 0 && i.isPlayable }?.let(::formatRuntime), i.officialRating)) Text(f, color = look.text2, style = Type.control, maxLines = 1)
        i.genres.take(2).joinToString(", ").takeIf { it.isNotEmpty() }?.let { Text(it, color = look.text2, style = Type.control, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    }
}

// ---- libraries

@Composable
fun PageHead(vm: Model, title: String, back: Boolean = vm.stack.size > 1 && vm.stack.last() !in TABS) {
    Row(Modifier.padding(start = if (back && !LocalTv.current) 8.dp else pagePad, end = 8.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        if (back && !LocalTv.current) IconBtn(Icons.Back, "Back", onClick = vm::back)
        Text(title, Modifier.semantics { heading() }, LocalLook.current.text, style = Type.heading.copy(fontSize = Type.heading.fontSize * 1.15f), maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun Grid(vm: Model, min: Int, modifier: Modifier = Modifier, onEnd: () -> Unit = {}, head: @Composable () -> Unit, content: LazyGridScope.() -> Unit) {
    val state = androidx.compose.foundation.lazy.grid.rememberLazyGridState()
    val atEnd = state.layoutInfo.run { totalItemsCount > 1 && (visibleItemsInfo.lastOrNull()?.index ?: 0) >= totalItemsCount - 12 }
    LaunchedEffect(atEnd) { if (atEnd) onEnd() }
    LazyVerticalGrid(
        GridCells.Adaptive(min.dp), modifier.fillMaxSize(), state, contentPadding = PaddingValues(start = pagePad, end = pagePad, top = LocalPagePadding.current.calculateTopPadding(), bottom = LocalPagePadding.current.calculateBottomPadding()),
        horizontalArrangement = Arrangement.spacedBy(if (LocalTv.current) 20.dp else 12.dp), verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.bleed(pagePad)) { head() } }
        content()
    }
}

/** Lets a full-width row inside a padded grid reach the screen's edges. */
private fun Modifier.bleed(by: Dp) = layout { m, c ->
    val px = by.roundToPx()
    val p = m.measure(c.copy(minWidth = c.maxWidth + 2 * px, maxWidth = c.maxWidth + 2 * px))
    layout(c.maxWidth, p.height) { p.place(-px, 0) }
}

@Composable
fun LibrariesScreen(vm: Model) {
    val views = load(vm, "views") { it.views() }
    val lists = load(vm, "playlists") { it.playlists() }
    Grid(vm, 220, Modifier.testTag("libraries"), head = { PageHead(vm, "Libraries") }) {
        if (views.data == null) item(span = { GridItemSpan(maxLineSpan) }) { Loaded(vm, views) {} }
        items(views.data.orEmpty().filter { it.collectionType !in setOf("music", "playlists") }, key = { it.id }) { WideCard(vm, it, sub = "") }
        if (!lists.data.isNullOrEmpty()) {
            item(span = { GridItemSpan(maxLineSpan) }) { Box(Modifier.bleed(pagePad)) { RailTitle("Playlists") } }
            items(lists.data, key = { it.id }) { p -> WideCard(vm, p, sub = p.childCount?.let { if (it == 1) "1 title" else "$it titles" } ?: "") }
        }
    }
}

private fun types(v: Item) = when (v.collectionType) {
    "movies" -> "Movie"
    "tvshows" -> "Series"
    "boxsets" -> "BoxSet"
    "playlists" -> "Playlist"
    else -> "Movie,Series,Video"
}

@Composable
fun LibraryScreen(vm: Model, view: Item) {
    var sort by rememberSaveable { mutableStateOf(Sort.Name) }
    var genre by rememberSaveable { mutableStateOf<String?>(null) }
    var unwatched by rememberSaveable { mutableStateOf(false) }
    var favourites by rememberSaveable { mutableStateOf(false) }
    // ponytail: the next page is asked for as "four times as many from the start", so a refresh is one request; ranges if libraries of many thousands get slow.
    var limit by rememberSaveable { mutableStateOf(120) }
    var pick by remember { mutableStateOf<String?>(null) }
    val q = LibraryQuery(sort, genre, unwatched, favourites)
    val l = load(vm, "lib/${view.id}/$q/$limit") { it.library(view.id, types(view), q, 0, limit) }
    val genres = load(vm, "genres/${view.id}") { it.genres(view.id) }
    var shown by remember(q) { mutableStateOf(l.data) }
    l.data?.let { shown = it }
    val all = shown
    Grid(vm, if (LocalTv.current) 132 else 104, Modifier.testTag("library"), onEnd = { if (all != null && all.items.size < all.total) limit *= 4 }, head = {
        Column {
            PageHead(vm, view.name)
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(horizontal = pagePad, vertical = 4.dp), Arrangement.spacedBy(8.dp)) {
                Chip("Sort: ${sort.label}", false) { pick = "sort" }
                Chip(genre ?: "Genre", genre != null) { pick = "genre" }
                Chip("Unwatched", unwatched) { unwatched = !unwatched }
                Chip("Favourites", favourites) { favourites = !favourites }
            }
        }
    }) {
        when {
            all == null -> item(span = { GridItemSpan(maxLineSpan) }) { Loaded(vm, l) {} }
            all.items.isEmpty() -> item(span = { GridItemSpan(maxLineSpan) }) { Note("No title matches.") }
            else -> items(all.items, key = { it.id }) { PosterCard(vm, it) }
        }
    }
    when (pick) {
        "sort" -> Pick("Sort by", Sort.entries, sort, { it.label }, { pick = null }) { sort = it }
        "genre" -> Pick("Genre", listOf<String?>(null) + genres.data.orEmpty(), genre, { it ?: "All genres" }, { pick = null }) { genre = it }
    }
}

/** A list to choose one entry from, over the page. */
@Composable
fun <T> Pick(title: String, all: List<T>, now: T?, label: (T) -> String, close: () -> Unit, extra: @Composable () -> Unit = {}, choose: (T) -> Unit) = Panel(title, close) {
    for (x in all) {
        Tap({ choose(x); close() }, Modifier.fillMaxWidth(), ControlShape, focusScale = 1.02f) {
            Row(Modifier.fillMaxWidth().padding(12.dp), Arrangement.SpaceBetween, Alignment.CenterVertically) {
                Text(label(x), Modifier.weight(1f), style = Type.body)
                if (x == now) Icon(Icons.Check, "Selected", tint = LocalLook.current.accentText)
            }
        }
    }
    extra()
}

@Composable
fun Panel(title: String, close: () -> Unit, content: @Composable () -> Unit) = Dialog(close) {
    val look = LocalLook.current
    Column(Modifier.widthIn(max = 420.dp).fillMaxWidth().background(look.raised, PanelShape).verticalScroll(rememberScrollState()).padding(16.dp), Arrangement.spacedBy(2.dp)) {
        Text(title, Modifier.padding(12.dp, 4.dp, 12.dp, 12.dp).semantics { heading() }, look.text, style = Type.bodyStrong.copy(fontSize = Type.heading.fontSize * 0.8f))
        content()
    }
}

@Composable
fun ListingScreen(vm: Model, i: Item) {
    val playlist = i.type == "Playlist"
    val l = load(vm, "list/${i.id}") { if (playlist) it.playlistItems(i.id) else it.children(i.id) }
    Grid(vm, if (playlist) 220 else 104, head = {
        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            PageHead(vm, i.name)
            i.overview?.let { Line(it, modifier = Modifier.padding(horizontal = pagePad)) }
        }
    }) {
        if (l.data.isNullOrEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Loaded(vm, l) { Note("This list is empty.") } }
        items(l.data.orEmpty(), key = { it.playlistItemId ?: it.id }) { x ->
            if (playlist) Column {
                WideCard(vm, x)
                x.playlistItemId?.let { e -> Btn("Remove", Icons.Close) { vm.act("Removed from ${i.name}") { it.removeFromPlaylist(i.id, e) } } }
            } else PosterCard(vm, x)
        }
    }
}

@Composable
fun CastScreen(vm: Model, s: Screen.Cast) {
    val l = load(vm, "cast/${s.id}") { it.byPerson(s.id) }
    Grid(vm, if (LocalTv.current) 132 else 104, head = { PageHead(vm, s.name) }) {
        if (l.data.isNullOrEmpty()) item(span = { GridItemSpan(maxLineSpan) }) { Loaded(vm, l) { Note("Nothing else with ${s.name}.") } }
        items(l.data.orEmpty(), key = { it.id }) { PosterCard(vm, it) }
    }
}

// ---- search

@Composable
fun SearchScreen(vm: Model) {
    var text by rememberSaveable { mutableStateOf("") }
    var term by rememberSaveable { mutableStateOf("") }
    LaunchedEffect(text) {
        delay(300)
        term = text.trim()
    }
    val l = if (term.length < 2) null else load(vm, "search/$term") { it.search(term) }
    LazyColumn(Modifier.fillMaxSize().testTag("search"), contentPadding = LocalPagePadding.current, verticalArrangement = Arrangement.spacedBy(12.dp)) {
        item(key = "field") {
            PageHead(vm, "Search")
            Box(Modifier.padding(horizontal = pagePad)) { Field(text, { text = it }, "Films, shows, episodes", "", Modifier.testTag("query"), action = ImeAction.Search) { term = text.trim() } }
        }
        if (l != null) {
            val d = l.data
            if (d.isNullOrEmpty()) item { Loaded(vm, l) { Note("Nothing found for “$term”.") } }
            else for ((title, type) in listOf("Films" to "Movie", "Shows" to "Series", "Collections" to "BoxSet")) {
                item(key = type) { Shelf(title, d.filter { it.type == type }, Item::id) { PosterCard(vm, it, Modifier.width(posterWidth)) } }
            }
            d?.filter { it.type == "Episode" }?.let { e -> item(key = "Episode") { Shelf("Episodes", e, Item::id) { WideCard(vm, it, Modifier.width(wideWidth)) } } }
        }
    }
}
