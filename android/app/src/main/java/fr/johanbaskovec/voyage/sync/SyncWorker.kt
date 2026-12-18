package fr.johanbaskovec.voyage.sync

import android.content.Context
import android.util.Log
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import fr.johanbaskovec.voyage.AppContainer
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.TokenRead
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.notify.Notifier
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.SerializationException
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * Envoie au serveur les points pas encore synchronisés, par lots, puis
 * synchronise les posts. Sans réseau, WorkManager attend qu'il revienne et
 * réessaie tout seul.
 */
class SyncWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {

    override suspend fun doWork(): Result = syncMutex.withLock {
        val c = applicationContext.container
        val settings = c.settings.current()
        val token = when (val read = c.tokens.readAsync()) {
            is TokenRead.Present -> read.token
            TokenRead.TransientError -> return@withLock Result.retry()
            TokenRead.Invalidated -> {
                if (settings.username != null && !settings.needsLogin) {
                    c.settings.setNeedsLogin()
                    c.settings.setSyncResult(System.currentTimeMillis(), "Session expirée, reconnectez-vous.")
                }
                return@withLock Result.success()
            }
            TokenRead.Empty -> return@withLock Result.success()
        }
        if (settings.username == null || settings.needsLogin) return@withLock Result.success()

        val dao = c.database.points()
        var total = 0
        try {
            while (true) {
                val batch = dao.unsynced(BATCH_SIZE)
                if (batch.isEmpty()) break
                c.api.uploadPoints(settings.serverUrl, token, batch)
                dao.markSynced(batch.map { it.clientId })
                total += batch.size
                if (batch.size < BATCH_SIZE) break
            }
            PostSync.run(c, settings.serverUrl, token)
            notify(c, settings.serverUrl, token)
        } catch (e: ApiException) {
            Log.w(TAG, "sync failed: ${e.status} ${e.message}")
            if (e.isUnauthorized) {
                // Appareil révoqué ou jeton invalide : les points restent sur le
                // téléphone et partiront après reconnexion.
                c.settings.setNeedsLogin()
                c.settings.setSyncResult(System.currentTimeMillis(), "Session expirée, reconnectez-vous.")
                return@withLock Result.success()
            }
            c.settings.setSyncResult(System.currentTimeMillis(), "Erreur du serveur (${e.status}) : ${e.message}")
            return@withLock if (e.status >= 500 || e.status == 408 || e.status == 429) Result.retry() else Result.failure()
        } catch (e: SerializationException) {
            Log.w(TAG, "sync failed: invalid response", e)
            c.settings.setSyncResult(System.currentTimeMillis(), "Réponse du serveur illisible (portail Wi-Fi ?).")
            return@withLock Result.retry()
        } catch (e: IOException) {
            Log.w(TAG, "sync failed: network", e)
            c.settings.setSyncResult(System.currentTimeMillis(), "Pas de connexion au serveur.")
            return@withLock Result.retry()
        }

        c.settings.setSyncResult(System.currentTimeMillis(), null)
        dao.purgeSynced(System.currentTimeMillis() - KEEP_SYNCED_MS)
        if (total > 0) Log.i(TAG, "uploaded $total points")
        Result.success()
    }

    /** Messages et commentaires des proches : une erreur ici ne fait pas échouer la synchronisation. */
    private suspend fun notify(c: AppContainer, server: String, token: String) {
        try {
            Notifier.check(applicationContext, c, server, token)
        } catch (e: IOException) {
            Log.w(TAG, "notification check failed", e)
        } catch (e: SerializationException) {
            Log.w(TAG, "notification check failed", e)
        }
    }

    private companion object {
        const val TAG = "SyncWorker"
        const val BATCH_SIZE = 500
        /** Les points déjà envoyés sont gardés 30 jours sur le téléphone. */
        const val KEEP_SYNCED_MS = 30L * 24 * 3600 * 1000
        /** Empêche sync-periodic, sync-now et sync-user de tourner en parallèle. */
        val syncMutex = Mutex()
    }
}

object SyncScheduler {
    private const val PERIODIC = "sync-periodic"
    private const val NOW = "sync-now"
    private const val USER = "sync-user"

    private val constraints = Constraints.Builder()
        .setRequiredNetworkType(NetworkType.CONNECTED)
        .build()

    /** Synchronisation toutes les 15 minutes (le minimum autorisé par Android). */
    fun schedulePeriodic(context: Context) {
        val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES)
            .setConstraints(constraints)
            .build()
        WorkManager.getInstance(context)
            .enqueueUniquePeriodicWork(PERIODIC, ExistingPeriodicWorkPolicy.KEEP, request)
    }

    /** Synchronisation dès que le réseau est disponible. */
    fun syncNow(context: Context) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(constraints)
            .build()
        WorkManager.getInstance(context)
            .enqueueUniqueWork(NOW, ExistingWorkPolicy.KEEP, request)
    }

    /**
     * Après une action de l'utilisateur (post enregistré ou supprimé) : si
     * une synchronisation tourne déjà, une autre suit, pour ne rien rater.
     */
    fun syncAfterEdit(context: Context) {
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(constraints)
            .build()
        WorkManager.getInstance(context)
            .enqueueUniqueWork(USER, ExistingWorkPolicy.APPEND_OR_REPLACE, request)
    }
}
