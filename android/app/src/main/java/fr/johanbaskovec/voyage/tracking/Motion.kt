package fr.johanbaskovec.voyage.tracking

import android.content.Context
import androidx.core.content.edit
import com.google.android.gms.location.ActivityTransition
import com.google.android.gms.location.DetectedActivity
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * Ce que fait le téléphone d'après ses capteurs (accéléromètre…), sans GPS.
 * [wire] est la valeur envoyée au serveur avec chaque position.
 */
enum class Motion(val wire: String) {
    STILL("still"),
    WALKING("walking"),
    RUNNING("running"),
    CYCLING("cycling"),
    VEHICLE("vehicle"),
    ;

    companion object {
        /** Types suivis par l'API « Activity Recognition » de Google. */
        val DETECTED_TYPES = listOf(
            DetectedActivity.STILL,
            DetectedActivity.WALKING,
            DetectedActivity.RUNNING,
            DetectedActivity.ON_BICYCLE,
            DetectedActivity.IN_VEHICLE,
        )

        fun fromWire(wire: String?): Motion? = entries.find { it.wire == wire }

        fun fromDetected(type: Int): Motion? = when (type) {
            DetectedActivity.STILL -> STILL
            DetectedActivity.WALKING, DetectedActivity.ON_FOOT -> WALKING
            DetectedActivity.RUNNING -> RUNNING
            DetectedActivity.ON_BICYCLE -> CYCLING
            DetectedActivity.IN_VEHICLE -> VEHICLE
            else -> null
        }

        /**
         * Activité après une suite de transitions (type, entrée/sortie), dans
         * l'ordre : la dernière entrée l'emporte ; sortir de l'activité en
         * cours la rend inconnue.
         */
        fun afterTransitions(current: Motion?, events: List<Pair<Int, Int>>): Motion? =
            events.fold(current) { acc, (type, transition) ->
                val motion = fromDetected(type)
                when {
                    transition == ActivityTransition.ACTIVITY_TRANSITION_ENTER -> motion ?: acc
                    motion == acc -> null
                    else -> acc
                }
            }
    }
}

/**
 * Dernière activité connue et état du GPS, partagés dans le processus entre
 * le récepteur des transitions, le service d'enregistrement et l'écran.
 */
object MotionState {
    private const val PREFS = "motion_state"
    private const val KEY_MOTION = "motion"

    private val _motion = MutableStateFlow<Motion?>(null)
    val motion: StateFlow<Motion?> = _motion.asStateFlow()

    private val _gpsPaused = MutableStateFlow(false)

    /** Vrai quand le service a mis le GPS au ralenti (téléphone immobile). */
    val gpsPaused: StateFlow<Boolean> = _gpsPaused.asStateFlow()

    fun setMotion(motion: Motion?, context: Context? = null) {
        _motion.value = motion
        context?.getSharedPreferences(PREFS, Context.MODE_PRIVATE)?.edit {
            if (motion == null) remove(KEY_MOTION) else putString(KEY_MOTION, motion.wire)
        }
    }

    /** Restaure la dernière activité connue après un redémarrage du processus (START_STICKY). */
    fun restore(context: Context) {
        if (_motion.value != null) return
        val saved = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(KEY_MOTION, null)
        Motion.fromWire(saved)?.let { _motion.value = it }
    }

    fun setGpsPaused(paused: Boolean) {
        _gpsPaused.value = paused
    }
}

/**
 * Règles de la mise en pause du GPS quand le téléphone ne bouge pas.
 *
 * Les capteurs peuvent se tromper : un téléphone posé sur la tablette d'un
 * train se croit immobile. Si, en pause, une position arrive à plus de
 * [ESCAPE_DISTANCE_M] du dernier point, on reprend le rythme normal jusqu'au
 * prochain changement d'activité.
 */
object MotionPolicy {
    /** En pause : une position (Wi-Fi, antennes) toutes les 5 minutes. */
    const val PAUSED_INTERVAL_MS = 5 * 60_000L
    const val PAUSED_MAX_DELAY_MS = 15 * 60_000L

    /** En pause, un saut plus court est du bruit (le serveur fait de même). */
    const val PAUSED_MIN_DISTANCE_M = 300f

    const val ESCAPE_DISTANCE_M = 1_000f

    /** En pause (antennes/Wi-Fi), une position moins précise suffit à détecter un train. */
    const val PAUSED_ESCAPE_MAX_ACCURACY_M = 2_500f

    fun shouldPause(motion: Motion?, escaped: Boolean): Boolean = motion == Motion.STILL && !escaped

    fun escapes(paused: Boolean, distanceM: Float, accuracyM: Float? = null): Boolean =
        paused &&
            distanceM > ESCAPE_DISTANCE_M &&
            (accuracyM == null || accuracyM <= PAUSED_ESCAPE_MAX_ACCURACY_M)

    fun minDistance(mode: TrackingMode, paused: Boolean): Float =
        if (paused) maxOf(mode.minDistanceM, PAUSED_MIN_DISTANCE_M) else mode.minDistanceM
}
