package fr.johanbaskovec.voyage.ui

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Scaffold
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import fr.johanbaskovec.voyage.ui.theme.VoyageTheme

class MainActivity : ComponentActivity() {
    private val vm: MainViewModel by viewModels()

    private val locationPermission =
        registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            vm.refreshPermissions()
        }

    private val singlePermission =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) {
            vm.refreshPermissions()
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            VoyageTheme {
                val settings by vm.settings.collectAsStateWithLifecycle()
                val permissions by vm.permissions.collectAsStateWithLifecycle()
                var showDevices by rememberSaveable { mutableStateOf(false) }

                // Les autorisations ont pu changer dans les réglages du téléphone.
                LifecycleResumeEffect(Unit) {
                    vm.refreshPermissions()
                    onPauseOrDispose { }
                }

                Scaffold(Modifier.fillMaxSize()) { padding ->
                    Box(Modifier.padding(padding)) {
                        val s = settings ?: return@Box
                        when {
                            s.username == null || s.needsLogin -> {
                                val login by vm.login.collectAsStateWithLifecycle()
                                LoginScreen(
                                    initialServer = s.serverUrl,
                                    initialUsername = s.username,
                                    sessionExpired = s.needsLogin,
                                    state = login,
                                    onLogin = vm::login,
                                )
                            }
                            showDevices -> {
                                val devices by vm.devices.collectAsStateWithLifecycle()
                                BackHandler { showDevices = false }
                                DevicesScreen(
                                    state = devices,
                                    onLoad = vm::loadDevices,
                                    onRevoke = vm::revokeDevice,
                                    onBack = { showDevices = false },
                                )
                            }
                            else -> {
                                val home by vm.home.collectAsStateWithLifecycle()
                                val publication by vm.publication.collectAsStateWithLifecycle()
                                // Recharge le délai à chaque retour : l'autre auteur a pu le changer.
                                LifecycleResumeEffect(Unit) {
                                    vm.loadPublication()
                                    onPauseOrDispose { }
                                }
                                HomeScreen(
                                    state = home,
                                    permissions = permissions,
                                    publication = publication,
                                    actions = HomeActions(
                                        onTrackingChange = vm::setTracking,
                                        onModeChange = vm::setMode,
                                        onSyncNow = vm::syncNow,
                                        onPublicDelayChange = vm::setPublicDelay,
                                        onRequestLocation = ::requestLocation,
                                        onRequestBackgroundLocation = ::requestBackgroundLocation,
                                        onRequestNotifications = ::requestNotifications,
                                        onRequestBatteryExemption = ::requestBatteryExemption,
                                        onOpenAppSettings = ::openAppSettings,
                                        onOpenDevices = { showDevices = true },
                                        onOpenSite = { openUrl(s.serverUrl) },
                                        onLogout = vm::logout,
                                    ),
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    private fun requestLocation() {
        locationPermission.launch(
            arrayOf(Manifest.permission.ACCESS_FINE_LOCATION, Manifest.permission.ACCESS_COARSE_LOCATION),
        )
    }

    /** Sur Android 11+, ouvre directement la page « Toujours autoriser ». */
    private fun requestBackgroundLocation() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            singlePermission.launch(Manifest.permission.ACCESS_BACKGROUND_LOCATION)
        }
    }

    private fun requestNotifications() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            singlePermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    @SuppressLint("BatteryLife") // appli personnelle, installée hors Play Store
    private fun requestBatteryExemption() {
        val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS)
            .setData("package:$packageName".toUri())
        try {
            startActivity(intent)
        } catch (e: ActivityNotFoundException) {
            openAppSettings()
        }
    }

    private fun openAppSettings() {
        startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS).setData("package:$packageName".toUri()),
        )
    }

    private fun openUrl(url: String) {
        try {
            startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
        } catch (e: ActivityNotFoundException) {
            // Pas de navigateur installé : rien à faire.
        }
    }
}
