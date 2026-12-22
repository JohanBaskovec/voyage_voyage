package fr.johanbaskovec.voyage.tracking

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.location.LocationManager
import android.os.Build
import android.os.PowerManager
import androidx.core.content.ContextCompat
import androidx.core.location.LocationManagerCompat

/** État des autorisations nécessaires à un enregistrement fiable. */
data class PermissionState(
    val fineLocation: Boolean,
    val backgroundLocation: Boolean,
    val notifications: Boolean,
    val ignoringBatteryOptimizations: Boolean,
    /** Facultative : met le GPS en pause quand le téléphone ne bouge pas. */
    val activityRecognition: Boolean = true,
    /** Bouton « Localisation » (GPS) activé dans les réglages du téléphone. */
    val locationEnabled: Boolean = true,
) {
    val canTrack get() = fineLocation
    val allGood get() =
        fineLocation &&
            backgroundLocation &&
            notifications &&
            ignoringBatteryOptimizations &&
            activityRecognition &&
            locationEnabled

    companion object {
        fun of(context: Context): PermissionState {
            fun granted(p: String) =
                ContextCompat.checkSelfPermission(context, p) == PackageManager.PERMISSION_GRANTED
            val power = context.getSystemService(PowerManager::class.java)
            return PermissionState(
                fineLocation = granted(Manifest.permission.ACCESS_FINE_LOCATION),
                // Avant Android 10, la position en arrière-plan est incluse dans la position précise.
                backgroundLocation = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    granted(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
                } else {
                    granted(Manifest.permission.ACCESS_FINE_LOCATION)
                },
                notifications = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                    granted(Manifest.permission.POST_NOTIFICATIONS),
                ignoringBatteryOptimizations = power.isIgnoringBatteryOptimizations(context.packageName),
                // Avant Android 10, l'autorisation est accordée à l'installation.
                activityRecognition = Build.VERSION.SDK_INT < Build.VERSION_CODES.Q ||
                    granted(Manifest.permission.ACTIVITY_RECOGNITION),
                locationEnabled = isSystemLocationEnabled(context),
            )
        }
    }
}

/** Vrai quand la localisation (GPS) du téléphone est activée dans les réglages système. */
fun isSystemLocationEnabled(context: Context): Boolean {
    val manager = context.getSystemService(LocationManager::class.java) ?: return false
    return LocationManagerCompat.isLocationEnabled(manager)
}
