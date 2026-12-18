package fr.johanbaskovec.voyage.data

import android.content.Context
import androidx.datastore.preferences.core.Preferences
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.longPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import fr.johanbaskovec.voyage.tracking.TrackingMode
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map

// internal : les tests repartent de réglages vides (une seule instance par processus).
internal val Context.dataStore by preferencesDataStore(name = "settings")

const val DEFAULT_SERVER_URL = "https://voyage.johanbaskovec.fr"

data class AppSettings(
    val serverUrl: String = DEFAULT_SERVER_URL,
    val username: String? = null,
    val displayName: String? = null,
    val trackingEnabled: Boolean = false,
    val trackingMode: TrackingMode = TrackingMode.NORMAL,
    val lastSyncAt: Long? = null,
    val lastSyncError: String? = null,
    /** Vrai quand le serveur a refusé le jeton (appareil révoqué...). */
    val needsLogin: Boolean = false,
    /** Dernier commentaire vu dans l'écran Commentaires (pour compter les nouveaux). */
    val lastSeenCommentId: Long = 0,
    /** Ce qui a déjà été notifié (voir NotifyPlanner). */
    val notifiedMessagesAt: Long = 0,
    val notifiedCommentId: Long = 0,
    val notifyInitialized: Boolean = false,
)

/** Réglages non secrets de l'appli (le jeton est dans [TokenStore]). */
class SettingsRepository(private val context: Context) {
    private object Keys {
        val serverUrl = stringPreferencesKey("server_url")
        val username = stringPreferencesKey("username")
        val displayName = stringPreferencesKey("display_name")
        val trackingEnabled = booleanPreferencesKey("tracking_enabled")
        val trackingMode = stringPreferencesKey("tracking_mode")
        val lastSyncAt = longPreferencesKey("last_sync_at")
        val lastSyncError = stringPreferencesKey("last_sync_error")
        val needsLogin = booleanPreferencesKey("needs_login")
        val lastSeenCommentId = longPreferencesKey("last_seen_comment_id")
        val notifiedMessagesAt = longPreferencesKey("notified_messages_at")
        val notifiedCommentId = longPreferencesKey("notified_comment_id")
        val notifyInitialized = booleanPreferencesKey("notify_initialized")
    }

    val settings: Flow<AppSettings> = context.dataStore.data.map { it.toSettings() }

    suspend fun current(): AppSettings = settings.first()

    private fun Preferences.toSettings() = AppSettings(
        serverUrl = this[Keys.serverUrl] ?: DEFAULT_SERVER_URL,
        username = this[Keys.username],
        displayName = this[Keys.displayName],
        trackingEnabled = this[Keys.trackingEnabled] ?: false,
        trackingMode = this[Keys.trackingMode]
            ?.let { name -> TrackingMode.entries.find { it.name == name } }
            ?: TrackingMode.NORMAL,
        lastSyncAt = this[Keys.lastSyncAt],
        lastSyncError = this[Keys.lastSyncError],
        needsLogin = this[Keys.needsLogin] ?: false,
        lastSeenCommentId = this[Keys.lastSeenCommentId] ?: 0,
        notifiedMessagesAt = this[Keys.notifiedMessagesAt] ?: 0,
        notifiedCommentId = this[Keys.notifiedCommentId] ?: 0,
        notifyInitialized = this[Keys.notifyInitialized] ?: false,
    )

    suspend fun setLoggedIn(serverUrl: String, username: String, displayName: String) {
        context.dataStore.edit {
            it[Keys.serverUrl] = serverUrl
            it[Keys.username] = username
            it[Keys.displayName] = displayName
            it[Keys.needsLogin] = false
            it.remove(Keys.lastSyncError)
        }
    }

    suspend fun setLoggedOut() {
        context.dataStore.edit {
            it.remove(Keys.username)
            it.remove(Keys.displayName)
            it[Keys.trackingEnabled] = false
            it[Keys.needsLogin] = false
            it.remove(Keys.lastSyncAt)
            it.remove(Keys.lastSyncError)
            it.remove(Keys.lastSeenCommentId)
            it.remove(Keys.notifiedMessagesAt)
            it.remove(Keys.notifiedCommentId)
            it.remove(Keys.notifyInitialized)
        }
    }

    suspend fun setLastSeenCommentId(id: Long) {
        context.dataStore.edit { it[Keys.lastSeenCommentId] = maxOf(id, it[Keys.lastSeenCommentId] ?: 0) }
    }

    /** Ne recule jamais : un vieux résultat ne fait pas renotifier. */
    suspend fun setNotified(messagesAt: Long, commentId: Long) {
        context.dataStore.edit {
            it[Keys.notifiedMessagesAt] = maxOf(messagesAt, it[Keys.notifiedMessagesAt] ?: 0)
            it[Keys.notifiedCommentId] = maxOf(commentId, it[Keys.notifiedCommentId] ?: 0)
            it[Keys.notifyInitialized] = true
        }
    }

    suspend fun setNeedsLogin() {
        context.dataStore.edit { it[Keys.needsLogin] = true }
    }

    suspend fun setTrackingEnabled(enabled: Boolean) {
        context.dataStore.edit { it[Keys.trackingEnabled] = enabled }
    }

    suspend fun setTrackingMode(mode: TrackingMode) {
        context.dataStore.edit { it[Keys.trackingMode] = mode.name }
    }

    suspend fun setSyncResult(at: Long, error: String?) {
        context.dataStore.edit {
            if (error == null) {
                it[Keys.lastSyncAt] = at
                it.remove(Keys.lastSyncError)
            } else {
                it[Keys.lastSyncError] = error
            }
        }
    }
}
