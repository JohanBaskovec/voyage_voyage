package fr.johanbaskovec.voyage.ui

import android.content.Context
import android.os.Looper
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.test.core.app.ApplicationProvider
import androidx.work.Configuration
import androidx.work.WorkManager
import fr.johanbaskovec.voyage.VoyageApp
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

class TestVoyageApp : VoyageApp() {
    override fun scheduleSync() = Unit
}

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = TestVoyageApp::class)
class PostsViewModelTest {
    private lateinit var app: TestVoyageApp

    @Before
    fun setUp() {
        app = ApplicationProvider.getApplicationContext()
        if (!WorkManager.isInitialized()) {
            WorkManager.initialize(app, Configuration.Builder().build())
        }
        app.getSharedPreferences("post_draft", Context.MODE_PRIVATE).edit().clear().commit()
    }

    @Test
    fun draftSurvivesProcessDeathAndIsClearedOnClose() {
        val vm1 = PostsViewModel(app)
        vm1.open(null)
        vm1.setTitle("Col du Tourmalet")
        vm1.setBody(TextFieldValue("Superbe montée sous le soleil"))
        vm1.setPlace(42.908, 0.145)
        vm1.setHappenedAt(1_700_000_000_000L)

        val originalId = vm1.editor.value!!.clientId

        // Nouvelle instance de ViewModel (comme après une mort du processus).
        val vm2 = PostsViewModel(app)
        vm2.open(null)
        val restored = vm2.editor.value
        assertNotNull(restored)
        assertEquals(originalId, restored!!.clientId)
        assertEquals("Col du Tourmalet", restored.title)
        assertEquals("Superbe montée sous le soleil", restored.body.text)
        assertEquals(42.908, restored.lat!!, 1e-6)
        assertEquals(0.145, restored.lon!!, 1e-6)
        assertEquals(1_700_000_000_000L, restored.happenedAt)
        assertTrue(restored.changed)
        assertTrue(restored.dateManuallySet)

        // Fermeture explicite : le brouillon est effacé.
        vm2.close()
        assertNull(vm2.editor.value)
        val vm3 = PostsViewModel(app)
        vm3.open(null)
        assertEquals("", vm3.editor.value!!.title)
    }

    @Test
    fun movingCursorInBodyDoesNotMarkPostChanged() {
        val vm = PostsViewModel(app)
        vm.open(null)
        assertFalse(vm.editor.value!!.changed)
        // Déplacement du curseur sans modifier le texte.
        vm.setBody(TextFieldValue("", TextRange(0)))
        assertFalse(vm.editor.value!!.changed)
        // Modification réelle du texte.
        vm.setBody(TextFieldValue("Bonjour", TextRange(7)))
        assertTrue(vm.editor.value!!.changed)
    }

    @Test
    fun openingMissingPostSignalsEditorMissing() {
        val vm = PostsViewModel(app)
        vm.open("post-inexistant")
        repeat(40) {
            shadowOf(Looper.getMainLooper()).idle()
            if (vm.editorMissing.value) return@repeat
            Thread.sleep(25)
        }
        assertTrue(vm.editorMissing.value)
        assertNull(vm.editor.value)
        vm.consumeEditorMissing()
        assertFalse(vm.editorMissing.value)
    }

    @Test
    fun savePreservesConcurrentlySyncedServerId() {
        val dao = app.container.database.posts()
        val clientId = "post-sync-race"
        kotlinx.coroutines.runBlocking {
            dao.save(
                fr.johanbaskovec.voyage.data.PostEntity(
                    clientId = clientId,
                    serverId = null,
                    title = "Brouillon local",
                    body = "Texte initial",
                    lat = 45.0,
                    lon = 3.0,
                    happenedAt = 1_700_000_000_000L,
                    publishNow = false,
                    updatedAt = 1_700_000_000_000L,
                    dirty = true,
                ),
                emptyList(),
            )
        }

        val vm = PostsViewModel(app)
        vm.open(clientId)
        repeat(40) {
            shadowOf(Looper.getMainLooper()).idle()
            if (vm.editor.value != null) return@repeat
            Thread.sleep(25)
        }
        assertNotNull(vm.editor.value)
        assertNull(vm.editor.value!!.serverId)

        // PostSync termine l'envoi en arrière-plan pendant que l'utilisateur édite.
        kotlinx.coroutines.runBlocking {
            dao.setUploaded(clientId, 42L, 1_700_000_100_000L, "Johan", 1_700_000_000_000L, 1_700_000_050_000L)
        }

        vm.setTitle("Titre corrigé")
        vm.save()
        repeat(40) {
            shadowOf(Looper.getMainLooper()).idle()
            if (vm.editor.value?.saved == true) return@repeat
            Thread.sleep(25)
        }
        assertTrue(vm.editor.value?.saved == true)

        val stored = kotlinx.coroutines.runBlocking { dao.getPost(clientId) }
        assertNotNull(stored)
        assertEquals(42L, stored!!.serverId)
        assertEquals("Titre corrigé", stored.title)
        assertTrue(stored.dirty)
    }

    @Test
    fun retrySyncClearsSyncErrorsSoDirtyPostsAreRetried() {
        val dao = app.container.database.posts()
        val clientId = "post-sync-error"
        kotlinx.coroutines.runBlocking {
            dao.save(
                fr.johanbaskovec.voyage.data.PostEntity(
                    clientId = clientId,
                    title = "En échec",
                    body = "Texte",
                    lat = 45.0,
                    lon = 3.0,
                    happenedAt = 1_700_000_000_000L,
                    updatedAt = 1_700_000_000_000L,
                    dirty = true,
                    syncError = "Erreur temporaire",
                ),
                emptyList(),
            )
            assertTrue(dao.dirty().none { it.post.clientId == clientId })
        }

        val vm = PostsViewModel(app)
        vm.retrySync()
        repeat(40) {
            shadowOf(Looper.getMainLooper()).idle()
            val p = kotlinx.coroutines.runBlocking { dao.getPost(clientId) }
            if (p?.syncError == null) return@repeat
            Thread.sleep(25)
        }

        val retried = kotlinx.coroutines.runBlocking { dao.getPost(clientId) }
        assertNotNull(retried)
        assertNull(retried!!.syncError)
        assertTrue(kotlinx.coroutines.runBlocking { dao.dirty().any { it.post.clientId == clientId } })
    }

    @Test
    fun openingAnotherPostClearsPreviousDraft() {
        val vm = PostsViewModel(app)
        vm.open(null)
        vm.setTitle("Ancien brouillon")
        assertNotNull(app.getSharedPreferences("post_draft", Context.MODE_PRIVATE).getString("draft", null))

        vm.open("autre-post-inexistant")
        assertNull(app.getSharedPreferences("post_draft", Context.MODE_PRIVATE).getString("draft", null))
    }
}
