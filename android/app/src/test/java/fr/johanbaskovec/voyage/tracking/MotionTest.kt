package fr.johanbaskovec.voyage.tracking

import com.google.android.gms.location.ActivityTransition.ACTIVITY_TRANSITION_ENTER
import com.google.android.gms.location.ActivityTransition.ACTIVITY_TRANSITION_EXIT
import com.google.android.gms.location.DetectedActivity
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MotionTest {
    @Test
    fun transitionsGiveTheCurrentActivity() {
        val events = listOf(
            DetectedActivity.WALKING to ACTIVITY_TRANSITION_EXIT,
            DetectedActivity.STILL to ACTIVITY_TRANSITION_ENTER,
        )
        assertEquals(Motion.STILL, Motion.afterTransitions(Motion.WALKING, events))
        // Sortir de l'activité en cours, sans nouvelle entrée : inconnue.
        assertNull(Motion.afterTransitions(Motion.STILL, listOf(DetectedActivity.STILL to ACTIVITY_TRANSITION_EXIT)))
        // Sortir d'une autre activité ne change rien.
        assertEquals(
            Motion.VEHICLE,
            Motion.afterTransitions(Motion.VEHICLE, listOf(DetectedActivity.WALKING to ACTIVITY_TRANSITION_EXIT)),
        )
        assertEquals(
            Motion.CYCLING,
            Motion.afterTransitions(null, listOf(DetectedActivity.ON_BICYCLE to ACTIVITY_TRANSITION_ENTER)),
        )
    }

    @Test
    fun wireNamesMatchTheServer() {
        assertEquals(
            listOf("still", "walking", "running", "cycling", "vehicle"),
            Motion.entries.map { it.wire },
        )
        assertEquals(Motion.entries.size, Motion.DETECTED_TYPES.mapNotNull(Motion::fromDetected).toSet().size)
    }

    @Test
    fun gpsPausesWhenStillUnlessTheTrainProvedOtherwise() {
        assertTrue(MotionPolicy.shouldPause(Motion.STILL, escaped = false))
        assertFalse(MotionPolicy.shouldPause(Motion.STILL, escaped = true))
        assertFalse(MotionPolicy.shouldPause(Motion.WALKING, escaped = false))
        assertFalse(MotionPolicy.shouldPause(null, escaped = false))

        // Téléphone posé dans un train : 3 km en 5 minutes (même avec précision antenne 800 m), on reprend.
        assertTrue(MotionPolicy.escapes(paused = true, distanceM = 3_000f))
        assertTrue(MotionPolicy.escapes(paused = true, distanceM = 3_000f, accuracyM = 800f))
        assertFalse(MotionPolicy.escapes(paused = true, distanceM = 3_000f, accuracyM = 5_000f))
        assertFalse(MotionPolicy.escapes(paused = true, distanceM = 250f))
        assertFalse(MotionPolicy.escapes(paused = false, distanceM = 3_000f))

        assertEquals(300f, MotionPolicy.minDistance(TrackingMode.NORMAL, paused = true))
        assertEquals(100f, MotionPolicy.minDistance(TrackingMode.NORMAL, paused = false))
        assertEquals(300f, MotionPolicy.minDistance(TrackingMode.ECO, paused = true))
        assertEquals(Motion.STILL, Motion.fromWire("still"))
        assertNull(Motion.fromWire("unknown"))
    }
}
