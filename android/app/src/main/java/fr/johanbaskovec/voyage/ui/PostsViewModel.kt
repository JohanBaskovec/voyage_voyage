package fr.johanbaskovec.voyage.ui

import android.annotation.SuppressLint
import android.app.Application
import android.net.Uri
import android.util.Log
import androidx.compose.ui.text.input.TextFieldValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.google.android.gms.location.LocationServices
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.PhotoFiles
import fr.johanbaskovec.voyage.data.PostEntity
import fr.johanbaskovec.voyage.data.PostPhotoEntity
import fr.johanbaskovec.voyage.data.PostWithPhotos
import fr.johanbaskovec.voyage.data.VideoFiles
import fr.johanbaskovec.voyage.data.VideoTooLongException
import fr.johanbaskovec.voyage.sync.SyncScheduler
import fr.johanbaskovec.voyage.tracking.PermissionState
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import java.io.IOException
import java.util.UUID
import kotlin.coroutines.resume

/** Une photo ou une vidéo dans l'éditeur : copie locale et/ou fichier déjà sur le serveur. */
data class EditorPhoto(
    val clientId: String,
    val localPath: String?,
    val serverId: Long?,
    val url: String?,
    val thumbUrl: String?,
    val width: Int,
    val height: Int,
    val caption: String = "",
    val kind: String = PostPhotoEntity.KIND_PHOTO,
    val videoPath: String? = null,
    val videoUrl: String? = null,
    val durationMs: Long? = null,
) {
    val isVideo get() = kind == PostPhotoEntity.KIND_VIDEO

    fun deleteFiles() {
        PhotoFiles.delete(localPath)
        PhotoFiles.delete(videoPath)
    }
}

data class EditorState(
    val clientId: String,
    val isNew: Boolean,
    val serverId: Long? = null,
    val title: String = "",
    val body: TextFieldValue = TextFieldValue(""),
    val lat: Double? = null,
    val lon: Double? = null,
    val happenedAt: Long = System.currentTimeMillis(),
    val publishNow: Boolean = false,
    val photos: List<EditorPhoto> = emptyList(),
    val importing: Int = 0,
    /** Avancement de la compression de la vidéo en cours (0 à 100). */
    val videoProgress: Int? = null,
    val error: String? = null,
    /** Fixé une fois le post enregistré : l'écran se ferme. */
    val saved: Boolean = false,
    /** Modifié depuis l'ouverture (pour confirmer avant d'abandonner). */
    val changed: Boolean = false,
) {
    val hasPlace get() = lat != null && lon != null
    val canSave get() = importing == 0 && hasPlace &&
        (title.isNotBlank() || body.text.isNotBlank() || photos.isNotEmpty())
}

data class PostsState(
    val posts: List<PostWithPhotos> = emptyList(),
    val pending: Int = 0,
    val serverUrl: String = "",
)

class PostsViewModel(app: Application) : AndroidViewModel(app) {
    private val c = app.container
    private val dao = c.database.posts()

    val posts: StateFlow<PostsState> = combine(
        dao.allFlow(),
        dao.pendingCountFlow(),
        c.settings.settings,
    ) { posts, pending, settings ->
        PostsState(posts, pending, settings.serverUrl.trimEnd('/'))
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), PostsState())

    private val _editor = MutableStateFlow<EditorState?>(null)
    val editor: StateFlow<EditorState?> = _editor.asStateFlow()

    /** Ouvre l'éditeur sur un post existant, ou sur un nouveau si [clientId] est null. */
    fun open(clientId: String?) {
        if (_editor.value?.clientId == clientId && clientId != null) return
        if (clientId == null) {
            val state = EditorState(clientId = UUID.randomUUID().toString(), isNew = true)
            _editor.value = state
            viewModelScope.launch { defaultPlace()?.let { (lat, lon) -> setPlaceIfMissing(state.clientId, lat, lon) } }
            return
        }
        viewModelScope.launch {
            val item = dao.get(clientId) ?: return@launch
            val p = item.post
            _editor.value = EditorState(
                clientId = p.clientId,
                isNew = false,
                serverId = p.serverId,
                title = p.title,
                body = TextFieldValue(p.body),
                lat = p.lat,
                lon = p.lon,
                happenedAt = p.happenedAt,
                publishNow = p.publishNow,
                photos = item.photos.map {
                    EditorPhoto(
                        it.clientId, it.localPath, it.serverId, it.url, it.thumbUrl, it.width, it.height, it.caption,
                        it.kind, it.videoPath, it.videoUrl, it.durationMs,
                    )
                },
            )
        }
    }

    fun close() {
        val state = _editor.value ?: return
        // Photos importées pour un post abandonné : on efface les copies.
        if (!state.saved) {
            viewModelScope.launch {
                val kept = dao.photosOf(state.clientId).mapTo(HashSet()) { it.clientId }
                state.photos.filter { it.clientId !in kept }.forEach { it.deleteFiles() }
            }
        }
        _editor.value = null
    }

    private fun edit(block: (EditorState) -> EditorState) = _editor.update { it?.let(block)?.copy(changed = true) }

    fun setTitle(value: String) = edit { it.copy(title = value.take(200)) }
    fun setBody(value: TextFieldValue) = edit { it.copy(body = value) }
    fun setPublishNow(value: Boolean) = edit { it.copy(publishNow = value) }
    fun setHappenedAt(value: Long) = edit { it.copy(happenedAt = value) }
    fun setPlace(lat: Double, lon: Double) = edit { it.copy(lat = lat, lon = lon) }
    fun dismissError() = _editor.update { it?.copy(error = null) }

    private fun setPlaceIfMissing(clientId: String, lat: Double, lon: Double) = _editor.update {
        if (it != null && it.clientId == clientId && !it.hasPlace) it.copy(lat = lat, lon = lon) else it
    }

    fun setCaption(photoId: String, caption: String) = edit { s ->
        s.copy(photos = s.photos.map { if (it.clientId == photoId) it.copy(caption = caption.take(500)) else it })
    }

    fun removePhoto(photoId: String) {
        val state = _editor.value ?: return
        val photo = state.photos.find { it.clientId == photoId } ?: return
        edit { s -> s.copy(photos = s.photos.filterNot { it.clientId == photoId }) }
        // Ajoutée pendant cette modification : sa copie ne sert plus. Sinon,
        // on attend l'enregistrement (l'utilisateur peut encore abandonner).
        viewModelScope.launch {
            if (dao.photosOf(state.clientId).none { it.clientId == photoId }) photo.deleteFiles()
        }
    }

    fun movePhotoFirst(photoId: String) = edit { s ->
        val photo = s.photos.find { it.clientId == photoId } ?: return@edit s
        s.copy(photos = listOf(photo) + s.photos.filterNot { it.clientId == photoId })
    }

    fun addPhotos(uris: List<Uri>) {
        val state = _editor.value ?: return
        val room = 30 - state.photos.size
        val chosen = uris.take(room)
        if (chosen.isEmpty()) return
        edit { it.copy(importing = it.importing + chosen.size) }
        viewModelScope.launch {
            var failed = 0
            var tooLong = 0
            for (uri in chosen) {
                val id = UUID.randomUUID().toString()
                try {
                    val (photo, takenAt) = if (VideoFiles.isVideo(getApplication(), uri)) {
                        edit { if (it.clientId == state.clientId) it.copy(videoProgress = 0) else it }
                        val v = VideoFiles.import(getApplication(), uri, id) { p ->
                            _editor.update { if (it?.clientId == state.clientId) it.copy(videoProgress = p) else it }
                        }
                        EditorPhoto(
                            id, v.poster.path, null, null, null, v.width, v.height,
                            kind = PostPhotoEntity.KIND_VIDEO, videoPath = v.video.path, durationMs = v.durationMs,
                        ) to v.takenAt
                    } else {
                        val imported = PhotoFiles.import(getApplication(), uri, id)
                        EditorPhoto(id, imported.file.path, null, null, null, imported.width, imported.height) to
                            imported.takenAt
                    }
                    var added = false
                    edit { s ->
                        if (s.clientId != state.clientId) return@edit s
                        added = true
                        // Nouveau post sans photo : la date de la première photo devient celle du post.
                        val date = if (s.isNew && s.photos.isEmpty()) takenAt ?: s.happenedAt else s.happenedAt
                        s.copy(photos = s.photos + photo, happenedAt = date)
                    }
                    // Éditeur fermé entre-temps : la copie ne sert plus.
                    if (!added) photo.deleteFiles()
                } catch (e: VideoTooLongException) {
                    tooLong++
                } catch (e: IOException) {
                    Log.w("PostsViewModel", "import failed", e)
                    failed++
                } catch (e: SecurityException) {
                    Log.w("PostsViewModel", "import refused", e)
                    failed++
                } finally {
                    _editor.update {
                        if (it?.clientId == state.clientId) it.copy(importing = it.importing - 1, videoProgress = null) else it
                    }
                }
            }
            val errors = buildList {
                if (failed > 0) add("$failed fichier(s) n'ont pas pu être ajoutés.")
                if (tooLong > 0) {
                    add(
                        "Les vidéos de plus de 5 minutes ne sont pas acceptées : mettez-les sur YouTube " +
                            "et collez le lien seul sur une ligne du texte, il deviendra un lecteur.",
                    )
                }
                if (uris.size > room) add("30 photos et vidéos au maximum par post.")
            }
            if (errors.isNotEmpty()) _editor.update { it?.copy(error = errors.joinToString("\n\n")) }
        }
    }

    /** Enregistre sur le téléphone, puis envoie dès que possible. */
    fun save() {
        val s = _editor.value ?: return
        if (!s.canSave) return
        viewModelScope.launch {
            val previous = dao.photosOf(s.clientId)
            val authorName = dao.get(s.clientId)?.post?.authorName ?: c.settings.current().displayName
            val post = PostEntity(
                clientId = s.clientId,
                serverId = s.serverId,
                title = s.title.trim(),
                body = s.body.text.trimEnd(),
                lat = s.lat!!,
                lon = s.lon!!,
                happenedAt = s.happenedAt,
                publishNow = s.publishNow,
                authorName = authorName,
                updatedAt = System.currentTimeMillis(),
                dirty = true,
            )
            val photos = s.photos.mapIndexed { i, ph ->
                PostPhotoEntity(
                    clientId = ph.clientId,
                    postClientId = s.clientId,
                    position = i,
                    caption = ph.caption.trim(),
                    localPath = ph.localPath,
                    serverId = ph.serverId,
                    url = ph.url,
                    thumbUrl = ph.thumbUrl,
                    width = ph.width,
                    height = ph.height,
                    kind = ph.kind,
                    videoPath = ph.videoPath,
                    videoUrl = ph.videoUrl,
                    durationMs = ph.durationMs,
                )
            }
            dao.save(post, photos)
            previous.filter { old -> photos.none { it.clientId == old.clientId } }
                .forEach { it.deleteFiles() }
            SyncScheduler.syncAfterEdit(getApplication())
            edit { it.copy(saved = true) }
        }
    }

    fun delete() {
        val s = _editor.value ?: return
        viewModelScope.launch {
            val existing = dao.get(s.clientId)?.post
            if (existing?.serverId == null) {
                dao.photosOf(s.clientId).forEach { it.deleteFiles() }
                dao.deletePhotosOf(s.clientId)
                dao.delete(s.clientId)
            } else {
                dao.upsert(existing.copy(deleted = true, updatedAt = System.currentTimeMillis()))
                SyncScheduler.syncAfterEdit(getApplication())
            }
            edit { it.copy(saved = true) }
        }
    }

    fun retrySync() = SyncScheduler.syncAfterEdit(getApplication())

    /** Lieu proposé pour un nouveau post : la position du téléphone. */
    @SuppressLint("MissingPermission")
    private suspend fun defaultPlace(): Pair<Double, Double>? {
        if (PermissionState.of(getApplication()).fineLocation) {
            val loc = suspendCancellableCoroutine { cont ->
                LocationServices.getFusedLocationProviderClient(getApplication<Application>())
                    .lastLocation
                    .addOnSuccessListener { cont.resume(it) }
                    .addOnFailureListener { cont.resume(null) }
            }
            if (loc != null && System.currentTimeMillis() - loc.time < 30 * 60_000) {
                return loc.latitude to loc.longitude
            }
        }
        return c.database.points().last()?.let { it.lat to it.lon }
    }
}
