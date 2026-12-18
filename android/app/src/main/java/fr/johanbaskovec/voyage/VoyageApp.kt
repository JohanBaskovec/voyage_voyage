package fr.johanbaskovec.voyage

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import fr.johanbaskovec.voyage.data.AppDatabase
import fr.johanbaskovec.voyage.data.SettingsRepository
import fr.johanbaskovec.voyage.data.TokenStore
import fr.johanbaskovec.voyage.net.ApiClient
import fr.johanbaskovec.voyage.notify.Notifier
import fr.johanbaskovec.voyage.sync.SyncScheduler

/** Objets partagés par toute l'appli. */
class AppContainer(context: Context) {
    val database = AppDatabase.create(context)
    val settings = SettingsRepository(context)
    val tokens = TokenStore(context)
    val api = ApiClient()
}

open class VoyageApp : Application() {
    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
        createNotificationChannels()
        Notifier.createChannels(this)
        scheduleSync()
    }

    protected open fun scheduleSync() {
        SyncScheduler.schedulePeriodic(this)
    }

    private fun createNotificationChannels() {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_TRACKING,
                getString(R.string.channel_tracking),
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = getString(R.string.channel_tracking_description)
                setShowBadge(false)
            },
        )
    }

    companion object {
        const val CHANNEL_TRACKING = "tracking"
    }
}

val Context.container: AppContainer
    get() = (applicationContext as VoyageApp).container
