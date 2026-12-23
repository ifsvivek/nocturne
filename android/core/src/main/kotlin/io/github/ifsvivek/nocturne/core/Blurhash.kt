// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlin.math.PI
import kotlin.math.cos
import kotlin.math.pow
import kotlin.math.withSign

private const val DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~"

/** The picture of a blurhash (https://blurha.sh, algorithm description) as `w * h` ARGB pixels; null for a string that is none. */
fun blurhash(hash: String, w: Int, h: Int): IntArray? {
    val d = IntArray(hash.length) { DIGITS.indexOf(hash[it]).also { v -> if (v < 0) return null } }
    if (d.size < 6) return null
    fun num(from: Int, to: Int): Int {
        var v = 0
        for (i in from until to) v = v * 83 + d[i]
        return v
    }
    val nx = d[0] % 9 + 1
    val ny = d[0] / 9 + 1
    if (d.size != 4 + 2 * nx * ny) return null
    val max = (d[1] + 1) / 166f
    val dc = num(2, 6)
    val colors = Array(nx * ny) { i ->
        if (i == 0) floatArrayOf(toLinear(dc shr 16 and 255), toLinear(dc shr 8 and 255), toLinear(dc and 255))
        else num(4 + i * 2, 6 + i * 2).let { v -> floatArrayOf(ac(v / 361, max), ac(v / 19 % 19, max), ac(v % 19, max)) }
    }
    return IntArray(w * h) { p ->
        val x = p % w
        val y = p / w
        var r = 0f
        var g = 0f
        var b = 0f
        for (j in 0 until ny) for (i in 0 until nx) {
            val f = (cos(PI * x * i / w) * cos(PI * y * j / h)).toFloat()
            val c = colors[i + j * nx]
            r += c[0] * f
            g += c[1] * f
            b += c[2] * f
        }
        (255 shl 24) or (toSrgb(r) shl 16) or (toSrgb(g) shl 8) or toSrgb(b)
    }
}

private fun ac(v: Int, max: Float) = ((v - 9) / 9f).let { (it * it).withSign(it) * max }
private fun toLinear(v: Int): Float = (v / 255f).let { if (it <= 0.04045f) it / 12.92f else ((it + 0.055f) / 1.055f).pow(2.4f) }
private fun toSrgb(v: Float): Int = v.coerceIn(0f, 1f).let { ((if (it <= 0.0031308f) it * 12.92f else 1.055f * it.pow(1 / 2.4f) - 0.055f) * 255 + 0.5f).toInt() }
