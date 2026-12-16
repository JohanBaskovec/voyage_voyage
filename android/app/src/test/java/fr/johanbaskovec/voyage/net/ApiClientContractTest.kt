package fr.johanbaskovec.voyage.net

import fr.johanbaskovec.voyage.data.PointEntity
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Test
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
}
