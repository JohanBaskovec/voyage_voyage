package fr.johanbaskovec.voyage.sync

import android.app.Application
import androidx.room.Room
import androidx.test.core.app.ApplicationProvider
import fr.johanbaskovec.voyage.data.AppDatabase
import fr.johanbaskovec.voyage.data.PostEntity
import fr.johanbaskovec.voyage.data.PostPhotoEntity
import fr.johanbaskovec.voyage.net.ApiClient
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.PhotoRefDto
import fr.johanbaskovec.voyage.net.PostInDto
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.io.File
import java.nio.file.Files
import java.util.UUID

/**
 * Synchronisation des posts écrits hors ligne, contre un vrai serveur (comme
 * ApiClientContractTest ; ignoré si VOYAGE_TEST_SERVER n'est pas défini).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class PostSyncTest {
    private val server: String? = System.getenv("VOYAGE_TEST_SERVER")
    private val user = System.getenv("VOYAGE_TEST_USER") ?: "johan"
    private val password = System.getenv("VOYAGE_TEST_PASSWORD") ?: ""

    private lateinit var db: AppDatabase
    private lateinit var files: File
    private val api = ApiClient()

    @Before
    fun setUp() {
        db = Room.inMemoryDatabaseBuilder(ApplicationProvider.getApplicationContext(), AppDatabase::class.java)
            .allowMainThreadQueries()
            .build()
        files = Files.createTempDirectory("postsync").toFile()
    }

    @After
    fun tearDown() {
        db.close()
        files.deleteRecursively()
    }

    /** Copie un fichier de e2e/fixtures, comme une photo importée dans l'appli. */
    private fun fixture(name: String): File {
        val source = listOf("../../e2e/fixtures", "../e2e/fixtures", "e2e/fixtures")
            .map { File(it, name) }
            .first { it.exists() }
        return source.copyTo(File(files, UUID.randomUUID().toString() + "-" + name))
    }

    private fun newPost(title: String, lat: Double = 45.76) = PostEntity(
        clientId = UUID.randomUUID().toString(),
        title = title,
        body = "Écrit hors ligne",
        lat = lat,
        lon = 4.83,
        happenedAt = System.currentTimeMillis() - 3_600_000,
        updatedAt = System.currentTimeMillis(),
    )

    @Test
    fun offlinePostsReachTheServerAndComeBack() = runBlocking {
        // En CI le serveur de test est toujours lancé : ne pas sauter le test en silence.
        assertFalse("VOYAGE_TEST_SERVER missing in CI", server == null && System.getenv("CI") != null)
        assumeTrue("VOYAGE_TEST_SERVER not set", server != null)
        val server = server!!
        val token = api.login(server, user, password, "postsync-test").token
        val dao = db.posts()

        // 1. Un post écrit hors ligne, avec une photo et une vidéo.
        val post = newPost("Lyon hors ligne")
        val photo = PostPhotoEntity(
            clientId = UUID.randomUUID().toString(), postClientId = post.clientId, position = 0,
            caption = "Fourvière", localPath = fixture("photo.jpg").path,
        )
        val video = PostPhotoEntity(
            clientId = UUID.randomUUID().toString(), postClientId = post.clientId, position = 1,
            localPath = fixture("poster.jpg").path, kind = PostPhotoEntity.KIND_VIDEO,
            videoPath = fixture("clip.mp4").path, durationMs = 2000,
        )
        dao.save(post, listOf(photo, video))
        // Un post refusé par le serveur (coordonnées impossibles) ne bloque pas les autres.
        val broken = newPost("Cassé", lat = 123.0)
        dao.save(broken, emptyList())

        PostSync.run(db, api, server, token)

        val synced = dao.get(post.clientId)!!
        assertFalse(synced.post.dirty)
        assertNull(synced.post.syncError)
        val serverId = assertNotNullAndGet(synced.post.serverId)
        assertEquals(listOf("Fourvière", ""), synced.photos.map { it.caption })
        assertTrue(synced.photos.all { it.serverId != null && it.url != null })
        assertNotNull(synced.photos[1].videoUrl)
        // Les fichiers locaux restent (ils seront purgés après deux semaines).
        assertTrue(File(synced.photos[0].localPath!!).exists())
        val brokenNow = dao.get(broken.clientId)!!
        assertTrue(brokenNow.post.dirty)
        assertNotNull(brokenNow.post.syncError)
        dao.delete(broken.clientId)

        val remote = api.posts(server, token).first { it.clientId == post.clientId }
        assertEquals(serverId, remote.id)
        assertEquals(listOf("photo", "video"), remote.photos.map { it.kind })

        // 2. Modifié sur le téléphone : renvoyé, sans renvoyer les photos.
        dao.upsert(synced.post.copy(title = "Lyon, place Bellecour", dirty = true, updatedAt = System.currentTimeMillis()))
        PostSync.run(db, api, server, token)
        assertEquals("Lyon, place Bellecour", api.posts(server, token).first { it.id == serverId }.title)
        assertEquals(remote.photos.map { it.id }, api.posts(server, token).first { it.id == serverId }.photos.map { it.id })

        // 3. Modifié sur l'autre téléphone : récupéré ici.
        api.savePost(
            server, token,
            PostInDto(
                clientId = post.clientId, title = "Lyon (corrigé par Léa)", body = "Nouveau texte",
                lat = post.lat, lon = post.lon, happenedAt = post.happenedAt, publishNow = false,
                photos = remote.photos.take(1).map { PhotoRefDto(it.id, it.caption) },
            ),
        )
        PostSync.run(db, api, server, token)
        val pulled = dao.get(post.clientId)!!
        assertEquals("Lyon (corrigé par Léa)", pulled.post.title)
        assertEquals("Nouveau texte", pulled.post.body)
        assertEquals(1, pulled.photos.size)
        // La vidéo retirée ailleurs : ses fichiers locaux sont effacés.
        assertFalse(File(video.videoPath!!).exists())

        // 4. Écrit sur l'autre téléphone : apparaît ici.
        val elsewhere = UUID.randomUUID().toString()
        val created = api.savePost(
            server, token,
            PostInDto(elsewhere, "Écrit par Léa", "", 44.0, 4.0, System.currentTimeMillis(), true, emptyList()),
        )
        PostSync.run(db, api, server, token)
        assertEquals("Écrit par Léa", dao.get(elsewhere)!!.post.title)
        assertNotNull(dao.get(elsewhere)!!.post.publicAt)

        // 5. Supprimé sur l'autre téléphone : disparaît ici, avec ses fichiers.
        api.deletePost(server, token, serverId)
        PostSync.run(db, api, server, token)
        assertNull(dao.get(post.clientId))
        assertFalse(File(photo.localPath!!).exists())

        // 6. Supprimé sur ce téléphone : supprimé sur le serveur.
        dao.upsert(dao.get(elsewhere)!!.post.copy(deleted = true))
        PostSync.run(db, api, server, token)
        assertNull(dao.get(elsewhere))
        assertTrue(api.posts(server, token).none { it.id == created.id })
        try {
            api.deletePost(server, token, created.id)
            fail("le post devrait déjà être supprimé")
        } catch (e: ApiException) {
            assertEquals(404, e.status)
        }
        api.logout(server, token)
    }

    private fun assertNotNullAndGet(value: Long?): Long {
        assertNotNull(value)
        return value!!
    }
}
