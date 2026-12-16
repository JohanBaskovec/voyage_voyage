package fr.johanbaskovec.voyage.tracking

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.content.ContextCompat

/** État des autorisations nécessaires à un enregistrement fiable. */
data class PermissionState(
    val fineLocation: Boolean,
    val backgroundLocation: Boolean,
    val notifications: Boolean,
    val ignoringBatteryOptimizations: Boolean,
) {
    val canTrack get() = fineLocation
    val allGood get() = fineLocation && backgroundLocation && notifications && ignoringBatteryOptimizations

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
            )
        }
    }
}
