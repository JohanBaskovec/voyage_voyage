package fr.johanbaskovec.voyage.tracking

import android.app.Application
import android.location.LocationManager
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import java.time.ZoneId
import java.time.ZonedDateTime
import java.util.Locale

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = Application::class)
class LocationStatusTest {
    @Test
    fun notificationTimeIncludesDateWhenNotToday() {
        val zone = ZoneId.of("Europe/Paris")
        val now = ZonedDateTime.of(2026, 12, 22, 16, 55, 0, 0, zone).toInstant().toEpochMilli()
        val sameDay = ZonedDateTime.of(2026, 12, 22, 15, 50, 0, 0, zone).toInstant().toEpochMilli()
        val fiveDaysAgo = ZonedDateTime.of(2026, 12, 17, 15, 50, 0, 0, zone).toInstant().toEpochMilli()
        val lastYear = ZonedDateTime.of(2025, 12, 17, 15, 50, 0, 0, zone).toInstant().toEpochMilli()

        assertEquals("15:50", formatNotificationTime(sameDay, now, zone, Locale.FRANCE))
        assertEquals("17 déc., 15:50", formatNotificationTime(fiveDaysAgo, now, zone, Locale.FRANCE))
        assertEquals("17 déc. 2025, 15:50", formatNotificationTime(lastYear, now, zone, Locale.FRANCE))
    }

    @Test
    fun systemLocationStateAffectsPermissionSummary() {
        val context = ApplicationProvider.getApplicationContext<Application>()
        val manager = context.getSystemService(LocationManager::class.java)
        val shadow = shadowOf(manager)

        shadow.setLocationEnabled(false)
        assertFalse(isSystemLocationEnabled(context))
        val disabled = PermissionState(
            fineLocation = true,
            backgroundLocation = true,
            notifications = true,
            ignoringBatteryOptimizations = true,
            activityRecognition = true,
            locationEnabled = false,
        )
        assertTrue(disabled.canTrack)
        assertFalse(disabled.allGood)

        shadow.setLocationEnabled(true)
        assertTrue(isSystemLocationEnabled(context))
        assertTrue(disabled.copy(locationEnabled = true).allGood)
    }
}
