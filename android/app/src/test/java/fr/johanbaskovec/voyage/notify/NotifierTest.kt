package fr.johanbaskovec.voyage.notify

import android.Manifest
import android.app.Application
import android.app.NotificationManager
import androidx.test.core.app.ApplicationProvider
import androidx.datastore.preferences.core.edit
import fr.johanbaskovec.voyage.data.SettingsRepository
import fr.johanbaskovec.voyage.data.dataStore
import fr.johanbaskovec.voyage.net.ApiClient
import fr.johanbaskovec.voyage.net.PostInDto
import kotlinx.coroutines.runBlocking
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody.Companion.toRequestBody
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.util.UUID

/**
 * Un proche écrit depuis le site : la notification arrive une seule fois,
 * et disparaît quand la conversation est lue. Contre un vrai serveur
 * (VOYAGE_TEST_SERVER, comme ApiClientContractTest).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class NotifierTest {
    private val server: String? = System.getenv("VOYAGE_TEST_SERVER")
    private val user = System.getenv("VOYAGE_TEST_USER") ?: "johan"
    private val password = System.getenv("VOYAGE_TEST_PASSWORD") ?: ""

    @Test
    fun guestMessagesAndCommentsAreNotified() = runBlocking {
        assertFalse("VOYAGE_TEST_SERVER missing in CI", server == null && System.getenv("CI") != null)
        assumeTrue("VOYAGE_TEST_SERVER not set", server != null)
        val server = server!!
        val context = ApplicationProvider.getApplicationContext<Application>()
        shadowOf(context).grantPermissions(Manifest.permission.POST_NOTIFICATIONS)
        Notifier.createChannels(context)
        val manager = context.getSystemService(NotificationManager::class.java)
        val shown = { shadowOf(manager).allNotifications }
        // Les réglages sont partagés par tous les tests du processus : on repart de zéro.
        context.dataStore.edit { it.clear() }
        val store = SettingsRepository(context)
        val api = ApiClient()
        val token = api.login(server, user, password, "notifier-test").token
        val check = suspend { Notifier.check(context, store, api, server, token) }

        // Première vérification : l'historique n'est pas notifié.
        check()
        assertEquals(0, shown().size)

        // Un proche s'inscrit, commente et écrit.
        val http = okhttp3.OkHttpClient()
        fun web(path: String, body: String, cookie: String? = null): Int {
            val b = okhttp3.Request.Builder().url(server + path).header("Origin", server)
                .post(body.toRequestBody("application/json".toMediaType()))
            if (cookie != null) b.header("Cookie", cookie)
            return http.newCall(b.build()).execute().use { it.code }
        }
        val invite = api.createInvitation(server, token, "").url.substringAfter('#')
        val name = "notif" + UUID.randomUUID().toString().take(8)
        val cookie = http.newCall(
            okhttp3.Request.Builder().url("$server/api/v1/join").header("Origin", server)
                .post(
                    """{"token":"$invite","username":"$name","display_name":"Mamie","password":"un mot de passe de test"}"""
                        .toRequestBody("application/json".toMediaType()),
                ).build(),
        ).execute().use { it.header("Set-Cookie")!!.substringBefore(';') }
        val postId = api.savePost(
            server, token,
            PostInDto(UUID.randomUUID().toString(), "Le col", "", 45.0, 3.0, System.currentTimeMillis(), true, emptyList()),
        ).id
        assertEquals(201, web("/api/v1/posts/$postId/comments", """{"body":"Quelle vue !"}""", cookie))
        assertEquals(201, web("/api/v1/messages", """{"body":"Vous êtes où ?"}""", cookie))

        check()
        val message = shown().single { it.channelId == Notifier.CHANNEL_MESSAGES }
        assertEquals("Mamie", message.extras.getString("android.title"))
        assertEquals("Vous êtes où ?", message.extras.getCharSequence("android.text").toString())
        val comments = shown().single { it.channelId == Notifier.CHANNEL_COMMENTS }
        assertEquals("Commentaire de Mamie", comments.extras.getString("android.title"))
        assertTrue(comments.extras.getCharSequence("android.bigText").toString().contains("« Le col »"))

        // Rien de neuf : pas de nouvelle alerte (les notifications restent).
        manager.cancelAll()
        check()
        assertEquals(0, shown().size)

        // Un nouveau message s'affiche ; la conversation lue (par l'autre auteur
        // par exemple), la notification disparaît.
        assertEquals(201, web("/api/v1/messages", """{"body":"Bisous"}""", cookie))
        check()
        assertEquals(1, shown().size)
        val visitorId = api.threads(server, token).first { it.username == name }.visitorId
        api.thread(server, token, visitorId) // marque comme lu
        check()
        assertEquals(0, shown().count { it.channelId == Notifier.CHANNEL_MESSAGES })

        api.deletePost(server, token, postId)
        api.logout(server, token)
        Unit
    }
}
