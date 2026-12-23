// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.net.SocketTimeoutException

const val GATEWAY_PORT = 8099
private const val DISCOVERY_PORT = 7359

/** The addresses to try for what the user typed, best first. A scheme or a port the user gave is kept; without a port the gateway's own comes before the scheme's default. */
fun candidates(input: String): List<String> {
    val text = input.trim().trimEnd('/')
    if (text.isEmpty()) return emptyList()
    val scheme = Regex("^(https?)://", RegexOption.IGNORE_CASE).find(text)?.groupValues?.get(1)?.lowercase()
    if (scheme == null && "://" in text) return emptyList()
    val rest = if (scheme != null) text.substringAfter("://") else text
    // An IPv6 address typed without its brackets; a port cannot be told apart from it then.
    val hostPort = rest.substringBefore('/').let { if (it.count { c -> c == ':' } > 1 && '[' !in it) "[$it]" else it }
    val hasPort = Regex(":\\d+$").containsMatchIn(hostPort) && (hostPort.count { it == ':' } == 1 || "]:" in hostPort)
    val path = rest.substringBefore('/').let(rest::removePrefix).trimEnd('/')
    val schemes = scheme?.let(::listOf) ?: listOf("https", "http")
    val urls = if (hasPort) schemes.map { "$it://$hostPort$path" }
    else schemes.map { "$it://$hostPort:$GATEWAY_PORT$path" } + schemes.map { "$it://$hostPort$path" }
    return urls.filter { it.toHttpUrlOrNull() != null }
}

@Serializable
data class Found(@SerialName("Address") val address: String = "", @SerialName("Id") val id: String = "", @SerialName("Name") val name: String = "")

/** Servers on the local network that answer the discovery question (UDP 7359; the gateway does in Local network mode with "Announce" on). Blocks for [waitMs]. */
fun discover(waitMs: Int = 1500, target: InetAddress = InetAddress.getByName("255.255.255.255"), port: Int = DISCOVERY_PORT): List<Found> {
    val out = LinkedHashMap<String, Found>()
    runCatching {
        DatagramSocket().use { s ->
            s.broadcast = true
            val q = "Who is JellyfinServer?".toByteArray()
            s.send(DatagramPacket(q, q.size, target, port))
            val end = System.nanoTime() + waitMs * 1_000_000L
            val buf = ByteArray(2048)
            while (true) {
                s.soTimeout = ((end - System.nanoTime()) / 1_000_000L).toInt().takeIf { it > 0 } ?: break
                val p = DatagramPacket(buf, buf.size)
                try {
                    s.receive(p)
                } catch (_: SocketTimeoutException) {
                    break
                }
                val f = runCatching { lenientJson.decodeFromString<Found>(String(buf, 0, p.length)) }.getOrNull() ?: continue
                if (f.address.toHttpUrlOrNull() != null) out[f.id.ifEmpty { f.address }] = f
            }
        }
    }
    return out.values.toList()
}
