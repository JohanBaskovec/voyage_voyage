package fr.johanbaskovec.voyage.ui

import android.annotation.SuppressLint
import android.app.Application
import android.content.Context
import android.net.Uri
import android.util.Log
import androidx.compose.ui.text.input.TextFieldValue
import androidx.core.content.edit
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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.IOException
import java.util.UUID
import kotlin.coroutines.resume

/** Une photo ou une vidéo dans l'éditeur : copie locale et/ou fichier déjà sur le serveur. */
@Serializable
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
    val saving: Boolean = false,
    /** Fixé une fois le post enregistré : l'écran se ferme. */
    val saved: Boolean = false,
    /** Modifié depuis l'ouverture (pour confirmer avant d'abandonner). */
    val changed: Boolean = false,
    /** Vrai si l'utilisateur a choisi la date à la main (ne pas écraser par EXIF). */
    val dateManuallySet: Boolean = false,
) {
    val hasPlace get() = lat != null && lon != null
    val canSave get() = !saving && importing == 0 && hasPlace &&
        (title.isNotBlank() || body.text.isNotBlank() || photos.isNotEmpty())
}

@Serializable
private data class SavedDraft(
    val clientId: String,
    val isNew: Boolean,
    val serverId: Long? = null,
    val title: String = "",
    val body: String = "",
    val lat: Double? = null,
    val lon: Double? = null,
    val happenedAt: Long,
    val publishNow: Boolean = false,
    val photos: List<EditorPhoto> = emptyList(),
    val changed: Boolean = false,
    val dateManuallySet: Boolean = false,
)

data class PostsState(
    val posts: List<PostWithPhotos> = emptyList(),
    val pending: Int = 0,
    val serverUrl: String = "",
)

class PostsViewModel(app: Application) : AndroidViewModel(app) {
    private val c = app.container
    private val dao = c.database.posts()
    private val draftPrefs = app.getSharedPreferences("post_draft", Context.MODE_PRIVATE)
    private val draftJson = Json { ignoreUnknownKeys = true }

    private var openJob: Job? = null
    private val importJobs = mutableListOf<Job>()

    private fun cancelImports() {
        importJobs.forEach { it.cancel() }
        importJobs.clear()
    }

    private fun cleanupAbandoned(state: EditorState?) {
        if (state != null && !state.saved && !state.saving) {
            viewModelScope.launch {
                val kept = dao.photosOf(state.clientId).mapTo(HashSet()) { it.clientId }
                state.photos.filter { it.clientId !in kept }.forEach { it.deleteFiles() }
            }
        }
    }

    val posts: StateFlow<PostsState> = combine(
        dao.allFlow(),
        dao.pendingCountFlow(),
        c.settings.settings,
    ) { posts, pending, settings ->
        PostsState(posts, pending, settings.serverUrl.trimEnd('/'))
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), PostsState())

    private val _editor = MutableStateFlow<EditorState?>(null)
    val editor: StateFlow<EditorState?> = _editor.asStateFlow()

    /** Vrai si un post demandé n'existe plus en base (supprimé entre-temps). */
    private val _editorMissing = MutableStateFlow(false)
    val editorMissing: StateFlow<Boolean> = _editorMissing.asStateFlow()

    fun consumeEditorMissing() {
        _editorMissing.value = false
    }

    /** Ouvre l'éditeur sur un post existant, ou sur un nouveau si [clientId] est null. */
    fun open(clientId: String?) {
        _editorMissing.value = false
        if (_editor.value?.clientId == clientId && clientId != null) return
        if (clientId == null && _editor.value?.isNew == true) return

        // Si un autre éditeur était encore en mémoire (ex. quitté via notification), on le nettoie.
        val previous = _editor.value
        if (previous != null) {
            cancelImports()
            if (loadDraft()?.clientId == previous.clientId) clearDraft()
            cleanupAbandoned(previous)
        }

        // Restaure le brouillon en cours après une mort du processus.
        loadDraft()?.takeIf { (clientId == null && it.isNew) || (clientId != null && it.clientId == clientId) }
            ?.let { draft ->
                openJob?.cancel()
                val restored = draft.toEditorState()
                _editor.value = restored
                if (!restored.hasPlace) {
                    openJob = viewModelScope.launch {
                        defaultPlace()?.let { (lat, lon) -> setPlaceIfMissing(draft.clientId, lat, lon) }
                    }
                }
                return
            }

        openJob?.cancel()
        if (clientId == null) {
            val state = EditorState(clientId = UUID.randomUUID().toString(), isNew = true)
            _editor.value = state
            saveDraft(state)
            openJob = viewModelScope.launch {
                defaultPlace()?.let { (lat, lon) -> setPlaceIfMissing(state.clientId, lat, lon) }
            }
            return
        }
        _editor.value = null
        openJob = viewModelScope.launch {
            val item = dao.get(clientId)
            if (item == null) {
                _editorMissing.value = true
                return@launch
            }
            val p = item.post
            val state = EditorState(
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
            _editor.value = state
            saveDraft(state)
        }
    }

    fun close() {
        val state = _editor.value
        if (state?.saving == true) return
        openJob?.cancel()
        cancelImports()
        clearDraft()
        _editor.value = null
        cleanupAbandoned(state)
    }

    fun resetForLogout() {
        val state = _editor.value
        openJob?.cancel()
        cancelImports()
        clearDraft()
        _editor.value = null
        _editorMissing.value = false
        cleanupAbandoned(state)
    }

    private fun edit(block: (EditorState) -> EditorState) {
        var next: EditorState? = null
        _editor.update { cur ->
            if (cur == null || cur.saving) return@update cur
            block(cur).copy(changed = true).also { next = it }
        }
        next?.let(::saveDraft)
    }

    fun setTitle(value: String) = edit { it.copy(title = value.take(200)) }

    fun setBody(value: TextFieldValue) {
        var persist: EditorState? = null
        _editor.update { cur ->
            if (cur == null || cur.saving) return@update cur
            val textChanged = value.text != cur.body.text
            cur.copy(body = value, changed = cur.changed || textChanged).also {
                if (textChanged) persist = it
            }
        }
        persist?.let(::saveDraft)
    }

    fun setPublishNow(value: Boolean) = edit { it.copy(publishNow = value) }
    fun setHappenedAt(value: Long) = edit { it.copy(happenedAt = value, dateManuallySet = true) }
    fun setPlace(lat: Double, lon: Double) = edit { it.copy(lat = lat, lon = lon) }
    fun dismissError() = _editor.update { it?.copy(error = null) }

    private fun setPlaceIfMissing(clientId: String, lat: Double, lon: Double) {
        var updated: EditorState? = null
        _editor.update {
            if (it != null && it.clientId == clientId && !it.hasPlace) {
                it.copy(lat = lat, lon = lon).also { next -> updated = next }
            } else {
                it
            }
        }
        updated?.let(::saveDraft)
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
        if (uris.isEmpty()) return
        // Si Android a tué le processus pendant le sélecteur photo, on restaure d'abord le brouillon.
        val state = _editor.value ?: loadDraft()?.toEditorState()?.also { restored ->
            _editor.value = restored
            if (!restored.hasPlace) {
                openJob = viewModelScope.launch {
                    defaultPlace()?.let { (lat, lon) -> setPlaceIfMissing(restored.clientId, lat, lon) }
                }
            }
        } ?: return
        if (state.saving) return
        val room = (MAX_MEDIA - state.photos.size - state.importing).coerceAtLeast(0)
        if (room == 0) {
            _editor.update {
                if (it?.clientId == state.clientId) it.copy(error = "$MAX_MEDIA photos et vidéos au maximum par post.") else it
            }
            return
        }
        val chosen = uris.take(room)
        _editor.update {
            if (it?.clientId == state.clientId) it.copy(importing = it.importing + chosen.size) else it
        }
        val prev = importJobs.lastOrNull()
        var job: Job? = null
        job = viewModelScope.launch(start = CoroutineStart.LAZY) {
            try {
                prev?.join()
                var failed = 0
                var tooLong = 0
                for (uri in chosen) {
                    val id = UUID.randomUUID().toString()
                    try {
                        val (photo, takenAt) = if (VideoFiles.isVideo(getApplication(), uri)) {
                            _editor.update { if (it?.clientId == state.clientId) it.copy(videoProgress = 0) else it }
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
                        var updatedState: EditorState? = null
                        _editor.update { s ->
                            if (s == null || s.clientId != state.clientId) return@update s
                            added = true
                            // Nouveau post sans photo et date non choisie à la main : date de la 1re photo (bornée au présent).
                            val safeTakenAt = takenAt?.coerceAtMost(System.currentTimeMillis())
                            val date = if (s.isNew && s.photos.isEmpty() && !s.dateManuallySet && safeTakenAt != null) {
                                safeTakenAt
                            } else {
                                s.happenedAt
                            }
                            s.copy(photos = s.photos + photo, happenedAt = date, changed = true).also { updatedState = it }
                        }
                        updatedState?.let(::saveDraft)
                        // Éditeur fermé entre-temps : la copie ne sert plus.
                        if (!added) photo.deleteFiles()
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: VideoTooLongException) {
                        tooLong++
                    } catch (e: IOException) {
                        Log.w(TAG, "import failed", e)
                        failed++
                    } catch (e: SecurityException) {
                        Log.w(TAG, "import refused", e)
                        failed++
                    } finally {
                        _editor.update {
                            if (it?.clientId == state.clientId) {
                                it.copy(importing = (it.importing - 1).coerceAtLeast(0), videoProgress = null)
                            } else {
                                it
                            }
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
                    if (uris.size > room) add("$MAX_MEDIA photos et vidéos au maximum par post.")
                }
                if (errors.isNotEmpty()) {
                    _editor.update {
                        if (it?.clientId == state.clientId) it.copy(error = errors.joinToString("\n\n")) else it
                    }
                }
            } finally {
                job?.let(importJobs::remove)
            }
        }
        importJobs.add(job)
        job.start()
    }

    /** Enregistre sur le téléphone, puis envoie dès que possible. */
    fun save() {
        val s = _editor.value ?: return
        if (!s.canSave) return
        _editor.update { if (it?.clientId == s.clientId) it.copy(saving = true) else it }
        viewModelScope.launch {
            val existingItem = dao.get(s.clientId)
            val previous = existingItem?.photos ?: dao.photosOf(s.clientId)
            val prevById = previous.associateBy { it.clientId }
            val existingPost = existingItem?.post
            val authorName = existingPost?.authorName ?: c.settings.current().displayName
            // Préserve les identifiants serveur si une synchronisation a abouti pendant l'édition.
            val post = PostEntity(
                clientId = s.clientId,
                serverId = s.serverId ?: existingPost?.serverId,
                title = s.title.trim(),
                body = s.body.text.trimEnd(),
                lat = s.lat!!,
                lon = s.lon!!,
                happenedAt = s.happenedAt,
                publishNow = s.publishNow,
                publicAt = existingPost?.publicAt,
                authorName = authorName,
                updatedAt = System.currentTimeMillis(),
                dirty = true,
            )
            val photos = s.photos.mapIndexed { i, ph ->
                val prev = prevById[ph.clientId]
                PostPhotoEntity(
                    clientId = ph.clientId,
                    postClientId = s.clientId,
                    position = i,
                    caption = ph.caption.trim(),
                    localPath = ph.localPath ?: prev?.localPath,
                    serverId = ph.serverId ?: prev?.serverId,
                    url = ph.url ?: prev?.url,
                    thumbUrl = ph.thumbUrl ?: prev?.thumbUrl,
                    width = ph.width,
                    height = ph.height,
                    kind = ph.kind,
                    videoPath = ph.videoPath ?: prev?.videoPath,
                    videoUrl = ph.videoUrl ?: prev?.videoUrl,
                    durationMs = ph.durationMs ?: prev?.durationMs,
                )
            }
            dao.save(post, photos)
            previous.filter { old -> photos.none { it.clientId == old.clientId } }
                .forEach { it.deleteFiles() }
            clearDraft()
            SyncScheduler.syncAfterEdit(getApplication())
            _editor.update { if (it?.clientId == s.clientId) it.copy(saving = false, saved = true) else it }
        }
    }

    fun delete() {
        val s = _editor.value ?: return
        if (s.saving) return
        cancelImports()
        _editor.update { if (it?.clientId == s.clientId) it.copy(saving = true) else it }
        viewModelScope.launch {
            val existing = dao.get(s.clientId)?.post
            val storedPhotos = dao.photosOf(s.clientId)
            val storedIds = storedPhotos.mapTo(HashSet()) { it.clientId }
            // Efface aussi les fichiers importés pendant cette édition non enregistrée.
            s.photos.filter { it.clientId !in storedIds }.forEach { it.deleteFiles() }
            if (existing?.serverId == null) {
                storedPhotos.forEach { it.deleteFiles() }
                dao.deletePhotosOf(s.clientId)
                dao.delete(s.clientId)
            } else {
                dao.upsert(existing.copy(deleted = true, updatedAt = System.currentTimeMillis()))
                SyncScheduler.syncAfterEdit(getApplication())
            }
            clearDraft()
            _editor.update { if (it?.clientId == s.clientId) it.copy(saving = false, saved = true) else it }
        }
    }

    fun retrySync() {
        viewModelScope.launch {
            dao.clearSyncErrors()
            SyncScheduler.syncAfterEdit(getApplication())
        }
    }

    private fun saveDraft(state: EditorState) {
        val draft = SavedDraft(
            clientId = state.clientId,
            isNew = state.isNew,
            serverId = state.serverId,
            title = state.title,
            body = state.body.text,
            lat = state.lat,
            lon = state.lon,
            happenedAt = state.happenedAt,
            publishNow = state.publishNow,
            photos = state.photos,
            changed = state.changed,
            dateManuallySet = state.dateManuallySet,
        )
        try {
            draftPrefs.edit { putString(KEY_DRAFT, draftJson.encodeToString(draft)) }
        } catch (e: Exception) {
            Log.w(TAG, "sauvegarde brouillon : ${e.message}")
        }
    }

    private fun loadDraft(): SavedDraft? {
        val raw = draftPrefs.getString(KEY_DRAFT, null) ?: return null
        return runCatching { draftJson.decodeFromString<SavedDraft>(raw) }.getOrNull()
    }

    private fun clearDraft() {
        draftPrefs.edit { remove(KEY_DRAFT) }
    }

    private fun SavedDraft.toEditorState() = EditorState(
        clientId = clientId,
        isNew = isNew,
        serverId = serverId,
        title = title,
        body = TextFieldValue(body),
        lat = lat,
        lon = lon,
        happenedAt = happenedAt,
        publishNow = publishNow,
        photos = photos,
        changed = changed,
        dateManuallySet = dateManuallySet,
    )

    /** Lieu proposé pour un nouveau post : la position du téléphone. */
    @SuppressLint("MissingPermission")
    private suspend fun defaultPlace(): Pair<Double, Double>? {
        if (PermissionState.of(getApplication()).fineLocation) {
            val loc = suspendCancellableCoroutine { cont ->
                LocationServices.getFusedLocationProviderClient(getApplication<Application>())
                    .lastLocation
                    .addOnSuccessListener { if (cont.isActive) cont.resume(it) }
                    .addOnFailureListener { if (cont.isActive) cont.resume(null) }
                    .addOnCanceledListener { if (cont.isActive) cont.resume(null) }
            }
            if (loc != null && System.currentTimeMillis() - loc.time < 30 * 60_000) {
                return loc.latitude to loc.longitude
            }
        }
        return c.database.points().last()?.let { it.lat to it.lon }
    }

    private companion object {
        const val TAG = "PostsViewModel"
        const val MAX_MEDIA = 30
        const val KEY_DRAFT = "draft"
    }
}
