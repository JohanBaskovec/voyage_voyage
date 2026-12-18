package fr.johanbaskovec.voyage.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import androidx.core.content.edit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.security.InvalidKeyException
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

sealed interface TokenRead {
    data class Present(val token: String) : TokenRead
    data object Empty : TokenRead
    data object Invalidated : TokenRead
    data object TransientError : TokenRead
}

/**
 * Garde le jeton de connexion chiffré avec une clé AES du Keystore Android :
 * la clé ne quitte jamais la puce sécurisée du téléphone, et le jeton
 * stocké sur le disque est illisible sans elle.
 */
class TokenStore(context: Context) {
    private val prefs = context.getSharedPreferences("auth", Context.MODE_PRIVATE)
    private val lock = Any()

    @Volatile
    private var cached: String? = null

    /** Vrai si la clé du Keystore a été définitivement invalidée et le jeton effacé. */
    val wasInvalidated: Boolean
        get() = prefs.getBoolean(PREF_INVALIDATED, false)

    fun read(): TokenRead = synchronized(lock) {
        cached?.let { return TokenRead.Present(it) }
        val stored = prefs.getString(PREF_TOKEN, null)
            ?: return if (prefs.getBoolean(PREF_INVALIDATED, false)) TokenRead.Invalidated else TokenRead.Empty
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            if (bytes.size <= IV_LENGTH) throw IllegalArgumentException("truncated token")
            val iv = bytes.copyOfRange(0, IV_LENGTH)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            val token = String(cipher.doFinal(bytes, IV_LENGTH, bytes.size - IV_LENGTH), Charsets.UTF_8)
            cached = token
            TokenRead.Present(token)
        } catch (e: AEADBadTagException) {
            invalidate("bad tag", e)
        } catch (e: KeyPermanentlyInvalidatedException) {
            invalidate("key permanently invalidated", e)
        } catch (e: UnrecoverableKeyException) {
            invalidate("unrecoverable key", e)
        } catch (e: IllegalArgumentException) {
            invalidate("corrupt stored token", e)
        } catch (e: Exception) {
            // Erreur transitoire du Keystore (Direct Boot, Binder…) : on ne supprime pas le jeton.
            Log.w(TAG, "transient keystore error while reading token", e)
            TokenRead.TransientError
        }
    }

    fun get(): String? = (read() as? TokenRead.Present)?.token

    private fun invalidate(reason: String, e: Exception): TokenRead {
        Log.w(TAG, "stored token unusable ($reason), clearing key and token", e)
        deleteKey()
        prefs.edit(commit = true) {
            remove(PREF_TOKEN)
            putBoolean(PREF_INVALIDATED, true)
        }
        cached = null
        return TokenRead.Invalidated
    }

    fun set(token: String) = synchronized(lock) {
        val encrypted = try {
            encrypt(token)
        } catch (e: KeyPermanentlyInvalidatedException) {
            Log.w(TAG, "regenerating permanently invalidated keystore key", e)
            deleteKey()
            encrypt(token)
        } catch (e: UnrecoverableKeyException) {
            Log.w(TAG, "regenerating unrecoverable keystore key", e)
            deleteKey()
            encrypt(token)
        } catch (e: InvalidKeyException) {
            Log.w(TAG, "regenerating invalid keystore key", e)
            deleteKey()
            encrypt(token)
        }
        prefs.edit(commit = true) {
            putString(PREF_TOKEN, Base64.encodeToString(encrypted, Base64.NO_WRAP))
            remove(PREF_INVALIDATED)
        }
        cached = token
    }

    private fun encrypt(token: String): ByteArray {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        return cipher.iv + cipher.doFinal(token.toByteArray(Charsets.UTF_8))
    }

    fun clear() = synchronized(lock) {
        prefs.edit(commit = true) {
            remove(PREF_TOKEN)
            remove(PREF_INVALIDATED)
        }
        cached = null
    }

    suspend fun readAsync(): TokenRead = withContext(Dispatchers.IO) { read() }
    suspend fun getAsync(): String? = withContext(Dispatchers.IO) { get() }
    suspend fun setAsync(token: String) = withContext(Dispatchers.IO) { set(token) }
    suspend fun clearAsync() = withContext(Dispatchers.IO) { clear() }

    private fun deleteKey() {
        try {
            val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
            if (keyStore.containsAlias(KEY_ALIAS)) keyStore.deleteEntry(KEY_ALIAS)
        } catch (e: Exception) {
            Log.w(TAG, "failed to delete keystore key", e)
        }
    }

    private fun key(): SecretKey {
        val keyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }
        (keyStore.getKey(KEY_ALIAS, null) as? SecretKey)?.let { return it }
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
        generator.init(
            KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    private companion object {
        const val TAG = "TokenStore"
        const val KEYSTORE = "AndroidKeyStore"
        const val KEY_ALIAS = "voyage_token_key"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_LENGTH = 12
        const val PREF_TOKEN = "token"
        const val PREF_INVALIDATED = "invalidated"
    }
}
