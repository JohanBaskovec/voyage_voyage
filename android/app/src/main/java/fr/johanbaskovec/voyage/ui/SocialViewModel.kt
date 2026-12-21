package fr.johanbaskovec.voyage.ui

import android.app.Application
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import android.net.Uri
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.PhotoFiles
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.CommentDto
import fr.johanbaskovec.voyage.net.ContactDetailDto
import fr.johanbaskovec.voyage.net.ContactDto
import fr.johanbaskovec.voyage.net.ContactInDto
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

data class ContactsState(
    val loading: Boolean = false,
    val busy: Boolean = false,
    val contacts: List<ContactDto> = emptyList(),
    val serverUrl: String = "",
    val authToken: String? = null,
    val error: String? = null,
)

data class ContactDetailState(
    val contactId: Long,
    val contact: ContactDetailDto? = null,
    val loading: Boolean = false,
    val busy: Boolean = false,
    val sendingReply: Boolean = false,
    val deletingComment: Long? = null,
    val deleted: Boolean = false,
    val serverUrl: String = "",
    val authToken: String? = null,
    val error: String? = null,
    val replySent: Int = 0,
)

/** Écrans en ligne de l'étape 4 : invités, messages, commentaires, contacts. */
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

    private val _contacts = MutableStateFlow(ContactsState())
    val contacts: StateFlow<ContactsState> = _contacts.asStateFlow()

    private val _contact = MutableStateFlow<ContactDetailState?>(null)
    val contact: StateFlow<ContactDetailState?> = _contact.asStateFlow()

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
        this is ApiException && message == "name_required" -> "$action : le nom est obligatoire."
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
        _contacts.value = ContactsState()
        _contact.value = null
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

    // --- Contacts privés ---

    fun loadContacts() {
        _contacts.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val result = api { s, t -> Triple(s, t, c.api.contacts(s, t)) }
            _contacts.update { st ->
                result.fold(
                    { (s, t, list) ->
                        st.copy(
                            loading = false,
                            contacts = list,
                            serverUrl = s.trimEnd('/'),
                            authToken = t,
                        )
                    },
                    { st.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
        }
    }

    fun createContact(data: ContactInDto, onCreated: (Long) -> Unit) {
        if (_contacts.value.busy) return
        _contacts.update { it.copy(busy = true, error = null) }
        viewModelScope.launch {
            val result = api { s, t -> Triple(s, t, c.api.createContact(s, t, data)) }
            result.fold(
                { (s, t, created) ->
                    _contacts.update { st ->
                        st.copy(
                            busy = false,
                            serverUrl = s.trimEnd('/'),
                            authToken = t,
                            contacts = (st.contacts + created.toContact()).sortedBy { it.name.lowercase() },
                        )
                    }
                    _contact.value = ContactDetailState(
                        contactId = created.id,
                        contact = created,
                        serverUrl = s.trimEnd('/'),
                        authToken = t,
                    )
                    onCreated(created.id)
                },
                { e ->
                    _contacts.update { it.copy(busy = false, error = e.readable("Création impossible")) }
                },
            )
        }
    }

    fun openContact(id: Long) {
        val current = _contact.value
        if (current?.contactId != id) {
            _contact.value = ContactDetailState(
                contactId = id,
                loading = true,
                serverUrl = _contacts.value.serverUrl,
                authToken = _contacts.value.authToken,
            )
        } else {
            _contact.update { it?.copy(loading = true, error = null, deleted = false) }
        }
        viewModelScope.launch {
            val result = api { s, t -> Triple(s, t, c.api.contact(s, t, id)) }
            _contact.update { st ->
                if (st?.contactId != id) return@update st
                result.fold(
                    { (s, t, detail) ->
                        syncContactInList(detail.toContact())
                        st.copy(
                            loading = false,
                            contact = detail,
                            serverUrl = s.trimEnd('/'),
                            authToken = t,
                        )
                    },
                    { st.copy(loading = false, error = it.readable("Chargement impossible")) },
                )
            }
        }
    }

    fun updateContact(id: Long, data: ContactInDto, onSaved: () -> Unit = {}) {
        val current = _contact.value ?: return
        if (current.contactId != id || current.busy) return
        _contact.value = current.copy(busy = true, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.updateContact(s, t, id, data) }.fold(
                { detail ->
                    syncContactInList(detail.toContact())
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, contact = detail)
                    }
                    onSaved()
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, error = e.readable("Enregistrement impossible"))
                    }
                },
            )
        }
    }

    fun deleteContact(id: Long) {
        val current = _contact.value ?: return
        if (current.contactId != id || current.busy) return
        _contact.value = current.copy(busy = true, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.deleteContact(s, t, id) }.fold(
                {
                    _contacts.update { st -> st.copy(contacts = st.contacts.filterNot { it.id == id }) }
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, deleted = true)
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, error = e.readable("Suppression impossible"))
                    }
                },
            )
        }
    }

    fun setContactShared(id: Long, shared: Boolean) {
        viewModelScope.launch {
            api { s, t -> c.api.setContactShared(s, t, id, shared) }.fold(
                { updated ->
                    syncContactInList(updated)
                    _contact.update { st ->
                        if (st?.contactId != id || st.contact == null) st
                        else st.copy(
                            contact = st.contact.copy(
                                inviteStatus = updated.inviteStatus,
                                inviteUrl = updated.inviteUrl,
                                sharedAt = updated.sharedAt,
                                clickedAt = updated.clickedAt,
                                usedAt = updated.usedAt,
                                revokedAt = updated.revokedAt,
                                updatedAt = updated.updatedAt,
                            ),
                        )
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(error = e.readable("Mise à jour impossible"))
                    }
                },
            )
        }
    }

    fun regenerateContactInvitation(id: Long) {
        val current = _contact.value ?: return
        if (current.contactId != id || current.busy) return
        _contact.value = current.copy(busy = true, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.regenerateContactInvitation(s, t, id) }.fold(
                { detail ->
                    syncContactInList(detail.toContact())
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, contact = detail)
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, error = e.readable("Nouveau lien impossible"))
                    }
                },
            )
        }
    }

    fun setContactPhoto(id: Long, uri: Uri) {
        val current = _contact.value ?: return
        if (current.contactId != id || current.busy) return
        _contact.value = current.copy(busy = true, error = null)
        viewModelScope.launch {
            var tempPath: String? = null
            try {
                val imported = PhotoFiles.importAvatar(getApplication(), uri, "contact-upload-$id")
                tempPath = imported.file.path
                api { s, t -> c.api.uploadContactPhoto(s, t, id, imported.file) }.fold(
                    { updated ->
                        syncContactInList(updated)
                        _contact.update { st ->
                            if (st?.contactId != id || st.contact == null) st
                            else st.copy(
                                busy = false,
                                contact = st.contact.copy(
                                    hasPhoto = updated.hasPhoto,
                                    photoUrl = updated.photoUrl,
                                    updatedAt = updated.updatedAt,
                                ),
                            )
                        }
                    },
                    { e ->
                        _contact.update { st ->
                            if (st?.contactId != id) st else st.copy(busy = false, error = e.readable("Photo non envoyée"))
                        }
                    },
                )
            } catch (e: IOException) {
                _contact.update { st ->
                    if (st?.contactId != id) st else st.copy(busy = false, error = "Photo illisible.")
                }
            } finally {
                PhotoFiles.delete(tempPath)
            }
        }
    }

    fun deleteContactPhoto(id: Long) {
        val current = _contact.value ?: return
        if (current.contactId != id || current.busy) return
        _contact.value = current.copy(busy = true, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.deleteContactPhoto(s, t, id) }.fold(
                {
                    _contacts.update { st ->
                        st.copy(contacts = st.contacts.map { if (it.id == id) it.copy(hasPhoto = false, photoUrl = null) else it })
                    }
                    _contact.update { st ->
                        if (st?.contactId != id || st.contact == null) st
                        else st.copy(busy = false, contact = st.contact.copy(hasPhoto = false, photoUrl = null))
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != id) st else st.copy(busy = false, error = e.readable("Suppression de la photo impossible"))
                    }
                },
            )
        }
    }

    fun replyToContactComment(contactId: Long, postId: Long, body: String) {
        val current = _contact.value ?: return
        if (current.contactId != contactId || body.isBlank() || current.sendingReply) return
        _contact.value = current.copy(sendingReply = true, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.postComment(s, t, postId, body) }.fold(
                { created ->
                    c.settings.setLastSeenCommentId(created.id)
                    _contact.update { st ->
                        if (st?.contactId != contactId) st else st.copy(sendingReply = false, replySent = st.replySent + 1)
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != contactId) st else st.copy(sendingReply = false, error = e.readable("Réponse non publiée"))
                    }
                },
            )
        }
    }

    fun deleteContactComment(contactId: Long, commentId: Long) {
        val current = _contact.value ?: return
        if (current.contactId != contactId || current.deletingComment != null) return
        _contact.value = current.copy(deletingComment = commentId, error = null)
        viewModelScope.launch {
            api { s, t -> c.api.deleteComment(s, t, commentId) }.fold(
                {
                    _contact.update { st ->
                        if (st?.contactId != contactId || st.contact == null) st
                        else st.copy(
                            deletingComment = null,
                            contact = st.contact.copy(
                                comments = st.contact.comments.filterNot { it.id == commentId },
                                commentCount = (st.contact.commentCount - 1).coerceAtLeast(0),
                            ),
                        )
                    }
                },
                { e ->
                    _contact.update { st ->
                        if (st?.contactId != contactId) st else st.copy(deletingComment = null, error = e.readable("Suppression impossible"))
                    }
                },
            )
        }
    }

    fun dismissContactError() {
        _contacts.update { it.copy(error = null) }
        _contact.update { it?.copy(error = null) }
    }

    private fun syncContactInList(updated: ContactDto) {
        _contacts.update { st ->
            val exists = st.contacts.any { it.id == updated.id }
            val next = if (exists) st.contacts.map { if (it.id == updated.id) updated else it }
            else st.contacts + updated
            st.copy(contacts = next.sortedBy { it.name.lowercase() })
        }
    }
}
