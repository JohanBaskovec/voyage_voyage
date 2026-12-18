package fr.johanbaskovec.voyage.ui

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.CommentDto
import fr.johanbaskovec.voyage.net.InvitationDto
import fr.johanbaskovec.voyage.net.MessageDto
import fr.johanbaskovec.voyage.net.ThreadDto
import fr.johanbaskovec.voyage.net.VisitorDto
import fr.johanbaskovec.voyage.net.VisitorRefDto
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.SerializationException
import java.io.IOException

/** Messages non lus et nouveaux commentaires, pour l'écran d'accueil. */
data class InboxState(val unreadMessages: Int = 0, val newComments: Int = 0)

/** Lien à partager (invitation ou nouveau mot de passe). */
data class ShareLink(val title: String, val message: String, val url: String)

data class GuestsState(
    val loading: Boolean = false,
    val busy: Boolean = false,
    val invitations: List<InvitationDto> = emptyList(),
    val visitors: List<VisitorDto> = emptyList(),
    val error: String? = null,
    val link: ShareLink? = null,
)

data class ThreadsState(
    val loading: Boolean = false,
    val threads: List<ThreadDto> = emptyList(),
    val error: String? = null,
)

data class ThreadState(
    val visitorId: Long,
    val visitor: VisitorRefDto? = null,
    val messages: List<MessageDto> = emptyList(),
    val loading: Boolean = false,
    val sending: Boolean = false,
    val error: String? = null,
    /** Incrémenté à chaque envoi réussi : l'écran vide alors le champ. */
    val sent: Int = 0,
)

data class CommentsState(
    val loading: Boolean = false,
    val loaded: Boolean = false,
    val comments: List<CommentDto> = emptyList(),
    /** Commentaires plus récents que celui-ci : affichés comme nouveaux. */
    val lastSeen: Long = 0,
    val sending: Boolean = false,
    val deleting: Long? = null,
    val error: String? = null,
    val sent: Int = 0,
)

/** Écrans en ligne de l'étape 4 : invités, messages, commentaires. */
class SocialViewModel(app: Application) : AndroidViewModel(app) {
    private val c = app.container

    private val _inbox = MutableStateFlow(InboxState())
    val inbox: StateFlow<InboxState> = _inbox.asStateFlow()

    private val _guests = MutableStateFlow(GuestsState())
    val guests: StateFlow<GuestsState> = _guests.asStateFlow()

    private val _threads = MutableStateFlow(ThreadsState())
    val threads: StateFlow<ThreadsState> = _threads.asStateFlow()

    private val _thread = MutableStateFlow<ThreadState?>(null)
    val thread: StateFlow<ThreadState?> = _thread.asStateFlow()

    private val _comments = MutableStateFlow(CommentsState())
    val comments: StateFlow<CommentsState> = _comments.asStateFlow()

    /** Lance [block] avec l'adresse du serveur et le jeton ; renvoie un message d'erreur lisible. */
    private suspend fun <T> api(block: suspend (server: String, token: String) -> T): Result<T> {
        val token = when (val read = c.tokens.readAsync()) {
            is fr.johanbaskovec.voyage.data.TokenRead.Present -> read.token
            fr.johanbaskovec.voyage.data.TokenRead.Invalidated -> {
                if (c.settings.current().username != null) c.settings.setNeedsLogin()
                return Result.failure(ApiException(401, "unauthorized"))
            }
            fr.johanbaskovec.voyage.data.TokenRead.Empty,
            fr.johanbaskovec.voyage.data.TokenRead.TransientError -> return Result.failure(IOException("non connecté"))
        }
        return try {
            Result.success(block(c.settings.current().serverUrl, token))
        } catch (e: ApiException) {
            if (e.isUnauthorized) c.settings.setNeedsLogin()
            Result.failure(e)
        } catch (e: IOException) {
            Result.failure(e)
        } catch (e: SerializationException) {
            Result.failure(e)
        }
    }

    private fun Throwable.readable(action: String): String = when {
        this is ApiException && status == 401 -> "$action : session expirée, reconnectez-vous."
        this is ApiException && status == 429 -> "$action : trop d'envois d'affilée, réessayez dans un moment."
        this is ApiException && message == "too_long" -> "$action : texte trop long (2 000 caractères au plus)."
        this is ApiException && message == "empty" -> "$action : le texte est vide."
        this is ApiException -> "$action : erreur du serveur (${message})."
        this is SerializationException -> "$action : réponse du serveur illisible (portail Wi-Fi ?)."
        else -> "$action : pas de connexion au serveur."
    }

    fun resetForLogout() {
        _inbox.value = InboxState()
        _guests.value = GuestsState()
        _threads.value = ThreadsState()
        _thread.value = null
        _comments.value = CommentsState()
    }

    // --- Accueil ---

    fun loadInbox() {
        viewModelScope.launch {
            val after = c.settings.current().lastSeenCommentId
            api { s, t -> c.api.inbox(s, t, after) }.onSuccess {
                _inbox.value = InboxState(it.unreadMessages, it.newComments)
            }
        }
    }

    // --- Invités ---

    fun loadGuests() {
        _guests.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val result = api { s, t -> c.api.invitations(s, t) to c.api.visitors(s, t) }
            _guests.update { g ->
                result.fold(
                    { (inv, vis) -> g.copy(loading = false, invitations = inv, visitors = vis) },
                    { g.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
        }
    }

    fun createInvitation(note: String) {
        if (_guests.value.busy) return
        _guests.update { it.copy(loading = true, busy = true, error = null) }
        viewModelScope.launch {
            api { s, t -> c.api.createInvitation(s, t, note.trim()) }.fold(
                { link ->
                    val who = note.trim().ifEmpty { null }
                    _guests.update {
                        it.copy(
                            busy = false,
                            link = ShareLink(
                                title = if (who != null) "Invitation pour $who" else "Invitation",
                                message = "Suis notre voyage et écris-nous ! Crée ton compte ici " +
                                    "(lien personnel, valable 30 jours) :",
                                url = link.url,
                            ),
                        )
                    }
                    loadGuests()
                },
                { e -> _guests.update { it.copy(loading = false, busy = false, error = e.readable("Invitation non créée")) } },
            )
        }
    }

    fun revokeInvitation(id: Long) = guestAction("Annulation impossible") { s, t -> c.api.revokeInvitation(s, t, id) }

    fun setBlocked(visitorId: Long, blocked: Boolean) =
        guestAction(if (blocked) "Blocage impossible" else "Déblocage impossible") { s, t ->
            c.api.setBlocked(s, t, visitorId, blocked)
        }

    fun passwordLink(visitor: VisitorDto) {
        if (_guests.value.busy) return
        _guests.update { it.copy(busy = true, error = null) }
        viewModelScope.launch {
            api { s, t -> c.api.passwordLink(s, t, visitor.id) }.fold(
                { link ->
                    _guests.update {
                        it.copy(
                            busy = false,
                            link = ShareLink(
                                title = "Nouveau mot de passe pour ${visitor.displayName}",
                                message = "Voici un lien pour choisir un nouveau mot de passe " +
                                    "(identifiant : ${visitor.username}, valable 7 jours) :",
                                url = link.url,
                            ),
                        )
                    }
                },
                { e -> _guests.update { it.copy(busy = false, error = e.readable("Lien non créé")) } },
            )
        }
    }

    fun dismissLink() = _guests.update { it.copy(link = null) }

    private fun guestAction(label: String, block: suspend (String, String) -> Unit) {
        if (_guests.value.busy) return
        _guests.update { it.copy(busy = true, error = null) }
        viewModelScope.launch {
            api(block).fold(
                {
                    _guests.update { it.copy(busy = false) }
                    loadGuests()
                },
                { e -> _guests.update { it.copy(busy = false, error = e.readable(label)) } },
            )
        }
    }

    // --- Messages ---

    fun loadThreads() {
        _threads.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val result = api { s, t -> c.api.threads(s, t) }
            _threads.update { st ->
                result.fold(
                    { st.copy(loading = false, threads = it) },
                    { st.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
        }
    }

    fun openThread(visitorId: Long) {
        if (_thread.value?.visitorId != visitorId) _thread.value = ThreadState(visitorId)
        _thread.update { it?.copy(loading = true, error = null) }
        viewModelScope.launch {
            val result = api { s, t -> c.api.thread(s, t, visitorId) }
            _thread.update { st ->
                if (st?.visitorId != visitorId) return@update st
                result.fold(
                    { st.copy(loading = false, visitor = it.visitor, messages = it.messages) },
                    { st.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
            loadInbox()
        }
    }

    fun reply(body: String) {
        val st = _thread.value ?: return
        if (body.isBlank() || st.sending) return
        _thread.value = st.copy(sending = true, error = null)
        viewModelScope.launch {
            val result = api { s, t -> c.api.reply(s, t, st.visitorId, body) }
            _thread.update { cur ->
                if (cur?.visitorId != st.visitorId) return@update cur
                result.fold(
                    { cur.copy(sending = false, messages = it.messages, sent = cur.sent + 1) },
                    { cur.copy(sending = false, error = it.readable("Message non envoyé")) },
                )
            }
        }
    }

    // --- Commentaires ---

    /** Charge les derniers commentaires et les marque comme vus. */
    fun loadComments(preserveLastSeen: Boolean = false) {
        _comments.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val lastSeen = if (preserveLastSeen) _comments.value.lastSeen else c.settings.current().lastSeenCommentId
            val result = api { s, t -> c.api.recentComments(s, t) }
            _comments.update { st ->
                result.fold(
                    { st.copy(loading = false, loaded = true, comments = it, lastSeen = lastSeen) },
                    { st.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
            result.getOrNull()?.maxOfOrNull { it.id }?.let {
                c.settings.setLastSeenCommentId(it)
                _inbox.update { i -> i.copy(newComments = 0) }
            }
        }
    }

    fun replyToComment(postId: Long, body: String) {
        if (body.isBlank() || _comments.value.sending) return
        _comments.update { it.copy(sending = true, error = null) }
        viewModelScope.launch {
            api { s, t -> c.api.postComment(s, t, postId, body) }.fold(
                { created ->
                    c.settings.setLastSeenCommentId(created.id)
                    _comments.update { it.copy(sending = false, sent = it.sent + 1) }
                    loadComments(preserveLastSeen = true)
                },
                { e -> _comments.update { it.copy(sending = false, error = e.readable("Réponse non publiée")) } },
            )
        }
    }

    fun deleteComment(id: Long) {
        if (_comments.value.deleting != null) return
        _comments.update { it.copy(deleting = id, error = null) }
        viewModelScope.launch {
            api { s, t -> c.api.deleteComment(s, t, id) }.fold(
                { _comments.update { st -> st.copy(deleting = null, comments = st.comments.filter { it.id != id }) } },
                { e -> _comments.update { it.copy(deleting = null, error = e.readable("Suppression impossible")) } },
            )
        }
    }

    fun dismissCommentError() = _comments.update { it.copy(error = null) }
}
