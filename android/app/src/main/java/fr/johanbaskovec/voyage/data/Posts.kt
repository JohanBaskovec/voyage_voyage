package fr.johanbaskovec.voyage.data

import androidx.room.ColumnInfo
import androidx.room.Dao
import androidx.room.Embedded
import androidx.room.Entity
import androidx.room.Index
import androidx.room.Insert
import androidx.room.OnConflictStrategy
import androidx.room.PrimaryKey
import androidx.room.Query
import androidx.room.Relation
import androidx.room.Transaction
import androidx.room.Upsert
import kotlinx.coroutines.flow.Flow

/**
 * Un post, écrit sur ce téléphone ou reçu du serveur. Les modifications sont
 * enregistrées ici d'abord (dirty = true), puis envoyées dès qu'il y a du
 * réseau : on peut écrire en pleine montagne.
 */
@Entity(tableName = "posts")
data class PostEntity(
    /** UUID choisi sur le téléphone : renvoyer le post le met à jour. */
    @PrimaryKey val clientId: String,
    val serverId: Long? = null,
    val title: String = "",
    val body: String = "",
    val lat: Double,
    val lon: Double,
    /** Moment raconté (ms) : le délai de publication part de là. */
    val happenedAt: Long,
    val publishNow: Boolean = false,
    val authorName: String? = null,
    /** Moment où le post devient public, d'après le serveur. */
    val publicAt: Long? = null,
    val updatedAt: Long,
    /** Modifié ici et pas encore envoyé. */
    val dirty: Boolean = true,
    /** Supprimé ici, suppression pas encore envoyée. */
    val deleted: Boolean = false,
    /** Dernière erreur d'envoi propre à ce post (photo illisible...). */
    val syncError: String? = null,
)

/** Une photo ou une vidéo d'un post. */
@Entity(tableName = "post_photos", indices = [Index("postClientId")])
data class PostPhotoEntity(
    @PrimaryKey val clientId: String,
    val postClientId: String,
    val position: Int,
    val caption: String = "",
    /**
     * Copie réduite sur le téléphone (null pour une photo reçue du serveur).
     * Pour une vidéo : son image d'aperçu.
     */
    val localPath: String? = null,
    val serverId: Long? = null,
    /** Chemins sur le serveur (/media/...). */
    val url: String? = null,
    val thumbUrl: String? = null,
    val width: Int = 0,
    val height: Int = 0,
    /** « photo » ou « video ». */
    @ColumnInfo(defaultValue = "photo") val kind: String = KIND_PHOTO,
    /** Vidéo compressée sur le téléphone. */
    val videoPath: String? = null,
    val videoUrl: String? = null,
    val durationMs: Long? = null,
) {
    val isVideo get() = kind == KIND_VIDEO

    /** Efface les copies sur le téléphone. */
    fun deleteFiles() {
        PhotoFiles.delete(localPath)
        PhotoFiles.delete(videoPath)
    }

    companion object {
        const val KIND_PHOTO = "photo"
        const val KIND_VIDEO = "video"
    }
}

data class PostWithPhotos(
    @Embedded val post: PostEntity,
    @Relation(parentColumn = "clientId", entityColumn = "postClientId")
    val photosUnsorted: List<PostPhotoEntity>,
) {
    val photos: List<PostPhotoEntity> get() = photosUnsorted.sortedBy { it.position }
}

@Dao
interface PostDao {
    @Transaction
    @Query("SELECT * FROM posts WHERE deleted = 0 ORDER BY happenedAt DESC")
    fun allFlow(): Flow<List<PostWithPhotos>>

    @Query("SELECT * FROM posts WHERE clientId = :clientId")
    suspend fun getPost(clientId: String): PostEntity?

    @Transaction
    @Query("SELECT * FROM posts WHERE clientId = :clientId")
    suspend fun get(clientId: String): PostWithPhotos?

    @Transaction
    @Query("SELECT * FROM posts WHERE dirty = 1 AND deleted = 0 AND syncError IS NULL ORDER BY updatedAt")
    suspend fun dirty(): List<PostWithPhotos>

    @Query("SELECT * FROM posts WHERE deleted = 1")
    suspend fun deletedPending(): List<PostEntity>

    @Query("SELECT * FROM posts")
    suspend fun all(): List<PostEntity>

    @Query("SELECT COUNT(*) FROM posts WHERE dirty = 1 OR deleted = 1")
    fun pendingCountFlow(): Flow<Int>

    @Upsert
    suspend fun upsert(post: PostEntity)

    @Insert(onConflict = OnConflictStrategy.REPLACE)
    suspend fun insertPhotos(photos: List<PostPhotoEntity>)

    @Query("SELECT * FROM post_photos WHERE postClientId = :postClientId")
    suspend fun photosOf(postClientId: String): List<PostPhotoEntity>

    @Query("DELETE FROM post_photos WHERE postClientId = :postClientId")
    suspend fun deletePhotosOf(postClientId: String)

    @Query("DELETE FROM posts WHERE clientId = :clientId")
    suspend fun delete(clientId: String)

    @Query(
        "UPDATE post_photos SET serverId = :serverId, url = :url, thumbUrl = :thumbUrl, videoUrl = :videoUrl " +
            "WHERE clientId = :clientId",
    )
    suspend fun setPhotoUploaded(clientId: String, serverId: Long, url: String, thumbUrl: String, videoUrl: String?)

    @Query(
        "UPDATE posts SET serverId = :serverId, publicAt = :publicAt, authorName = :authorName, " +
            "dirty = CASE WHEN updatedAt = :sentUpdatedAt THEN 0 ELSE dirty END, " +
            "updatedAt = CASE WHEN updatedAt = :sentUpdatedAt THEN :serverUpdatedAt ELSE updatedAt END, " +
            "syncError = NULL " +
            "WHERE clientId = :clientId",
    )
    suspend fun setUploaded(
        clientId: String,
        serverId: Long,
        publicAt: Long,
        authorName: String,
        sentUpdatedAt: Long,
        serverUpdatedAt: Long,
    )

    /** Photos envoyées depuis longtemps dont la copie locale peut être effacée. */
    @Query(
        "SELECT p.* FROM post_photos p JOIN posts q ON q.clientId = p.postClientId " +
            "WHERE p.serverId IS NOT NULL AND (p.localPath IS NOT NULL OR p.videoPath IS NOT NULL) " +
            "AND q.dirty = 0 AND q.updatedAt < :before",
    )
    suspend fun oldLocalPhotos(before: Long): List<PostPhotoEntity>

    @Query("UPDATE post_photos SET localPath = NULL, videoPath = NULL WHERE clientId = :clientId")
    suspend fun clearLocalPath(clientId: String)

    @Query("UPDATE posts SET syncError = :error WHERE clientId = :clientId")
    suspend fun setSyncError(clientId: String, error: String?)

    @Query("UPDATE posts SET syncError = NULL WHERE syncError IS NOT NULL")
    suspend fun clearSyncErrors()

    /** Remplace un post et ses photos (enregistrement depuis l'éditeur ou le serveur). */
    @Transaction
    suspend fun save(post: PostEntity, photos: List<PostPhotoEntity>) {
        upsert(post)
        deletePhotosOf(post.clientId)
        insertPhotos(photos)
    }
}
