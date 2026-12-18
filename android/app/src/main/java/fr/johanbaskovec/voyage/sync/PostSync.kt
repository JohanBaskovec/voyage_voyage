package fr.johanbaskovec.voyage.sync

import android.util.Log
import androidx.room.withTransaction
import fr.johanbaskovec.voyage.AppContainer
import fr.johanbaskovec.voyage.data.AppDatabase
import fr.johanbaskovec.voyage.data.PostDao
import fr.johanbaskovec.voyage.data.PostEntity
import fr.johanbaskovec.voyage.data.PostPhotoEntity
import fr.johanbaskovec.voyage.net.ApiClient
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.PhotoRefDto
import fr.johanbaskovec.voyage.net.PostDto
import fr.johanbaskovec.voyage.net.PostInDto
import java.io.File
import java.io.FileNotFoundException

/**
 * Synchronise les posts avec le serveur :
 * 1. envoie les suppressions faites sur le téléphone ;
 * 2. envoie les posts modifiés (photos d'abord, puis le texte) ;
 * 3. récupère les posts du serveur, dont ceux écrits sur l'autre téléphone.
 *
 * Tout est idempotent : après une coupure, on recommence sans doublon.
 */
object PostSync {
    private const val TAG = "PostSync"
    private const val KEEP_LOCAL_MS = 14L * 24 * 3600 * 1000

    suspend fun run(c: AppContainer, server: String, token: String) = run(c.database, c.api, server, token)

    suspend fun run(database: AppDatabase, api: ApiClient, server: String, token: String) {
        val dao = database.posts()

        for (post in dao.deletedPending()) {
            post.serverId?.let { id ->
                try {
                    api.deletePost(server, token, id)
                } catch (e: ApiException) {
                    if (e.status != 404) throw e
                }
            }
            removeLocally(database, dao, post.clientId)
        }

        for (item in dao.dirty()) {
            val post = item.post
            try {
                val refs = item.photos.map { photo ->
                    val id = photo.serverId ?: run {
                        val path = photo.localPath
                            ?: throw FileNotFoundException("photo ${photo.clientId} has no file")
                        val posterFile = File(path)
                        if (!posterFile.isFile) {
                            throw FileNotFoundException("photo ${photo.clientId} missing on disk")
                        }
                        val dto = if (photo.isVideo) {
                            val videoPath = photo.videoPath
                                ?: throw FileNotFoundException("video ${photo.clientId} has no file")
                            val videoFile = File(videoPath)
                            if (!videoFile.isFile) {
                                throw FileNotFoundException("video ${photo.clientId} missing on disk")
                            }
                            api.uploadVideo(server, token, photo.clientId, videoFile, posterFile, photo.durationMs)
                        } else {
                            api.uploadPhoto(server, token, photo.clientId, posterFile)
                        }
                        dao.setPhotoUploaded(photo.clientId, dto.id, dto.url, dto.thumbUrl, dto.videoUrl)
                        dto.id
                    }
                    PhotoRefDto(id, photo.caption)
                }
                val saved = api.savePost(
                    server,
                    token,
                    PostInDto(
                        clientId = post.clientId,
                        title = post.title,
                        body = post.body,
                        lat = post.lat,
                        lon = post.lon,
                        happenedAt = post.happenedAt,
                        publishNow = post.publishNow,
                        photos = refs,
                    ),
                )
                dao.setUploaded(
                    post.clientId,
                    saved.id,
                    saved.publicAt,
                    saved.author.displayName,
                    post.updatedAt,
                    saved.updatedAt,
                )
                Log.i(TAG, "post ${post.clientId} uploaded as ${saved.id}")
            } catch (e: ApiException) {
                // Refus définitif (photo illisible, fichier trop lourd, texte trop long...) :
                // on le signale sur ce post et on passe aux suivants sans bloquer toute la sync.
                if (e.status in 400..499 && e.status != 401 && e.status != 408 && e.status != 429) {
                    dao.setSyncError(post.clientId, e.message)
                } else {
                    throw e
                }
            } catch (e: FileNotFoundException) {
                Log.w(TAG, "missing local file for post ${post.clientId}", e)
                dao.setSyncError(post.clientId, "Photo ou vidéo introuvable sur le téléphone.")
            } catch (e: IllegalStateException) {
                dao.setSyncError(post.clientId, "Photo introuvable sur le téléphone.")
            }
        }

        pull(database, dao, api.posts(server, token))

        // Les photos et vidéos envoyées depuis deux semaines sont relues depuis le serveur.
        for (photo in dao.oldLocalPhotos(System.currentTimeMillis() - KEEP_LOCAL_MS)) {
            photo.deleteFiles()
            dao.clearLocalPath(photo.clientId)
        }
    }

    private suspend fun pull(database: AppDatabase, dao: PostDao, remote: List<PostDto>) {
        for (r in remote) {
            val staleFiles = database.withTransaction {
                val l = dao.getPost(r.clientId)
                // Modifié ou supprimé ici entre-temps : la version du téléphone partira au prochain envoi.
                if (l != null && (l.dirty || l.deleted)) return@withTransaction emptyList()
                if (l != null && l.serverId == r.id && l.updatedAt == r.updatedAt && l.publicAt == r.publicAt) {
                    return@withTransaction emptyList()
                }

                val known = dao.photosOf(r.clientId).associateBy { it.clientId }
                val photos = r.photos.mapIndexed { i, ph ->
                    PostPhotoEntity(
                        clientId = ph.clientId,
                        postClientId = r.clientId,
                        position = i,
                        caption = ph.caption,
                        localPath = known[ph.clientId]?.localPath,
                        serverId = ph.id,
                        url = ph.url,
                        thumbUrl = ph.thumbUrl,
                        width = ph.width,
                        height = ph.height,
                        kind = ph.kind,
                        videoPath = known[ph.clientId]?.videoPath,
                        videoUrl = ph.videoUrl,
                        durationMs = ph.durationMs,
                    )
                }
                val toDelete = known.values.filter { k -> photos.none { it.clientId == k.clientId } }
                dao.save(
                    PostEntity(
                        clientId = r.clientId,
                        serverId = r.id,
                        title = r.title,
                        body = r.body,
                        lat = r.lat,
                        lon = r.lon,
                        happenedAt = r.happenedAt,
                        publishNow = r.publishNow,
                        authorName = r.author.displayName,
                        publicAt = r.publicAt,
                        updatedAt = r.updatedAt,
                        dirty = false,
                    ),
                    photos,
                )
                toDelete
            }
            staleFiles.forEach { it.deleteFiles() }
        }
        // Supprimés sur le serveur (par l'autre téléphone) : revérifié dans une transaction.
        val remoteIds = remote.mapTo(HashSet()) { it.clientId }
        val candidates = dao.all()
            .filter { it.serverId != null && !it.dirty && !it.deleted && it.clientId !in remoteIds }
        for (candidate in candidates) {
            val files = database.withTransaction {
                val fresh = dao.getPost(candidate.clientId) ?: return@withTransaction emptyList()
                if (fresh.serverId == null || fresh.dirty || fresh.deleted) return@withTransaction emptyList()
                val photos = dao.photosOf(fresh.clientId)
                dao.deletePhotosOf(fresh.clientId)
                dao.delete(fresh.clientId)
                photos
            }
            files.forEach { it.deleteFiles() }
        }
    }

    private suspend fun removeLocally(database: AppDatabase, dao: PostDao, clientId: String) {
        val photos = database.withTransaction {
            val list = dao.photosOf(clientId)
            dao.deletePhotosOf(clientId)
            dao.delete(clientId)
            list
        }
        photos.forEach { it.deleteFiles() }
    }
}
