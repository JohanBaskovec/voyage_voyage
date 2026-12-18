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
    /** Le GPS est au ralenti parce que le téléphone ne bouge pas. */
    private var paused = false
    /** En pause, une position lointaine a contredit les capteurs (train). */
    private var escaped = false
    private var watchingMotion = false
    private var lastSaved: PointEntity? = null
    private var savedSinceSync = 0
    private var latestStartId = 0
    private var requestSeq = 0L
    @Volatile
    private var destroyed = false

    private val callback = object : LocationCallback() {
        override fun onLocationResult(result: LocationResult) {
            lifecycleScope.launch { result.locations.forEach { handle(it) } }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        latestStartId = startId
        destroyed = false
        if (!PermissionState.of(this).canTrack) {
            Log.w(TAG, "location permission missing, stopping")
            stopTracking(startId)
            return START_NOT_STICKY
        }
        try {
            startInForeground(null)
        } catch (e: SecurityException) {
            // Démarrage depuis l'arrière-plan sans l'autorisation « Toujours » (Android 14+).
            Log.w(TAG, "cannot start in foreground (permission)", e)
            stopSelf(startId)
            return START_NOT_STICKY
        } catch (e: IllegalStateException) {
            // ForegroundServiceStartNotAllowedException (Android 12+).
            Log.w(TAG, "cannot start in foreground (background restriction)", e)
            stopSelf(startId)
            return START_NOT_STICKY
        }
        lifecycleScope.launch {
            val settings = container.settings.current()
            if (startId != latestStartId) return@launch
            if (destroyed || !settings.trackingEnabled) {
                stopTracking(startId)
                return@launch
            }
            mutex.withLock {
                if (destroyed || startId != latestStartId) return@withLock
                // Restaure l'état immobile après un redémarrage du processus (START_STICKY).
                MotionState.restore(this@LocationService)
                lastSaved = lastSaved ?: container.database.points().last()
                requestUpdatesLocked(settings.trackingMode)
                ActivityTracking.start(this@LocationService)
                watchMotion()
            }
        }
        // Si Android tue le service, il le relancera dès que possible.
        return START_STICKY
    }

    /** Chaque changement d'activité peut mettre le GPS en pause, ou le relancer. */
    private fun watchMotion() {
        if (watchingMotion) return
        watchingMotion = true
        lifecycleScope.launch {
            MotionState.motion.collect {
                mutex.withLock {
                    if (destroyed) return@withLock
                    escaped = false
                    mode?.let { current -> requestUpdatesLocked(current) }
                }
            }
        }
    }

    @SuppressLint("MissingPermission") // vérifiée dans onStartCommand
    private fun requestUpdatesLocked(newMode: TrackingMode) {
        val newPaused = MotionPolicy.shouldPause(MotionState.motion.value, escaped)
        if (newMode == mode && newPaused == paused) return
        fused.removeLocationUpdates(callback)
        val request = if (newPaused) {
            // Wi-Fi et antennes plutôt que GPS : assez pour voir qu'on repart.
            LocationRequest.Builder(Priority.PRIORITY_BALANCED_POWER_ACCURACY, MotionPolicy.PAUSED_INTERVAL_MS)
                .setMinUpdateIntervalMillis(MotionPolicy.PAUSED_INTERVAL_MS / 2)
                .setMaxUpdateDelayMillis(MotionPolicy.PAUSED_MAX_DELAY_MS)
                .build()
        } else {
            LocationRequest.Builder(Priority.PRIORITY_HIGH_ACCURACY, newMode.intervalMs)
                .setMinUpdateIntervalMillis(newMode.intervalMs / 2)
                .setMaxUpdateDelayMillis(newMode.maxUpdateDelayMs)
                .setWaitForAccurateLocation(false)
                .build()
        }
        val seq = ++requestSeq
        fused.requestLocationUpdates(request, callback, Looper.getMainLooper())
            .addOnFailureListener { err ->
                Log.w(TAG, "requestLocationUpdates failed", err)
                lifecycleScope.launch {
                    mutex.withLock {
                        if (seq == requestSeq) mode = null
                    }
                }
            }
        mode = newMode
        paused = newPaused
        MotionState.setGpsPaused(newPaused)
        lastSaved?.let(::updateNotification)
        Log.i(TAG, "tracking in mode $newMode, paused=$newPaused")
    }

    private suspend fun handle(location: Location) = mutex.withLock {
        if (destroyed) return@withLock
        val currentMode = mode ?: return@withLock
        // Les mesures « fictives » (applis de simulation de position) sont ignorées.
        if (location.isMockLocation()) return@withLock

        val accuracy = if (location.hasAccuracy()) location.accuracy else null
        val last = lastSaved
        if (last != null) {
            if (location.time <= last.recordedAt) return@withLock
            val distance = FloatArray(1)
            Location.distanceBetween(last.lat, last.lon, location.latitude, location.longitude, distance)
            // En pause (Wi-Fi/antennes), une position à > 1 km relance le GPS même si sa
            // précision dépasse MAX_ACCURACY_M (ex. téléphone posé dans un train).
            if (MotionPolicy.escapes(paused, distance[0], accuracy)) {
                Log.i(TAG, "moved ${distance[0]} m while still, resuming")
                escaped = true
                requestUpdatesLocked(currentMode)
            }
            if (accuracy != null && accuracy > MAX_ACCURACY_M) return@withLock
            val moved = distance[0] >= MotionPolicy.minDistance(currentMode, paused)
            val heartbeat = location.time - last.recordedAt >= currentMode.heartbeatMs
            if (!moved && !heartbeat) return@withLock
        } else if (accuracy != null && accuracy > MAX_ACCURACY_M) {
            return@withLock
        }

        val point = PointEntity(
            clientId = UUID.randomUUID().toString(),
            recordedAt = location.time,
            lat = location.latitude,
            lon = location.longitude,
            accuracy = accuracy,
            altitude = if (location.hasAltitude()) location.altitude else null,
            speed = if (location.hasSpeed()) location.speed else null,
            bearing = if (location.hasBearing()) location.bearing else null,
            activity = MotionState.motion.value?.wire,
        )
        container.database.points().insert(point)
        lastSaved = point
        if (destroyed) return@withLock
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
        if (destroyed) return
        val manager = NotificationManagerCompat.from(this)
        if (manager.areNotificationsEnabled()) {
            try {
                manager.notify(NOTIFICATION_ID, buildNotification(point))
            } catch (e: SecurityException) {
                Log.w(TAG, "cannot update notification", e)
            }
        }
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
        val status = if (paused) getString(R.string.notification_paused, text) else text
        return NotificationCompat.Builder(this, VoyageApp.CHANNEL_TRACKING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(getString(R.string.notification_title))
            .setContentText(status)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun stopTracking(startId: Int) {
        destroyed = true
        fused.removeLocationUpdates(callback)
        ActivityTracking.stop(this)
        val wasActive = mode != null
        mode = null
        paused = false
        MotionState.setGpsPaused(false)
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
        // Envoie les derniers points dès que possible.
        if (wasActive) SyncScheduler.syncNow(this)
    }

    override fun onDestroy() {
        destroyed = true
        fused.removeLocationUpdates(callback)
        ActivityTracking.stop(this)
        val wasActive = mode != null
        mode = null
        paused = false
        MotionState.setGpsPaused(false)
        if (wasActive) SyncScheduler.syncNow(this)
        super.onDestroy()
    }

    companion object {
        private const val TAG = "LocationService"
        private const val NOTIFICATION_ID = 1
        private const val SYNC_EVERY_N_POINTS = 20

        /** Démarre (ou met à jour le mode de) l'enregistrement. */
        fun start(context: Context) {
            if (!PermissionState.of(context).canTrack) return
            try {
                ContextCompat.startForegroundService(context, Intent(context, LocationService::class.java))
            } catch (e: IllegalStateException) {
                Log.w(TAG, "cannot start foreground service", e)
            } catch (e: SecurityException) {
                Log.w(TAG, "cannot start foreground service (permission)", e)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LocationService::class.java))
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
