package fr.johanbaskovec.voyage.tracking

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.location.Location
import android.os.Build
import android.os.Looper
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleService
import androidx.lifecycle.lifecycleScope
import com.google.android.gms.location.LocationCallback
import com.google.android.gms.location.LocationRequest
import com.google.android.gms.location.LocationResult
import com.google.android.gms.location.LocationServices
import com.google.android.gms.location.Priority
import fr.johanbaskovec.voyage.R
import fr.johanbaskovec.voyage.VoyageApp
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.PointEntity
import fr.johanbaskovec.voyage.sync.SyncScheduler
import fr.johanbaskovec.voyage.ui.MainActivity
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.text.DateFormat
import java.util.Date
import java.util.UUID

/**
 * Service de premier plan qui enregistre la position en continu, même
 * écran éteint. Il affiche une notification permanente (obligatoire sur
 * Android pour accéder à la position en arrière-plan).
 */
class LocationService : LifecycleService() {
    private val fused by lazy { LocationServices.getFusedLocationProviderClient(this) }
    private val mutex = Mutex()
    private var mode: TrackingMode? = null
    private var lastSaved: PointEntity? = null
    private var savedSinceSync = 0

    private val callback = object : LocationCallback() {
        override fun onLocationResult(result: LocationResult) {
            lifecycleScope.launch { result.locations.forEach { handle(it) } }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        if (intent?.action == ACTION_STOP) {
            stopTracking()
            return START_NOT_STICKY
        }
        if (!PermissionState.of(this).canTrack) {
            Log.w(TAG, "location permission missing, stopping")
            stopTracking()
            return START_NOT_STICKY
        }
        try {
            startInForeground(null)
        } catch (e: SecurityException) {
            // Démarrage depuis l'arrière-plan sans l'autorisation « Toujours » (Android 14+).
            Log.w(TAG, "cannot start in foreground", e)
            stopSelf()
            return START_NOT_STICKY
        }
        lifecycleScope.launch {
            val settings = container.settings.current()
            if (!settings.trackingEnabled) {
                stopTracking()
                return@launch
            }
            lastSaved = lastSaved ?: container.database.points().last()
            requestUpdates(settings.trackingMode)
        }
        // Si Android tue le service, il le relancera dès que possible.
        return START_STICKY
    }

    @SuppressLint("MissingPermission") // vérifiée dans onStartCommand
    private fun requestUpdates(newMode: TrackingMode) {
        if (newMode == mode) return
        fused.removeLocationUpdates(callback)
        val request = LocationRequest.Builder(Priority.PRIORITY_HIGH_ACCURACY, newMode.intervalMs)
            .setMinUpdateIntervalMillis(newMode.intervalMs / 2)
            .setMaxUpdateDelayMillis(newMode.maxUpdateDelayMs)
            .setWaitForAccurateLocation(false)
            .build()
        fused.requestLocationUpdates(request, callback, Looper.getMainLooper())
        mode = newMode
        Log.i(TAG, "tracking started in mode $newMode")
    }

    private suspend fun handle(location: Location) = mutex.withLock {
        val currentMode = mode ?: return@withLock
        if (location.hasAccuracy() && location.accuracy > MAX_ACCURACY_M) return@withLock
        // Les mesures « fictives » (applis de simulation de position) sont ignorées.
        if (location.isMockLocation()) return@withLock

        val last = lastSaved
        if (last != null) {
            if (location.time <= last.recordedAt) return@withLock
            val distance = FloatArray(1)
            Location.distanceBetween(last.lat, last.lon, location.latitude, location.longitude, distance)
            val moved = distance[0] >= currentMode.minDistanceM
            val heartbeat = location.time - last.recordedAt >= currentMode.heartbeatMs
            if (!moved && !heartbeat) return@withLock
        }

        val point = PointEntity(
            clientId = UUID.randomUUID().toString(),
            recordedAt = location.time,
            lat = location.latitude,
            lon = location.longitude,
            accuracy = if (location.hasAccuracy()) location.accuracy else null,
            altitude = if (location.hasAltitude()) location.altitude else null,
            speed = if (location.hasSpeed()) location.speed else null,
            bearing = if (location.hasBearing()) location.bearing else null,
        )
        container.database.points().insert(point)
        lastSaved = point
        updateNotification(point)

        savedSinceSync++
        if (savedSinceSync >= SYNC_EVERY_N_POINTS) {
            savedSinceSync = 0
            SyncScheduler.syncNow(this)
        }
    }

    @SuppressLint("InlinedApi") // ServiceCompat ignore le type avant Android 10
    private fun startInForeground(lastPoint: PointEntity?) {
        ServiceCompat.startForeground(
            this,
            NOTIFICATION_ID,
            buildNotification(lastPoint),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_LOCATION,
        )
    }

    @SuppressLint("MissingPermission") // sans autorisation, la notification n'est simplement pas mise à jour
    private fun updateNotification(point: PointEntity) {
        val manager = NotificationManagerCompat.from(this)
        if (manager.areNotificationsEnabled()) manager.notify(NOTIFICATION_ID, buildNotification(point))
    }

    private fun buildNotification(lastPoint: PointEntity?): Notification {
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val text = lastPoint?.let {
            getString(R.string.notification_last_point, DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it.recordedAt)))
        } ?: getString(R.string.notification_waiting)
        return NotificationCompat.Builder(this, VoyageApp.CHANNEL_TRACKING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(getString(R.string.notification_title))
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun stopTracking() {
        fused.removeLocationUpdates(callback)
        mode = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
        // Envoie les derniers points dès que possible.
        SyncScheduler.syncNow(this)
    }

    override fun onDestroy() {
        fused.removeLocationUpdates(callback)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "LocationService"
        private const val NOTIFICATION_ID = 1
        private const val SYNC_EVERY_N_POINTS = 20
        private const val ACTION_STOP = "fr.johanbaskovec.voyage.STOP_TRACKING"

        /** Démarre (ou met à jour le mode de) l'enregistrement. */
        fun start(context: Context) {
            if (!PermissionState.of(context).canTrack) return
            ContextCompat.startForegroundService(context, Intent(context, LocationService::class.java))
        }

        fun stop(context: Context) {
            context.startService(Intent(context, LocationService::class.java).setAction(ACTION_STOP))
        }
    }
}

private fun Location.isMockLocation(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        isMock
    } else {
        @Suppress("DEPRECATION")
        isFromMockProvider
    }
