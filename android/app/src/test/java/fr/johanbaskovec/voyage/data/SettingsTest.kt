package fr.johanbaskovec.voyage.data

import android.app.Application
import androidx.test.core.app.ApplicationProvider
import androidx.datastore.preferences.core.edit
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class SettingsTest {
    @Test
    fun lastSeenCommentNeverGoesBack() = runBlocking {
        ApplicationProvider.getApplicationContext<Application>().dataStore.edit { it.clear() }
        val settings = SettingsRepository(ApplicationProvider.getApplicationContext())
        assertEquals(0L, settings.current().lastSeenCommentId)
        settings.setLastSeenCommentId(12)
        // Une réponse publiée depuis l'appli (id plus petit, liste en retard) ne fait pas reculer.
        settings.setLastSeenCommentId(7)
        assertEquals(12L, settings.current().lastSeenCommentId)
        settings.setLastSeenCommentId(15)
        assertEquals(15L, settings.current().lastSeenCommentId)
    }

    @Test
    fun loginAndLogout() = runBlocking {
        ApplicationProvider.getApplicationContext<Application>().dataStore.edit { it.clear() }
        val settings = SettingsRepository(ApplicationProvider.getApplicationContext())
        settings.setLoggedIn("https://voyage.exemple.fr", "johan", "Johan")
        settings.setTrackingEnabled(true)
        settings.setLastSeenCommentId(42)
        settings.setNotified(messagesAt = 1234L, commentId = 42L)
        settings.setNeedsLogin()
        assertEquals(true, settings.current().needsLogin)
        settings.setLoggedIn("https://voyage.exemple.fr", "johan", "Johan")
        assertEquals(false, settings.current().needsLogin)
        assertEquals("Johan", settings.current().displayName)
        settings.setLoggedOut()
        val s = settings.current()
        assertEquals(null, s.username)
        // Plus d'enregistrement du trajet sans compte, et repères de notification réinitialisés.
        assertEquals(false, s.trackingEnabled)
        assertEquals(false, s.notifyInitialized)
        assertEquals(0L, s.notifiedMessagesAt)
        assertEquals(0L, s.notifiedCommentId)
        assertEquals(0L, s.lastSeenCommentId)
        assertEquals("https://voyage.exemple.fr", s.serverUrl)
    }
}
