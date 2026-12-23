// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.gestures.BringIntoViewSpec
import androidx.compose.foundation.gestures.LocalBringIntoViewSpec
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.focusRestorer
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.painter.BitmapPainter
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.ifsvivek.nocturne.core.Client
import io.github.ifsvivek.nocturne.core.Item
import io.github.ifsvivek.nocturne.core.blurhash
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** Page margins: on a television 5 % of the screen may be cut off by the set. */
val pagePad: Dp @Composable get() = if (LocalTv.current) 56.dp else 20.dp

/** Everything that can be pressed. A television gets a ring and a little growth on focus, a phone the usual ripple. */
@Composable
fun Tap(onClick: () -> Unit, modifier: Modifier = Modifier, shape: Shape = CardShape, color: Color = Color.Transparent, contentColor: Color = LocalLook.current.text, focusScale: Float = 1.06f, content: @Composable BoxScope.() -> Unit) {
    val look = LocalLook.current
    if (LocalTv.current) {
        androidx.tv.material3.Surface(
            onClick = onClick, modifier = modifier,
            shape = androidx.tv.material3.ClickableSurfaceDefaults.shape(shape),
            colors = androidx.tv.material3.ClickableSurfaceDefaults.colors(containerColor = color, contentColor = contentColor, focusedContainerColor = color, focusedContentColor = contentColor, pressedContainerColor = color, pressedContentColor = contentColor),
            scale = androidx.tv.material3.ClickableSurfaceDefaults.scale(focusedScale = focusScale),
            border = androidx.tv.material3.ClickableSurfaceDefaults.border(focusedBorder = androidx.tv.material3.Border(BorderStroke((Tokens.FOCUS_WIDTH + 1).dp, look.ring), inset = Tokens.FOCUS_OFFSET.dp, shape = shape)),
        ) { CompositionLocalProvider(LocalContentColor provides contentColor) { content() } }
    } else {
        Box(modifier.clip(shape).background(color).clickable(onClick = onClick)) { CompositionLocalProvider(LocalContentColor provides contentColor) { content() } }
    }
}

@Composable
fun Btn(label: String, icon: ImageVector? = null, modifier: Modifier = Modifier, primary: Boolean = false, onClick: () -> Unit) {
    val look = LocalLook.current
    val bg = if (primary) look.primary else look.glassFill
    val fg = if (primary) look.onPrimary else look.text
    Tap(onClick, modifier.then(if (primary) Modifier else Modifier.border(1.dp, look.edge, PillShape)), PillShape, bg, fg) {
        Row(Modifier.heightIn(min = 44.dp).padding(horizontal = 20.dp), Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) {
            icon?.let { Icon(it, null, Modifier.size(20.dp)) }
            Text(label, style = Type.bodyStrong, maxLines = 1)
        }
    }
}

@Composable
fun IconBtn(icon: ImageVector, label: String, modifier: Modifier = Modifier, on: Boolean = false, onClick: () -> Unit) {
    val look = LocalLook.current
    Tap(onClick, modifier.semantics { if (on) stateDescription = "On" }, CircleShape, contentColor = if (on) look.accentText else look.text) {
        Box(Modifier.size(48.dp), Alignment.Center) { Icon(icon, label, Modifier.size(24.dp)) }
    }
}

@Composable
fun Chip(label: String, on: Boolean, modifier: Modifier = Modifier, onClick: () -> Unit) {
    val look = LocalLook.current
    Tap(onClick, modifier.border(1.dp, if (on) look.accent else look.edge, PillShape).semantics { stateDescription = if (on) "Selected" else "Not selected" }, PillShape, if (on) look.tint else Color.Transparent, if (on) look.accentText else look.text) {
        Box(Modifier.heightIn(min = 40.dp).padding(horizontal = 16.dp), Alignment.Center) { Text(label, style = Type.control, maxLines = 1) }
    }
}

@Composable
fun Mark(size: Dp) {
    val look = LocalLook.current
    Box(Modifier.size(size)) {
        Icon(painterResource(R.drawable.mark_disc), null, Modifier.fillMaxSize(), tint = look.text)
        Icon(painterResource(R.drawable.mark_beam), null, Modifier.fillMaxSize(), tint = look.accent)
    }
}

/** A section title with the accent rail before it. */
@Composable
fun RailTitle(text: String, modifier: Modifier = Modifier) {
    Row(modifier.padding(horizontal = pagePad), verticalAlignment = Alignment.CenterVertically) {
        Box(Modifier.size(3.dp, 20.dp).background(LocalLook.current.accent, PillShape))
        Text(text, Modifier.padding(start = 10.dp).semantics { heading() }, LocalLook.current.text, style = Type.heading)
    }
}

// ---- pictures

class Picture(val url: String, val hash: String?)

private fun Item.hash(kind: String, tag: String?) = blurHashes[kind]?.let { it[tag] ?: it.values.firstOrNull() }

fun Client.poster(i: Item): Picture? = when {
    i.type == "Episode" && i.seriesId != null -> Picture(image(i.seriesId!!, "Primary", i.seriesPrimaryTag, 400), null)
    i.imageTags["Primary"] != null -> Picture(image(i.id, "Primary", i.imageTags["Primary"], 400), i.hash("Primary", i.imageTags["Primary"]))
    else -> null
}

fun Client.backdrop(i: Item, width: Int = 1280): Picture? = when {
    i.backdropTags.isNotEmpty() -> Picture(image(i.id, "Backdrop", i.backdropTags[0], width), i.hash("Backdrop", i.backdropTags[0]))
    i.parentBackdropId != null -> Picture(image(i.parentBackdropId!!, "Backdrop", i.parentBackdropTags.firstOrNull(), width), null)
    else -> null
}

/** A wide picture: an episode's own frame, else the backdrop. */
fun Client.wide(i: Item): Picture? = when {
    (i.type == "Episode" || i.type == "Video" || i.type == "Trailer") && i.imageTags["Primary"] != null -> Picture(image(i.id, "Primary", i.imageTags["Primary"], 640), i.hash("Primary", i.imageTags["Primary"]))
    else -> backdrop(i, 640) ?: poster(i)
}

@Composable
fun Art(p: Picture?, title: String, modifier: Modifier = Modifier) {
    val look = LocalLook.current
    Box(modifier.background(look.raised), Alignment.Center) {
        val blur = remember(p?.hash) {
            p?.hash?.let { blurhash(it, 24, 24) }?.let { BitmapPainter(android.graphics.Bitmap.createBitmap(it, 24, 24, android.graphics.Bitmap.Config.ARGB_8888).asImageBitmap()) }
        }
        if (blur != null) Image(blur, null, Modifier.fillMaxSize(), contentScale = ContentScale.FillBounds)
        else Text(title, Modifier.padding(8.dp), look.text2, style = Type.caption, textAlign = TextAlign.Center, maxLines = 3, overflow = TextOverflow.Ellipsis)
        if (p != null) AsyncImage(p.url, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

/** Watched state on a picture: a bar for a started title, a tick for a watched one, a count for a show. */
@Composable
private fun BoxScope.Marks(i: Item) {
    val look = LocalLook.current
    if (i.progress > 0f) {
        Box(Modifier.align(Alignment.BottomStart).fillMaxWidth().height(4.dp).background(Color(Tokens.dark.scrim))) {
            Box(Modifier.fillMaxWidth(i.progress).height(4.dp).background(look.accent))
        }
    }
    val n = i.userData.unplayed ?: 0
    if (i.userData.played || n > 0) {
        Box(Modifier.align(Alignment.TopEnd).padding(6.dp).heightIn(min = 22.dp).background(Color(Tokens.dark.scrim), PillShape).padding(horizontal = 6.dp), Alignment.Center) {
            if (i.userData.played) Icon(Icons.Check, "Watched", Modifier.size(14.dp), tint = Color(Tokens.dark.text))
            else Text("$n", color = Color(Tokens.dark.text), style = Type.caption)
        }
    }
}

/** Posters carry their title in the picture, so the card has no words of its own; one without a poster shows its name in it. */
@Composable
fun PosterCard(vm: Model, i: Item, modifier: Modifier = Modifier, onClick: () -> Unit = { vm.open(i) }) {
    Tap(onClick, modifier.fillMaxWidth().semantics { contentDescription = i.name }) {
        Art(vm.client?.poster(i), i.name, Modifier.fillMaxWidth().aspectRatio(2 / 3f))
        Marks(i)
    }
}

/** A frame with one line below it. */
@Composable
fun WideCard(vm: Model, i: Item, modifier: Modifier = Modifier, title: String = if (i.type == "Episode") listOfNotNull(i.seriesName, i.episodeCode).joinToString("  ") else i.name, onClick: () -> Unit = { vm.open(i) }) {
    val caption = @Composable { Text(title, Modifier.padding(top = 8.dp), LocalLook.current.text, style = Type.control, maxLines = 1, overflow = TextOverflow.Ellipsis) }
    if (LocalTv.current) Column(modifier) {
        Tap(onClick, Modifier.fillMaxWidth()) { WideCardPicture(vm, i, Modifier.fillMaxWidth()) }
        caption()
    } else Tap(onClick, modifier) {
        Column {
            WideCardPicture(vm, i, Modifier.fillMaxWidth())
            caption()
        }
    }
}

@Composable
fun WideCardPicture(vm: Model, i: Item, modifier: Modifier) = Box(modifier.clip(CardShape)) {
    Art(vm.client?.wide(i), i.name, Modifier.fillMaxWidth().aspectRatio(16 / 9f))
    Marks(i)
}

/**
 * A page that starts with a big picture. Android TV by itself pulls the focused thing to a fixed height, which pushes the picture off the screen: here the page moves only as far as needed, and back to its top when the focus returns to [head].
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun PicturePage(tag: String, padding: PaddingValues, gap: Dp, head: (@Composable () -> Unit)?, rows: LazyListScope.() -> Unit) {
    val state = rememberLazyListState()
    val scope = rememberCoroutineScope()
    val tv = LocalTv.current
    val outer = LocalBringIntoViewSpec.current
    val gentle = remember {
        object : BringIntoViewSpec {
            override fun calculateScrollDistance(offset: Float, size: Float, containerSize: Float): Float {
                val top = containerSize * 0.15f
                val bottom = containerSize * 0.88f
                return if (offset < top) offset - top else if (offset + size > bottom) minOf(offset + size - bottom, offset - top) else 0f
            }
        }
    }
    CompositionLocalProvider(LocalBringIntoViewSpec provides if (tv) gentle else outer) {
        LazyColumn(Modifier.fillMaxSize().testTag(tag), state, padding, verticalArrangement = Arrangement.spacedBy(gap)) {
            head?.let {
                item(key = "head") {
                    Box(Modifier.onFocusChanged { f -> if (tv && f.hasFocus) scope.launch { state.animateScrollToItem(0) } }) { it() }
                }
            }
            rows()
        }
    }
}

/** A titled, sideways list. Focus that comes back to it lands on the card it left. A server may send an entry twice, and a list with the same key twice ends the app. */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun <T> Shelf(title: String?, all: List<T>, key: (T) -> Any, card: @Composable (T) -> Unit) {
    if (all.isEmpty()) return
    Column {
        title?.let { RailTitle(it) }
        LazyRow(
            Modifier.fillMaxWidth().focusRestorer().focusGroup(), contentPadding = PaddingValues(horizontal = pagePad, vertical = if (LocalTv.current) 16.dp else 12.dp),
            horizontalArrangement = Arrangement.spacedBy(if (LocalTv.current) 20.dp else 12.dp),
        ) { items(all.distinctBy(key), key) { card(it) } }
    }
}

val posterWidth: Dp @Composable get() = if (LocalTv.current) 132.dp else 116.dp
val wideWidth: Dp @Composable get() = if (LocalTv.current) 236.dp else 220.dp

// ---- states

@Composable
fun Busy(modifier: Modifier = Modifier) {
    Box(modifier.fillMaxWidth().padding(48.dp), Alignment.Center) { CircularProgressIndicator(color = LocalLook.current.accent) }
}

@Composable
fun Note(text: String, modifier: Modifier = Modifier, action: String? = null, onAction: () -> Unit = {}) {
    Column(modifier.fillMaxWidth().padding(32.dp), Arrangement.spacedBy(16.dp), Alignment.CenterHorizontally) {
        Text(text, color = LocalLook.current.text2, style = Type.body, textAlign = TextAlign.Center)
        action?.let { Btn(it, onClick = onAction) }
    }
}

/** [content] once there is data; the error with a way to try again when there is none. */
@Composable
fun <T : Any> Loaded(vm: Model, l: Load<T>, modifier: Modifier = Modifier, content: @Composable (T) -> Unit) = when {
    l.data != null -> content(l.data)
    l.error != null -> Note(l.error, modifier, "Try again", vm::refresh)
    else -> Busy(modifier)
}

@Composable
fun Line(text: String, style: TextStyle = Type.body, color: Color = LocalLook.current.text2, modifier: Modifier = Modifier, max: Int = Int.MAX_VALUE, align: TextAlign? = null) =
    Text(text, modifier, color, style = style, textAlign = align, maxLines = max, overflow = TextOverflow.Ellipsis)

/** Where a television's focus starts on this page; nothing on a phone. It asks until the focus has stayed for a moment, because what had it before can take it along when it leaves. */
@Composable
fun Modifier.startFocus(): Modifier {
    if (!LocalTv.current) return this
    val fr = remember { FocusRequester() }
    var on by remember { mutableStateOf(false) }
    val focus = LocalFocusManager.current
    LaunchedEffect(Unit) {
        // A page that replaces the focused one gets the focus before its button listens, and then draws no ring: take it once more.
        delay(100)
        focus.clearFocus(force = true)
        var held = 0
        repeat(30) {
            if (on) held++ else runCatching { fr.requestFocus() }
            if (held > 4) return@LaunchedEffect
            delay(60)
        }
    }
    return focusRequester(fr).onFocusChanged { on = it.isFocused }
}

@Composable
fun Gap(h: Int) = Spacer(Modifier.height(h.dp).width(h.dp))
