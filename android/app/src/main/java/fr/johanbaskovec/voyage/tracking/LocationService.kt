package fr.johanbaskovec.voyage.tracking

import android.annotation.SuppressLint
import android.app.Notification
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.location.Location
import android.location.LocationManager
import android.os.Build
import android.os.Looper
import android.provider.Settings
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import androidx.lifecycle.LifecycleService
import androidx.lifecycle.lifecycleScope
import com.google.android.gms.location.LocationAvailability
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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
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
    private var receiverRegistered = false
    private var lastSaved: PointEntity? = null
    private var savedSinceSync = 0
    private var latestStartId = 0
    private var requestSeq = 0L
    @Volatile
    private var destroyed = false

    private val providerReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            lifecycleScope.launch {
                mutex.withLock {
                    if (destroyed) return@withLock
                    refreshLocationEnabledLocked()
                }
            }
        }
    }

    private val callback = object : LocationCallback() {
        override fun onLocationResult(result: LocationResult) {
            lifecycleScope.launch { result.locations.forEach { handle(it) } }
        }

        override fun onLocationAvailability(availability: LocationAvailability) {
            lifecycleScope.launch {
                mutex.withLock {
                    if (destroyed) return@withLock
                    refreshLocationEnabledLocked()
                }
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        val filter = IntentFilter(LocationManager.PROVIDERS_CHANGED_ACTION).apply {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                addAction(LocationManager.MODE_CHANGED_ACTION)
            }
        }
        ContextCompat.registerReceiver(this, providerReceiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        receiverRegistered = true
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
        _locationEnabled.value = isSystemLocationEnabled(this)
        try {
            startInForeground(lastSaved)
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
        _running.value = true
        lifecycleScope.launch {
            val settings = container.settings.current()
            if (startId != latestStartId) return@launch
            if (destroyed || !settings.trackingEnabled) {
                stopTracking(startId)
                return@launch
            }
            mutex.withLock {
                if (destroyed || startId != latestStartId) return@withLock
                _locationEnabled.value = isSystemLocationEnabled(this@LocationService)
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

    /** Réagit quand l'utilisateur coupe ou réactive la localisation du téléphone. */
    private suspend fun refreshLocationEnabledLocked() {
        val enabled = isSystemLocationEnabled(this)
        val changed = enabled != _locationEnabled.value
        _locationEnabled.value = enabled
        if (enabled && (_requestFailed.value || mode == null)) {
            val settings = container.settings.current()
            if (!destroyed && settings.trackingEnabled) {
                requestUpdatesLocked(settings.trackingMode)
            }
        } else if (changed) {
            updateNotification()
        }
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
        if (newMode == mode && newPaused == paused && !_requestFailed.value) return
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
            .addOnSuccessListener {
                lifecycleScope.launch {
                    mutex.withLock {
                        if (!destroyed && seq == requestSeq && _requestFailed.value) {
                            _requestFailed.value = false
                            updateNotification()
                        }
                    }
                }
            }
            .addOnFailureListener { err ->
                Log.w(TAG, "requestLocationUpdates failed", err)
                lifecycleScope.launch {
                    mutex.withLock {
                        if (seq == requestSeq) {
                            mode = null
                            _requestFailed.value = true
                            updateNotification()
                        }
                    }
                }
            }
        mode = newMode
        paused = newPaused
        _requestFailed.value = false
        MotionState.setGpsPaused(newPaused)
        updateNotification()
        Log.i(TAG, "tracking in mode $newMode, paused=$newPaused, locationEnabled=${_locationEnabled.value}")
    }

    private suspend fun handle(location: Location) = mutex.withLock {
        if (destroyed) return@withLock
        if (!_locationEnabled.value) {
            _locationEnabled.value = true
            updateNotification()
        }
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
        updateNotification()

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
    private fun updateNotification() {
        if (destroyed) return
        val manager = NotificationManagerCompat.from(this)
        if (manager.areNotificationsEnabled()) {
            try {
                manager.notify(NOTIFICATION_ID, buildNotification(lastSaved))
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
        val locationOff = !_locationEnabled.value
        val failed = _requestFailed.value
        val title = when {
            locationOff -> getString(R.string.notification_title_location_off)
            failed -> getString(R.string.notification_title_error)
            else -> getString(R.string.notification_title)
        }
        val status = when {
            locationOff -> getString(R.string.notification_location_off)
            failed -> getString(R.string.notification_error)
            else -> {
                val text = lastPoint?.let {
                    getString(R.string.notification_last_point, formatNotificationTime(it.recordedAt))
                } ?: getString(R.string.notification_waiting)
                if (paused) getString(R.string.notification_paused, text) else text
            }
        }
        return NotificationCompat.Builder(this, VoyageApp.CHANNEL_TRACKING)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText(status)
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .apply {
                if (locationOff) {
                    val enableLocation = PendingIntent.getActivity(
                        this@LocationService,
                        1,
                        Intent(Settings.ACTION_LOCATION_SOURCE_SETTINGS),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
                    )
                    addAction(0, getString(R.string.notification_action_enable_location), enableLocation)
                }
            }
            .build()
    }

    private fun stopTracking(startId: Int) {
        destroyed = true
        _running.value = false
        _requestFailed.value = false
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
        _running.value = false
        _requestFailed.value = false
        if (receiverRegistered) {
            unregisterReceiver(providerReceiver)
            receiverRegistered = false
        }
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

        private val _running = MutableStateFlow(false)
        /** Vrai tant que le service de premier plan est actif dans le processus. */
        val running: StateFlow<Boolean> = _running.asStateFlow()

        private val _locationEnabled = MutableStateFlow(true)
        /** Dernier état connu de la localisation système, mis à jour en direct par le service. */
        val locationEnabled: StateFlow<Boolean> = _locationEnabled.asStateFlow()

        private val _requestFailed = MutableStateFlow(false)
        /** Vrai si la demande de positions aux services Google a échoué. */
        val requestFailed: StateFlow<Boolean> = _requestFailed.asStateFlow()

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

        /** Relance le service s'il a été tué par le système (MIUI…) ou si la demande GPS a échoué. */
        fun ensureRunning(context: Context) {
            if (!_running.value || _requestFailed.value) start(context)
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, LocationService::class.java))
        }
    }
}

/**
 * Formate l'horodatage du dernier point pour la notification : heure seule
 * aujourd'hui, date + heure si le point vient d'un autre jour (pour éviter
 * de faire passer un point vieux de plusieurs jours pour récent).
 */
internal fun formatNotificationTime(
    recordedAt: Long,
    now: Long = System.currentTimeMillis(),
    zone: ZoneId = ZoneId.systemDefault(),
    locale: Locale = Locale.getDefault(),
): String {
    val pointTime = Instant.ofEpochMilli(recordedAt).atZone(zone)
    val today = Instant.ofEpochMilli(now).atZone(zone).toLocalDate()
    val pointDate = pointTime.toLocalDate()
    val time = DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale).format(pointTime)
    return when {
        pointDate == today -> time
        pointDate.year == today.year -> "${DateTimeFormatter.ofPattern("d MMM", locale).format(pointDate)}, $time"
        else -> "${DateTimeFormatter.ofPattern("d MMM yyyy", locale).format(pointDate)}, $time"
    }
}

private fun Location.isMockLocation(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        isMock
    } else {
        @Suppress("DEPRECATION")
        isFromMockProvider
    }
