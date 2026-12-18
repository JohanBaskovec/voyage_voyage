package fr.johanbaskovec.voyage.tracking

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import fr.johanbaskovec.voyage.container
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch

/**
 * Relance l'enregistrement après un redémarrage du téléphone ou une mise
 * à jour de l'appli, s'il était actif.
 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED &&
            intent.action != Intent.ACTION_MY_PACKAGE_REPLACED
        ) {
            return
        }
        val pending = goAsync()
        CoroutineScope(Dispatchers.Default).launch {
            try {
                val settings = context.container.settings.current()
                if (settings.trackingEnabled && !settings.needsLogin &&
                    PermissionState.of(context).backgroundLocation
                ) {
                    LocationService.start(context)
                }
            } catch (e: Exception) {
                Log.w("BootReceiver", "cannot restart tracking after boot/update", e)
            } finally {
                pending.finish()
            }
        }
    }
}
