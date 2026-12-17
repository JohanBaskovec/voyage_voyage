package fr.johanbaskovec.voyage.notify

import fr.johanbaskovec.voyage.net.CommentDto
import fr.johanbaskovec.voyage.net.ThreadDto
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class NotifyPlannerTest {
    private fun thread(id: Long, at: Long, unread: Int, fromVisitor: Boolean = true, blocked: Boolean = false) =
        ThreadDto(id, "u$id", "Proche $id", blocked, "Coucou", at, fromVisitor, unread)

    private fun comment(id: Long, isAuthor: Boolean = false, blocked: Boolean = false) =
        CommentDto(id, 1, 10, "Marie", isAuthor, "Super !", id * 1000, "Pau", blocked)

    @Test
    fun firstCheckDoesNotNotifyTheHistory() {
        val plan = NotifyPlanner.plan(listOf(thread(1, 500, 2)), listOf(comment(7)), NotifyState(), 0)
        assertTrue(plan.messages.isEmpty())
        assertTrue(plan.comments.isEmpty())
        assertEquals(NotifyState(500, 7, initialized = true), plan.state)
        // Serveur encore vide : le premier commentaire (n° 1) sera bien notifié.
        val empty = NotifyPlanner.plan(emptyList(), emptyList(), NotifyState(), 0).state
        assertEquals(NotifyState(0, 0, initialized = true), empty)
        assertEquals(listOf(1L), NotifyPlanner.plan(emptyList(), listOf(comment(1)), empty, 0).comments.map { it.id })
    }

    @Test
    fun newMessagesAreNotifiedOnce() {
        val state = NotifyState(500, 7, initialized = true)
        val threads = listOf(
            thread(1, 900, 1), // nouveau
            thread(2, 400, 3), // déjà notifié
            thread(3, 950, 1, blocked = true), // compte bloqué
            thread(4, 990, 0, fromVisitor = false), // votre réponse, lue
        )
        val plan = NotifyPlanner.plan(threads, emptyList(), state, 0)
        assertEquals(listOf(1L), plan.messages.map { it.visitorId })
        assertEquals(listOf(4L), plan.readThreads)
        assertEquals(900L, plan.state.messagesAt)
        // Vérification suivante : plus rien.
        assertTrue(NotifyPlanner.plan(threads, emptyList(), plan.state, 0).messages.isEmpty())
    }

    @Test
    fun commentsFromGuestsOnly_andNotAlreadySeen() {
        val comments = listOf(
            comment(12),
            comment(11, isAuthor = true), // l'un de vous deux
            comment(10, blocked = true),
            comment(9),
            comment(8), // déjà vu dans l'écran Commentaires
            comment(7),
        )
        val plan = NotifyPlanner.plan(emptyList(), comments, NotifyState(500, 7, true), seenCommentId = 8)
        assertEquals(listOf(12L, 9L), plan.comments.map { it.id })
        assertEquals(12L, plan.state.commentId)
        assertTrue(NotifyPlanner.plan(emptyList(), comments, plan.state, 8).comments.isEmpty())
    }

    @Test
    fun stateNeverGoesBack() {
        // Liste incomplète ou en retard : la position ne recule pas.
        val plan = NotifyPlanner.plan(listOf(thread(1, 100, 0)), listOf(comment(3)), NotifyState(500, 7, true), 0)
        assertEquals(NotifyState(500, 7, true), plan.state)
    }
}
