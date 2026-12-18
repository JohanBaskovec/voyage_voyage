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
import java.security.KeyStore
import java.security.UnrecoverableKeyException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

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
    @Volatile
    var wasInvalidated: Boolean = false
        private set

    fun get(): String? = synchronized(lock) {
        cached?.let { return it }
        val stored = prefs.getString(PREF_TOKEN, null) ?: return null
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            if (bytes.size <= IV_LENGTH) throw IllegalArgumentException("truncated token")
            val iv = bytes.copyOfRange(0, IV_LENGTH)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(bytes, IV_LENGTH, bytes.size - IV_LENGTH), Charsets.UTF_8)
                .also {
                    cached = it
                    wasInvalidated = false
                }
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
            null
        }
    }

    private fun invalidate(reason: String, e: Exception): String? {
        Log.w(TAG, "stored token unusable ($reason), clearing", e)
        wasInvalidated = true
        clear()
        return null
    }

    fun set(token: String) = synchronized(lock) {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val encrypted = cipher.iv + cipher.doFinal(token.toByteArray(Charsets.UTF_8))
        prefs.edit(commit = true) { putString(PREF_TOKEN, Base64.encodeToString(encrypted, Base64.NO_WRAP)) }
        cached = token
        wasInvalidated = false
    }

    fun clear() = synchronized(lock) {
        prefs.edit(commit = true) { remove(PREF_TOKEN) }
        cached = null
    }

    suspend fun getAsync(): String? = withContext(Dispatchers.IO) { get() }
    suspend fun setAsync(token: String) = withContext(Dispatchers.IO) { set(token) }
    suspend fun clearAsync() = withContext(Dispatchers.IO) { clear() }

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
    }
}
