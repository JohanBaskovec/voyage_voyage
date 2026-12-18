package fr.johanbaskovec.voyage.data

import android.content.Context
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Room
import androidx.room.RoomDatabase
import androidx.room.migration.Migration
import androidx.sqlite.db.SupportSQLiteDatabase
import kotlinx.coroutines.flow.Flow

/**
 * Une position GPS enregistrée sur le téléphone. Elle reste ici jusqu'à ce
 * qu'elle soit envoyée au serveur (synced = true), puis est effacée après
 * quelques semaines.
 */
@Entity(
    tableName = "points",
    indices = [Index("recordedAt"), Index("synced", "recordedAt")],
)
data class PointEntity(
    /** UUID généré sur le téléphone : le serveur ignore les doublons. */
    @PrimaryKey val clientId: String,
    /** Millisecondes Unix (UTC). */
    val recordedAt: Long,
    val lat: Double,
    val lon: Double,
    val accuracy: Float?,
    val altitude: Double?,
    val speed: Float?,
    val bearing: Float?,
    val synced: Boolean = false,
    /** Activité détectée par les capteurs (« still », « walking »…), si connue. */
    val activity: String? = null,
)

@Dao
interface PointDao {
    @Insert
    suspend fun insert(point: PointEntity)

    @Query("SELECT * FROM points WHERE synced = 0 ORDER BY recordedAt LIMIT :limit")
    suspend fun unsynced(limit: Int): List<PointEntity>

    @Query("UPDATE points SET synced = 1 WHERE clientId IN (:ids)")
    suspend fun markSynced(ids: List<String>)

    @Query("DELETE FROM points WHERE synced = 1 AND recordedAt < :before")
    suspend fun purgeSynced(before: Long)

    @Query("SELECT * FROM points ORDER BY recordedAt DESC LIMIT 1")
    suspend fun last(): PointEntity?

    @Query("SELECT * FROM points ORDER BY recordedAt DESC LIMIT 1")
    fun lastFlow(): Flow<PointEntity?>

    @Query("SELECT COUNT(*) FROM points WHERE synced = 0")
    fun pendingCountFlow(): Flow<Int>

    @Query("SELECT COUNT(*) FROM points WHERE recordedAt >= :since")
    fun countSinceFlow(since: Long): Flow<Int>
}

@Database(
    entities = [PointEntity::class, PostEntity::class, PostPhotoEntity::class],
    version = 5,
    exportSchema = true,
)
abstract class AppDatabase : RoomDatabase() {
    abstract fun points(): PointDao
    abstract fun posts(): PostDao

    companion object {
        fun create(context: Context): AppDatabase =
            Room.databaseBuilder(context, AppDatabase::class.java, "voyage.db")
                .addMigrations(*MIGRATIONS)
                .build()

        val MIGRATIONS get() = arrayOf(MIGRATION_1_2, MIGRATION_2_3, MIGRATION_3_4, MIGRATION_4_5)

        /** Version 5 : index sur la table points pour éviter les parcours complets. */
        val MIGRATION_4_5 = object : Migration(4, 5) {
            override fun migrate(db: SupportSQLiteDatabase) {
                db.execSQL("CREATE INDEX IF NOT EXISTS `index_points_recordedAt` ON `points` (`recordedAt`)")
                db.execSQL("CREATE INDEX IF NOT EXISTS `index_points_synced_recordedAt` ON `points` (`synced`, `recordedAt`)")
            }
        }

        /** Version 4 : activité détectée avec chaque position. */
        val MIGRATION_3_4 = object : Migration(3, 4) {
            override fun migrate(db: SupportSQLiteDatabase) {
                db.execSQL("ALTER TABLE `points` ADD COLUMN `activity` TEXT")
            }
        }

        /** Version 3 : vidéos. */
        val MIGRATION_2_3 = object : Migration(2, 3) {
            override fun migrate(db: SupportSQLiteDatabase) {
                db.execSQL("ALTER TABLE `post_photos` ADD COLUMN `kind` TEXT NOT NULL DEFAULT 'photo'")
                db.execSQL("ALTER TABLE `post_photos` ADD COLUMN `videoPath` TEXT")
                db.execSQL("ALTER TABLE `post_photos` ADD COLUMN `videoUrl` TEXT")
                db.execSQL("ALTER TABLE `post_photos` ADD COLUMN `durationMs` INTEGER")
            }
        }

        /** Version 2 : posts. Les points en attente d'envoi sont conservés. */
        val MIGRATION_1_2 = object : Migration(1, 2) {
            override fun migrate(db: SupportSQLiteDatabase) {
                MIGRATION_1_2_SQL.forEach(db::execSQL)
            }
        }
    }
}

/** Copié du schéma exporté par Room (schemas/…/2.json). */
internal val MIGRATION_1_2_SQL = listOf(
    "CREATE TABLE IF NOT EXISTS `posts` (`clientId` TEXT NOT NULL, `serverId` INTEGER, `title` TEXT NOT NULL, `body` TEXT NOT NULL, `lat` REAL NOT NULL, `lon` REAL NOT NULL, `happenedAt` INTEGER NOT NULL, `publishNow` INTEGER NOT NULL, `authorName` TEXT, `publicAt` INTEGER, `updatedAt` INTEGER NOT NULL, `dirty` INTEGER NOT NULL, `deleted` INTEGER NOT NULL, `syncError` TEXT, PRIMARY KEY(`clientId`))",
    "CREATE TABLE IF NOT EXISTS `post_photos` (`clientId` TEXT NOT NULL, `postClientId` TEXT NOT NULL, `position` INTEGER NOT NULL, `caption` TEXT NOT NULL, `localPath` TEXT, `serverId` INTEGER, `url` TEXT, `thumbUrl` TEXT, `width` INTEGER NOT NULL, `height` INTEGER NOT NULL, PRIMARY KEY(`clientId`))",
    "CREATE INDEX IF NOT EXISTS `index_post_photos_postClientId` ON `post_photos` (`postClientId`)",
)
