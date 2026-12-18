package fr.johanbaskovec.voyage.notify

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import fr.johanbaskovec.voyage.AppContainer
import fr.johanbaskovec.voyage.R
import fr.johanbaskovec.voyage.data.SettingsRepository
import fr.johanbaskovec.voyage.net.ApiClient
import fr.johanbaskovec.voyage.net.CommentDto
import fr.johanbaskovec.voyage.net.ThreadDto
import fr.johanbaskovec.voyage.ui.MainActivity

/**
 * Notifications des messages et commentaires de vos proches. Vérifié à
 * chaque synchronisation (au plus toutes les 15 minutes, quand Android le
 * permet) : pas de service Google, le téléphone demande au serveur.
 */
object Notifier {
    const val CHANNEL_MESSAGES = "messages"
    const val CHANNEL_COMMENTS = "comments"

    /** Écran à ouvrir au toucher d'une notification : « thread » ou « comments ». */
    const val EXTRA_SCREEN = "fr.johanbaskovec.voyage.SCREEN"
    const val EXTRA_VISITOR = "fr.johanbaskovec.voyage.VISITOR"

    private const val TAG = "Notifier"
    private const val COMMENTS_ID = 2
    private const val MESSAGES_SUMMARY_ID = 3
    private const val MESSAGE_ID_BASE = 10_000
    private const val GROUP_MESSAGES = "messages"

    fun createChannels(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_MESSAGES,
                context.getString(R.string.channel_messages),
                NotificationManager.IMPORTANCE_HIGH,
            ).apply { description = context.getString(R.string.channel_messages_description) },
        )
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_COMMENTS,
                context.getString(R.string.channel_comments),
                NotificationManager.IMPORTANCE_DEFAULT,
            ).apply { description = context.getString(R.string.channel_comments_description) },
        )
    }

    /** Interroge le serveur et notifie ce qui est nouveau. Peut lancer IOException. */
    suspend fun check(context: Context, c: AppContainer, server: String, token: String) =
        check(context, c.settings, c.api, server, token)

    suspend fun check(context: Context, store: SettingsRepository, api: ApiClient, server: String, token: String) {
        val settings = store.current()
        val state = NotifyState(settings.notifiedMessagesAt, settings.notifiedCommentId, settings.notifyInitialized)
        val seen = maxOf(state.commentId, settings.lastSeenCommentId)
        // Un seul appel dans le cas courant (rien de neuf).
        val inbox = api.inbox(server, token, seen)
        val needComments = inbox.latestCommentId > seen || !state.initialized
        val needThreads = inbox.unreadMessages > 0 || !state.initialized
        val threads = if (needThreads) api.threads(server, token) else emptyList()
        val comments = if (needComments) api.recentComments(server, token) else emptyList()
        val plan = NotifyPlanner.plan(threads, comments, state, settings.lastSeenCommentId)

        if (inbox.unreadMessages == 0) cancelAllMessages(context)
        plan.readThreads.forEach { cancelThread(context, it) }
        plan.messages.forEach { notifyMessage(context, it) }
        if (plan.messages.isNotEmpty()) {
            syncMessagesSummary(
                context,
                newlyPostedIds = plan.messages.mapTo(HashSet()) { messageId(it.visitorId) },
                canceledIds = plan.readThreads.mapTo(HashSet()) { messageId(it) },
            )
        }
        if (plan.comments.isNotEmpty()) notifyComments(context, plan.comments)
        store.setNotified(plan.state.messagesAt, plan.state.commentId)
        if (plan.messages.isNotEmpty() || plan.comments.isNotEmpty()) {
            Log.i(TAG, "notified ${plan.messages.size} threads, ${plan.comments.size} comments")
        }
    }

    fun cancelThread(context: Context, visitorId: Long) {
        val id = messageId(visitorId)
        NotificationManagerCompat.from(context).cancel(id)
        val manager = context.getSystemService(NotificationManager::class.java)
        val remaining = manager.activeNotifications.count {
            it.notification.group == GROUP_MESSAGES && it.id != MESSAGES_SUMMARY_ID && it.id != id
        }
        if (remaining <= 1) manager.cancel(MESSAGES_SUMMARY_ID)
    }

    fun cancelComments(context: Context) {
        NotificationManagerCompat.from(context).cancel(COMMENTS_ID)
    }

    fun cancelAll(context: Context) {
        cancelComments(context)
        cancelAllMessages(context)
    }

    private fun cancelAllMessages(context: Context) {
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.activeNotifications
            .filter { it.notification.group == GROUP_MESSAGES }
            .forEach { manager.cancel(it.id) }
    }

    private fun syncMessagesSummary(context: Context, newlyPostedIds: Set<Int>, canceledIds: Set<Int>) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val ids = manager.activeNotifications
            .filter { it.notification.group == GROUP_MESSAGES && it.id != MESSAGES_SUMMARY_ID && it.id !in canceledIds }
            .mapTo(HashSet()) { it.id }
        ids.addAll(newlyPostedIds)
        if (ids.size > 1) {
            notifyMessagesSummary(context)
        }
    }

    private fun messageId(visitorId: Long) = MESSAGE_ID_BASE + (visitorId % 1_000_000).toInt()

    private fun canNotify(context: Context): Boolean =
        NotificationManagerCompat.from(context).areNotificationsEnabled() &&
            (
                Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                    ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) ==
                    PackageManager.PERMISSION_GRANTED
                )

    private fun open(context: Context, requestCode: Int, screen: String, visitorId: Long = 0): PendingIntent {
        val intent = Intent(context, MainActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(EXTRA_SCREEN, screen)
            .putExtra(EXTRA_VISITOR, visitorId)
        return PendingIntent.getActivity(
            context,
            requestCode,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }

    private fun notifyMessage(context: Context, t: ThreadDto) {
        if (!canNotify(context)) return
        val id = messageId(t.visitorId)
        val notification = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(t.displayName)
            .setContentText(t.lastBody)
            .setStyle(NotificationCompat.BigTextStyle().bigText(t.lastBody))
            .setSubText(if (t.unread > 1) "${t.unread} messages" else null)
            .setWhen(t.lastAt)
            .setShowWhen(true)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setGroup(GROUP_MESSAGES)
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setAutoCancel(true)
            .setContentIntent(open(context, id, "thread", t.visitorId))
            .build()
        notifySafely(context, id, notification)
    }

    private fun notifyMessagesSummary(context: Context) {
        if (!canNotify(context)) return
        val notification = NotificationCompat.Builder(context, CHANNEL_MESSAGES)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Messages de vos proches")
            .setGroup(GROUP_MESSAGES)
            .setGroupSummary(true)
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_CHILDREN)
            .setSilent(true)
            .setAutoCancel(true)
            .setContentIntent(open(context, MESSAGES_SUMMARY_ID, "threads"))
            .build()
        notifySafely(context, MESSAGES_SUMMARY_ID, notification)
    }

    private fun notifyComments(context: Context, comments: List<CommentDto>) {
        if (!canNotify(context)) return
        val first = comments.first()
        val title = if (comments.size == 1) {
            "Commentaire de ${first.author}"
        } else {
            "${comments.size} nouveaux commentaires"
        }
        fun line(c: CommentDto) = if (c.postTitle.isBlank()) "${c.author} : ${c.body}" else "${c.author} sur « ${c.postTitle} » : ${c.body}"
        val style = NotificationCompat.InboxStyle()
        comments.take(5).forEach { style.addLine(line(it)) }
        if (comments.size > 5) style.setSummaryText("et ${comments.size - 5} autres")
        val builder = NotificationCompat.Builder(context, CHANNEL_COMMENTS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(if (comments.size == 1) first.body else line(first))
            .setWhen(first.createdAt)
            .setShowWhen(true)
            .setCategory(NotificationCompat.CATEGORY_SOCIAL)
            .setNumber(comments.size)
            .setAutoCancel(true)
            .setContentIntent(open(context, COMMENTS_ID, "comments"))
        builder.setStyle(
            if (comments.size == 1) {
                NotificationCompat.BigTextStyle().bigText(line(first))
            } else {
                style
            },
        )
        notifySafely(context, COMMENTS_ID, builder.build())
    }

    private fun notifySafely(context: Context, id: Int, notification: android.app.Notification) {
        try {
            NotificationManagerCompat.from(context).notify(id, notification)
        } catch (e: SecurityException) {
            Log.w(TAG, "notification refused", e)
        }
    }
}
