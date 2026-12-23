// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import kotlinx.serialization.json.*
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.File
import kotlin.math.floor

/** The generated constants equal brand/tokens.json, read again here without the generator. */
class TokensTest {
    private val json = Json.parseToJsonElement(File("../../brand/tokens.json").readText()).jsonObject

    private fun argb(v: JsonElement): Long {
        val (hex, alpha) = if (v is JsonArray) v[0].jsonPrimitive.content to v[1].jsonPrimitive.double else v.jsonPrimitive.content to 1.0
        return (floor(alpha * 255 + 0.5).toLong() shl 24) or hex.drop(1).toLong(16)
    }

    private fun check(where: String, want: JsonObject, got: Any) = want.forEach { (k, v) ->
        val name = k.split('_').mapIndexed { i, s -> if (i == 0) s else s.replaceFirstChar(Char::uppercase) }.joinToString("")
        val f = got.javaClass.getDeclaredField(name).apply { isAccessible = true }
        assertEquals("$where.$k", argb(v), f.getLong(got))
    }

    private fun obj(vararg path: String) = path.fold(json) { o, k -> o.getValue(k).jsonObject }

    @Test
    fun modesAndGlassMatch() {
        check("dark", obj("modes", "dark"), Tokens.dark)
        check("light", obj("modes", "light"), Tokens.light)
        check("glass.dark.on", obj("glass", "dark", "on"), Tokens.darkGlassOn)
        check("glass.dark.off", obj("glass", "dark", "off"), Tokens.darkGlassOff)
        check("glass.light.on", obj("glass", "light", "on"), Tokens.lightGlassOn)
        check("glass.light.off", obj("glass", "light", "off"), Tokens.lightGlassOff)
    }

    @Test
    fun allAccentsMatch() {
        assertEquals(obj("accents").keys.toList(), Tokens.accents.map { it.id })
        Tokens.accents.forEach {
            check(it.id, obj("accents", it.id, "dark"), it.dark)
            check(it.id, obj("accents", it.id, "light"), it.light)
        }
        assertEquals(json.getValue("default").jsonObject.getValue("accent").jsonPrimitive.content, Tokens.DEFAULT_ACCENT)
    }

    @Test
    fun sizesMatch() {
        assertEquals(obj("radius").getValue("card").jsonPrimitive.int, Tokens.RADIUS_CARD)
        assertEquals(obj("type", "size").getValue("body").jsonPrimitive.int, Tokens.TEXT_BODY)
        assertEquals(obj("space").getValue("4").jsonPrimitive.int, Tokens.SPACE_4)
        assertEquals(obj("focus").getValue("width").jsonPrimitive.int, Tokens.FOCUS_WIDTH)
    }
}
