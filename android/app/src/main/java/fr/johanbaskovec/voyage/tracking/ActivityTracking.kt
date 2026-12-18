package fr.johanbaskovec.voyage.tracking

import android.annotation.SuppressLint
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import com.google.android.gms.location.ActivityRecognition
import com.google.android.gms.location.ActivityTransition
import com.google.android.gms.location.ActivityTransitionRequest
import com.google.android.gms.location.ActivityTransitionResult

/**
 * Abonnement aux changements d'activité (immobile, à pied, en voiture…).
 * Facultatif : sans l'autorisation « Activité physique », l'enregistrement
 * fonctionne comme avant.
 */
object ActivityTracking {
    private const val TAG = "ActivityTracking"

    @SuppressLint("MissingPermission") // vérifiée juste avant
    fun start(context: Context) {
        if (!PermissionState.of(context).activityRecognition) return
        val transitions = Motion.DETECTED_TYPES.flatMap { type ->
            listOf(ActivityTransition.ACTIVITY_TRANSITION_ENTER, ActivityTransition.ACTIVITY_TRANSITION_EXIT).map {
                ActivityTransition.Builder().setActivityType(type).setActivityTransition(it).build()
            }
        }
        val pi = pendingIntent(context, create = true) ?: return
        ActivityRecognition.getClient(context)
            .requestActivityTransitionUpdates(ActivityTransitionRequest(transitions), pi)
            .addOnFailureListener { Log.w(TAG, "activity transitions unavailable", it) }
    }

    @SuppressLint("MissingPermission")
    fun stop(context: Context) {
        MotionState.setMotion(null, context)
        val pi = pendingIntent(context, create = false) ?: return
        try {
            ActivityRecognition.getClient(context)
                .removeActivityTransitionUpdates(pi)
                .addOnFailureListener { Log.w(TAG, "cannot remove activity transitions", it) }
        } catch (e: SecurityException) {
            Log.w(TAG, "cannot remove activity transitions", e)
        }
    }

    private fun pendingIntent(context: Context, create: Boolean): PendingIntent? {
        // Modifiable : les services Google y ajoutent le résultat.
        val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        val flag = if (create) PendingIntent.FLAG_UPDATE_CURRENT else PendingIntent.FLAG_NO_CREATE
        return PendingIntent.getBroadcast(
            context,
            0,
            Intent(context, ActivityReceiver::class.java),
            flag or mutable,
        )
    }
}

/** Reçoit les transitions d'activité et met à jour [MotionState]. */
class ActivityReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (!ActivityTransitionResult.hasResult(intent)) return
        val result = ActivityTransitionResult.extractResult(intent) ?: return
        MotionState.restore(context)
        val events = result.transitionEvents.map { it.activityType to it.transitionType }
        val motion = Motion.afterTransitions(MotionState.motion.value, events)
        Log.i("ActivityReceiver", "activity: $motion")
        MotionState.setMotion(motion, context)
    }
}
