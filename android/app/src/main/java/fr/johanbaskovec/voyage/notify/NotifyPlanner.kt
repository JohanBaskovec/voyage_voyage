package fr.johanbaskovec.voyage.notify

import fr.johanbaskovec.voyage.net.CommentDto
import fr.johanbaskovec.voyage.net.ThreadDto

/** Ce qui a déjà été notifié sur ce téléphone : rien n'est notifié deux fois. */
data class NotifyState(
    /** Date (ms) du dernier message d'un proche déjà notifié. */
    val messagesAt: Long = 0,
    /** Identifiant du dernier commentaire déjà notifié. */
    val commentId: Long = 0,
    /** Faux avant la toute première vérification : l'historique n'est pas notifié. */
    val initialized: Boolean = false,
)

data class NotifyPlan(
    /** Conversations avec un nouveau message d'un proche. */
    val messages: List<ThreadDto>,
    /** Conversations entièrement lues (par l'un de vous deux) : leur notification peut partir. */
    val readThreads: List<Long>,
    /** Nouveaux commentaires de proches, du plus récent au plus ancien. */
    val comments: List<CommentDto>,
    val state: NotifyState,
)

/** Décide quoi notifier, sans rien toucher : testable sans Android. */
object NotifyPlanner {
    /**
     * [seenCommentId] : dernier commentaire vu dans l'écran Commentaires de
     * l'appli ; ceux-là ne sont pas notifiés.
     */
    fun plan(threads: List<ThreadDto>, comments: List<CommentDto>, state: NotifyState, seenCommentId: Long): NotifyPlan {
        val first = !state.initialized
        val fromVisitors = threads.filter { it.lastFromVisitor && !it.blocked }
        val newMessages = if (first) {
            emptyList()
        } else {
            fromVisitors.filter { it.unread > 0 && it.lastAt > state.messagesAt }
        }
        val messagesAt = maxOf(state.messagesAt, fromVisitors.maxOfOrNull { it.lastAt } ?: 0)

        val after = maxOf(state.commentId, seenCommentId)
        val newComments = if (first) {
            emptyList()
        } else {
            comments.filter { it.id > after && !it.isAuthor && !it.authorBlocked }.sortedByDescending { it.id }
        }
        val commentId = maxOf(state.commentId, comments.maxOfOrNull { it.id } ?: 0)

        return NotifyPlan(
            messages = newMessages,
            readThreads = threads.filter { it.unread == 0 }.map { it.visitorId },
            comments = newComments,
            state = NotifyState(messagesAt, commentId, initialized = true),
        )
    }
}
