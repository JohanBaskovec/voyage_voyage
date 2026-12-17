package fr.johanbaskovec.voyage.net

import fr.johanbaskovec.voyage.data.PointEntity
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assert.assertFalse
import org.junit.Assume.assumeTrue
import org.junit.Test
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.File
import java.util.UUID

/**
 * Vérifie que l'appli et le serveur parlent le même langage, contre un vrai
 * serveur. Ignoré si VOYAGE_TEST_SERVER n'est pas défini. Exemple :
 *
 *   VOYAGE_TEST_SERVER=http://127.0.0.1:8080 VOYAGE_TEST_USER=johan \
 *   VOYAGE_TEST_PASSWORD=... ./gradlew testDebugUnitTest
 */
class ApiClientContractTest {
    private val server: String? = System.getenv("VOYAGE_TEST_SERVER")
    private val user = System.getenv("VOYAGE_TEST_USER") ?: "johan"
    private val password = System.getenv("VOYAGE_TEST_PASSWORD") ?: ""

    @Test
    fun loginUploadDevicesLogout() = runBlocking {
        // En CI le serveur de test est toujours lancé : ne pas sauter le test en silence.
        assertFalse("VOYAGE_TEST_SERVER missing in CI", server == null && System.getenv("CI") != null)
        assumeTrue("VOYAGE_TEST_SERVER not set", server != null)
        val server = server!!
        val api = ApiClient()

        val login = api.login(server, user, password, "contract-test")
        assertTrue(login.token.startsWith("vv_"))
        assertEquals(user, login.user.username)

        val point = PointEntity(
            clientId = UUID.randomUUID().toString(),
            recordedAt = System.currentTimeMillis() - 1_000,
            lat = 45.0,
            lon = 3.0,
            accuracy = 5f,
            altitude = 420.0,
            speed = null,
            bearing = 90f,
            activity = "still",
        )
        val first = api.uploadPoints(server, login.token, listOf(point))
        assertEquals(1, first.received)
        assertEquals(1L, first.inserted)
        val again = api.uploadPoints(server, login.token, listOf(point))
        assertEquals(0L, again.inserted)

        val before = api.siteSettings(server, login.token)
        val changed = api.setPublicDelay(server, login.token, 0)
        assertEquals(0, changed.publicDelayHours)
        assertEquals(0, api.siteSettings(server, login.token).publicDelayHours)

        // Statistiques publiques : avec un délai nul, le point ci-dessus compte.
        val stats = api.stats(server)
        assertEquals(96, stats.departements.total)
        assertTrue(stats.days >= 1)
        assertTrue(stats.departements.list.isNotEmpty())
        assertTrue(stats.departements.list.all { it.status == "crossed" || it.status == "slept" })
        // Une date de départ dans le futur cache tout ; l'effacer remet tout.
        val tomorrow = java.time.LocalDate.now().plusDays(2).toString()
        try {
            assertEquals(tomorrow, api.setTripStart(server, login.token, tomorrow).tripStart)
            assertEquals(tomorrow, api.siteSettings(server, login.token).tripStart)
            val hidden = api.stats(server)
            assertEquals(null, hidden.firstDate)
            assertEquals(0, hidden.departements.crossed)
        } finally {
            assertEquals(null, api.setTripStart(server, login.token, null).tripStart)
        }
        assertEquals(stats.departements.crossed, api.stats(server).departements.crossed)
        api.setPublicDelay(server, login.token, before.publicDelayHours)
        try {
            api.setPublicDelay(server, login.token, before.maxPublicDelayHours + 1)
            fail("delay above the maximum should be refused")
        } catch (e: ApiException) {
            assertEquals(400, e.status)
        }

        // Photo, puis post qui la cite, puis suppression.
        val jpeg = File.createTempFile("contract", ".jpg")
        val image = java.awt.image.BufferedImage(640, 480, java.awt.image.BufferedImage.TYPE_INT_RGB)
        javax.imageio.ImageIO.write(image, "jpg", jpeg)
        val photoId = UUID.randomUUID().toString()
        val photo = api.uploadPhoto(server, login.token, photoId, jpeg)
        assertEquals(photoId, photo.clientId)
        assertEquals(640, photo.width)
        val postId = UUID.randomUUID().toString()
        val saved = api.savePost(
            server,
            login.token,
            PostInDto(postId, "Titre", "**Texte**", 45.0, 3.0, System.currentTimeMillis(), false, listOf(PhotoRefDto(photo.id, "légende"))),
        )
        assertEquals(postId, saved.clientId)
        assertEquals("légende", saved.photos.single().caption)
        assertTrue(api.posts(server, login.token).any { it.id == saved.id })
        api.deletePost(server, login.token, saved.id)
        assertTrue(api.posts(server, login.token).none { it.id == saved.id })

        // Vidéo de 9 Mo (3 morceaux) dont le premier morceau est déjà arrivé,
        // comme après une coupure : l'envoi doit reprendre au bon endroit.
        val video = File.createTempFile("contract", ".mp4")
        val bytes = ByteArray(9 * 1024 * 1024) { (it % 251).toByte() }
        byteArrayOf(0, 0, 0, 0x18, 'f'.code.toByte(), 't'.code.toByte(), 'y'.code.toByte(), 'p'.code.toByte())
            .copyInto(bytes)
        video.writeBytes(bytes)
        val videoId = UUID.randomUUID().toString()
        val firstChunk = okhttp3.Request.Builder()
            .url("$server/api/v1/videos/$videoId?offset=0")
            .header("Authorization", "Bearer ${login.token}")
            .put(bytes.copyOf(4 * 1024 * 1024).toRequestBody())
            .build()
        okhttp3.OkHttpClient().newCall(firstChunk).execute().use { assertEquals(200, it.code) }
        val uploaded = api.uploadVideo(server, login.token, videoId, video, jpeg, 42_000)
        assertEquals("video", uploaded.kind)
        assertEquals(42_000L, uploaded.durationMs)
        assertTrue(uploaded.videoUrl!!.endsWith(".mp4"))
        // Déjà complète : renvoie la même vidéo sans rien renvoyer.
        assertEquals(uploaded.id, api.uploadVideo(server, login.token, videoId, video, jpeg, 42_000).id)
        val served = okhttp3.OkHttpClient().newCall(
            okhttp3.Request.Builder().url(server + uploaded.videoUrl).build(),
        ).execute().use { it.body.bytes() }
        assertTrue(served.contentEquals(bytes))
        video.delete()
        jpeg.delete()

        val devices = api.devices(server, login.token)
        assertTrue(devices.any { it.current && it.id == login.deviceId && it.name == "contract-test" })

        api.logout(server, login.token)
        try {
            api.devices(server, login.token)
            fail("token should be revoked")
        } catch (e: ApiException) {
            assertTrue(e.isUnauthorized)
        }

        try {
            api.login(server, user, "definitely wrong password", "x")
            fail("login should fail")
        } catch (e: ApiException) {
            assertEquals(401, e.status)
            assertEquals("unauthorized", e.message)
        }
    }

    /** Invitation → compte invité (côté site) → commentaire et message → réponses depuis l'appli. */
    @Test
    fun guestsCommentsAndMessages() = runBlocking {
        // En CI le serveur de test est toujours lancé : ne pas sauter le test en silence.
        assertFalse("VOYAGE_TEST_SERVER missing in CI", server == null && System.getenv("CI") != null)
        assumeTrue("VOYAGE_TEST_SERVER not set", server != null)
        val server = server!!
        val api = ApiClient()
        val token = api.login(server, user, password, "contract-test").token
        val http = okhttp3.OkHttpClient()
        val jsonType = "application/json".toMediaType()
        fun web(path: String, body: String, cookie: String? = null): okhttp3.Response {
            val b = okhttp3.Request.Builder().url(server + path)
                .header("Origin", server)
                .post(body.toRequestBody(jsonType))
            if (cookie != null) b.header("Cookie", cookie)
            return http.newCall(b.build()).execute()
        }

        val link = api.createInvitation(server, token, "Contrat")
        val invite = link.url.substringAfter('#')
        assertTrue(link.url.contains("/join#vv_"))
        assertTrue(api.invitations(server, token).any { it.id == link.id && it.status == "pending" })

        val name = "contrat" + UUID.randomUUID().toString().take(8)
        val cookie = web(
            "/api/v1/join",
            """{"token":"$invite","username":"$name","display_name":"Contrat","password":"un mot de passe de test"}""",
        ).use { res ->
            assertEquals(200, res.code)
            res.header("Set-Cookie")!!.substringBefore(';')
        }

        // Un post publié tout de suite, à commenter.
        val postId = api.savePost(
            server, token,
            PostInDto(UUID.randomUUID().toString(), "Contrat", "", 45.0, 3.0, System.currentTimeMillis(), true, emptyList()),
        ).id
        web("/api/v1/posts/$postId/comments", """{"body":"Coucou"}""", cookie).use { assertEquals(201, it.code) }
        web("/api/v1/messages", """{"body":"Bon voyage"}""", cookie).use { assertEquals(201, it.code) }

        val inbox = api.inbox(server, token, 0)
        assertTrue(inbox.unreadMessages >= 1 && inbox.newComments >= 1)
        val comment = api.recentComments(server, token).first { it.author == "Contrat" }
        assertEquals(postId, comment.postId)
        val reply = api.postComment(server, token, postId, "Merci !")
        assertTrue(reply.isAuthor)
        api.deleteComment(server, token, reply.id)
        api.deleteComment(server, token, comment.id)
        api.deletePost(server, token, postId)

        val thread = api.threads(server, token).first { it.username == name }
        assertEquals(1, thread.unread)
        val detail = api.thread(server, token, thread.visitorId)
        assertEquals("Bon voyage", detail.messages.single().body)
        val after = api.reply(server, token, thread.visitorId, "Merci, à bientôt")
        assertEquals(2, after.messages.size)
        assertTrue(!after.messages.last().fromVisitor)

        val visitor = api.visitors(server, token).first { it.username == name }
        assertEquals("Contrat", visitor.invitedAs)
        assertTrue(api.passwordLink(server, token, visitor.id).url.contains("/join#vv_"))
        api.setBlocked(server, token, visitor.id, true)
        assertTrue(api.visitors(server, token).first { it.id == visitor.id }.disabledAt != null)
        api.setBlocked(server, token, visitor.id, false)

        val unused = api.createInvitation(server, token, "")
        api.revokeInvitation(server, token, unused.id)
        assertEquals("revoked", api.invitations(server, token).first { it.id == unused.id }.status)
        api.logout(server, token)
    }
}
