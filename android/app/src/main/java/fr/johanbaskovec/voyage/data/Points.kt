package fr.johanbaskovec.voyage.data

import android.content.Context
import androidx.room.Dao
import androidx.room.Database
import androidx.room.Entity
import androidx.room.Insert
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Room
import androidx.room.RoomDatabase
import kotlinx.coroutines.flow.Flow

/**
 * Une position GPS enregistrée sur le téléphone. Elle reste ici jusqu'à ce
 * qu'elle soit envoyée au serveur (synced = true), puis est effacée après
 * quelques semaines.
 */
@Entity(tableName = "points")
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

@Database(entities = [PointEntity::class], version = 1, exportSchema = false)
abstract class AppDatabase : RoomDatabase() {
    abstract fun points(): PointDao

    companion object {
        fun create(context: Context): AppDatabase =
            Room.databaseBuilder(context, AppDatabase::class.java, "voyage.db").build()
    }
}
