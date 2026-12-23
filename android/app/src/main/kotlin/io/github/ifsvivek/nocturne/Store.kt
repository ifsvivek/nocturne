// SPDX-License-Identifier: GPL-3.0-or-later
package io.github.ifsvivek.nocturne

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.datastore.core.handlers.ReplaceFileCorruptionHandler
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.emptyPreferences
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import io.github.ifsvivek.nocturne.core.lenientJson
import kotlinx.coroutines.flow.first
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import java.io.IOException
import java.security.KeyStore
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** An account on a server. [sealed] is its token, encrypted by [Vault]; the plain token is only ever in memory. */
@Serializable
data class Account(val base: String, val serverId: String, val serverName: String, val userId: String, val userName: String, val sealed: String) {
    val key get() = "$serverId/$userId"
}

@Serializable
data class Settings(
    val mode: String = Tokens.DEFAULT_MODE,
    val accent: String = Tokens.DEFAULT_ACCENT,
    val glass: Boolean = Tokens.DEFAULT_GLASS,
    /** Language codes; empty: what the file marks as its default. */
    val audio: String = "",
    val subtitles: String = "",
    val autoNext: Boolean = true,
)

@Serializable
data class Saved(val device: String = UUID.randomUUID().toString(), val accounts: List<Account> = emptyList(), val active: String = "", val settings: Settings = Settings()) {
    val account get() = accounts.firstOrNull { it.key == active }
}

private val Context.dataStore by preferencesDataStore("nocturne", ReplaceFileCorruptionHandler { emptyPreferences() })
private val STATE = stringPreferencesKey("state")

class Store(private val ctx: Context) {
    suspend fun load(): Saved {
        ctx.dataStore.data.first()[STATE]?.let { text -> runCatching { return lenientJson.decodeFromString<Saved>(text) } }
        return Saved().also { save(it) }
    }

    suspend fun save(s: Saved) {
        // A full disk costs the change after a restart, not the app.
        runCatching { ctx.dataStore.edit { it[STATE] = lenientJson.encodeToString(s) } }.onFailure { if (it !is IOException) throw it }
    }
}

/** Seals tokens with an AES key that never leaves the Android Keystore. */
object Vault {
    private const val ALIAS = "nocturne-tokens"

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).setKeySize(256).build(),
            )
            generateKey()
        }
    }

    fun seal(text: String): String = Cipher.getInstance("AES/GCM/NoPadding").run {
        init(Cipher.ENCRYPT_MODE, key())
        Base64.encodeToString(iv + doFinal(text.toByteArray()), Base64.NO_WRAP)
    }

    /** Null when the key is gone or the text was changed: the account has to sign in again. */
    fun open(sealed: String): String? = runCatching {
        val raw = Base64.decode(sealed, Base64.NO_WRAP)
        Cipher.getInstance("AES/GCM/NoPadding").run {
            init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, raw, 0, 12))
            String(doFinal(raw, 12, raw.size - 12))
        }
    }.getOrNull()
}
