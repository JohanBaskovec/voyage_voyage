package fr.johanbaskovec.voyage.data

import android.app.Application
import androidx.room.Room
import androidx.room.testing.MigrationTestHelper
import androidx.test.core.app.ApplicationProvider
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Les mises à jour de l'appli gardent les données du téléphone : points pas
 * encore envoyés, posts écrits hors ligne. Vérifié contre les schémas
 * exportés par Room (android/app/schemas).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class DatabaseMigrationTest {
    @get:Rule
    val helper = MigrationTestHelper(InstrumentationRegistry.getInstrumentation(), AppDatabase::class.java)

    private val name = "migration-test.db"

    @Test
    fun version2To3KeepsPostsAndPhotos() {
        helper.createDatabase(name, 2).use { db ->
            db.execSQL(
                "INSERT INTO posts (clientId, title, body, lat, lon, happenedAt, publishNow, updatedAt, dirty, deleted) " +
                    "VALUES ('p1', 'Pau', 'Texte', 43.3, -0.37, 1000, 0, 2000, 1, 0)",
            )
            db.execSQL(
                "INSERT INTO post_photos (clientId, postClientId, position, caption, localPath, width, height) " +
                    "VALUES ('ph1', 'p1', 0, 'Le boulevard', '/data/photo.jpg', 0, 0)",
            )
        }
        helper.runMigrationsAndValidate(name, 3, true, AppDatabase.MIGRATION_2_3).use { db ->
            db.query("SELECT kind, videoPath, videoUrl, durationMs, caption FROM post_photos").use { c ->
                c.moveToFirst()
                assertEquals("photo", c.getString(0))
                assertEquals(true, c.isNull(1) && c.isNull(2) && c.isNull(3))
                assertEquals("Le boulevard", c.getString(4))
            }
        }
        // Lu par Room comme le fera l'appli.
        val room = openWithRoom()
        runBlocking {
            val post = room.posts().get("p1")!!
            assertEquals("Pau", post.post.title)
            assertEquals(true, post.post.dirty)
            val photo = post.photos.single()
            assertEquals(PostPhotoEntity.KIND_PHOTO, photo.kind)
            assertEquals(false, photo.isVideo)
            assertNull(photo.videoPath)
        }
        room.close()
    }

    /** Version 1 (points seulement) : on part du schéma 2 sans les tables des posts. */
    @Test
    fun version1To3KeepsPendingPoints() {
        helper.createDatabase(name, 2).use { db ->
            db.execSQL("DROP TABLE post_photos")
            db.execSQL("DROP TABLE posts")
            db.execSQL(
                "INSERT INTO points (clientId, recordedAt, lat, lon, accuracy, synced) " +
                    "VALUES ('pt1', 1000, 45.0, 3.0, 5.0, 0)",
            )
            db.version = 1
        }
        helper.runMigrationsAndValidate(name, 3, true, AppDatabase.MIGRATION_1_2, AppDatabase.MIGRATION_2_3).close()
        val room = openWithRoom()
        runBlocking {
            assertEquals(1, room.points().unsynced(10).size)
            assertEquals(0, room.posts().all().size)
        }
        room.close()
    }

    @Test
    fun version3To4KeepsPendingPointsWithoutActivity() {
        helper.createDatabase(name, 3).use { db ->
            db.execSQL(
                "INSERT INTO points (clientId, recordedAt, lat, lon, accuracy, speed, synced) " +
                    "VALUES ('pt1', 1000, 43.3, -0.37, 12.0, 1.5, 0)",
            )
        }
        helper.runMigrationsAndValidate(name, 4, true, AppDatabase.MIGRATION_3_4).close()
        val room = openWithRoom()
        runBlocking {
            val point = room.points().unsynced(10).single()
            assertEquals(1.5f, point.speed)
            assertNull(point.activity)
            room.points().insert(point.copy(clientId = "pt2", recordedAt = 2000, activity = "still"))
            assertEquals("still", room.points().last()!!.activity)
        }
        room.close()
    }

    @Test
    fun version4To5AddsPointsIndices() {
        helper.createDatabase(name, 4).use { db ->
            db.execSQL(
                "INSERT INTO points (clientId, recordedAt, lat, lon, accuracy, synced, activity) " +
                    "VALUES ('pt1', 1000, 43.3, -0.37, 12.0, 0, 'walking')",
            )
        }
        helper.runMigrationsAndValidate(name, 5, true, AppDatabase.MIGRATION_4_5).close()
        val room = openWithRoom()
        runBlocking {
            val point = room.points().unsynced(10).single()
            assertEquals("walking", point.activity)
        }
        room.close()
    }

    private fun openWithRoom(): AppDatabase =
        Room.databaseBuilder(ApplicationProvider.getApplicationContext(), AppDatabase::class.java, name)
            .addMigrations(*AppDatabase.MIGRATIONS)
            .allowMainThreadQueries()
            .build()
}
