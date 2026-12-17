package fr.johanbaskovec.voyage.ui

import android.app.Application
import android.os.Build
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.AppSettings
import fr.johanbaskovec.voyage.data.PointEntity
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.DeviceDto
import fr.johanbaskovec.voyage.net.StatsDto
import fr.johanbaskovec.voyage.notify.Notifier
import fr.johanbaskovec.voyage.sync.SyncScheduler
import fr.johanbaskovec.voyage.tracking.LocationService
import fr.johanbaskovec.voyage.tracking.PermissionState
import fr.johanbaskovec.voyage.tracking.TrackingMode
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.serialization.SerializationException
import java.io.IOException

data class HomeState(
    val settings: AppSettings = AppSettings(),
    val lastPoint: PointEntity? = null,
    val pendingCount: Int = 0,
    val recentCount: Int = 0,
)

data class LoginState(
    val loading: Boolean = false,
    val error: String? = null,
)

data class DevicesState(
    val loading: Boolean = false,
    val devices: List<DeviceDto> = emptyList(),
    val error: String? = null,
)

/** Délai de publication sur le site (réglage du serveur, commun aux deux auteurs). */
data class PublicationState(
    val hours: Int? = null,
    /** Date de départ (AAAA-MM-JJ), null si aucune. */
    val tripStart: String? = null,
    val saving: Boolean = false,
    val error: String? = null,
)

/** Statistiques du voyage, telles que publiées sur le site. */
data class StatsState(
    val stats: StatsDto? = null,
    val error: String? = null,
)

class MainViewModel(app: Application) : AndroidViewModel(app) {
    private val c = app.container
    private val dao = c.database.points()

    /** null tant que les réglages ne sont pas chargés. */
    val settings: StateFlow<AppSettings?> = c.settings.settings
        .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    val home: StateFlow<HomeState> = combine(
        c.settings.settings,
        dao.lastFlow(),
        dao.pendingCountFlow(),
        dao.countSinceFlow(System.currentTimeMillis() - 24 * 3600 * 1000),
    ) { settings, last, pending, recent ->
        HomeState(settings, last, pending, recent)
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), HomeState())

    private val _permissions = MutableStateFlow(PermissionState.of(app))
    val permissions: StateFlow<PermissionState> = _permissions.asStateFlow()

    private val _login = MutableStateFlow(LoginState())
    val login: StateFlow<LoginState> = _login.asStateFlow()

    private val _devices = MutableStateFlow(DevicesState())
    val devices: StateFlow<DevicesState> = _devices.asStateFlow()

    private val _publication = MutableStateFlow(PublicationState())
    val publication: StateFlow<PublicationState> = _publication.asStateFlow()

    fun loadPublication() {
        val token = c.tokens.get() ?: return
        viewModelScope.launch {
            try {
                val res = c.api.siteSettings(c.settings.current().serverUrl, token)
                _publication.value = PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
            } catch (e: IOException) {
                _publication.update { it.copy(error = "Délai de publication inconnu : ${e.message}") }
            }
        }
    }

    fun setPublicDelay(hours: Int) {
        val token = c.tokens.get() ?: return
        val previous = _publication.value
        _publication.value = previous.copy(hours = hours, saving = true, error = null)
        viewModelScope.launch {
            _publication.value = try {
                val res = c.api.setPublicDelay(c.settings.current().serverUrl, token, hours)
                PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
            } catch (e: IOException) {
                previous.copy(error = "Délai non enregistré : ${e.message}")
            }
            loadStats()
        }
    }

    /** [date] : AAAA-MM-JJ, ou null pour compter toutes les positions. */
    fun setTripStart(date: String?) {
        val token = c.tokens.get() ?: return
        val previous = _publication.value
        _publication.value = previous.copy(tripStart = date, saving = true, error = null)
        viewModelScope.launch {
            _publication.value = try {
                val res = c.api.setTripStart(c.settings.current().serverUrl, token, date)
                PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
            } catch (e: IOException) {
                previous.copy(error = "Date de départ non enregistrée : ${e.message}")
            }
            loadStats()
        }
    }

    private val _stats = MutableStateFlow(StatsState())
    val stats: StateFlow<StatsState> = _stats.asStateFlow()

    fun loadStats() {
        viewModelScope.launch {
            _stats.value = try {
                StatsState(stats = c.api.stats(c.settings.current().serverUrl))
            } catch (e: IOException) {
                _stats.value.copy(error = "Statistiques indisponibles : ${e.message}")
            } catch (e: SerializationException) {
                _stats.value.copy(error = "Statistiques illisibles : ${e.message}")
            }
        }
    }

    fun refreshPermissions() {
        _permissions.value = PermissionState.of(getApplication())
    }

    fun login(serverUrl: String, username: String, password: String) {
        val server = serverUrl.trim().trimEnd('/')
        if (username.isBlank() || password.isEmpty()) return
        _login.value = LoginState(loading = true)
        viewModelScope.launch {
            try {
                val deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
                val res = c.api.login(server, username.trim(), password, deviceName)
                c.tokens.set(res.token)
                c.settings.setLoggedIn(server, res.user.username, res.user.displayName)
                _login.value = LoginState()
                SyncScheduler.syncNow(getApplication())
                // Si l'enregistrement tournait avant l'expiration de la session, il continue.
                if (c.settings.current().trackingEnabled) LocationService.start(getApplication())
            } catch (e: ApiException) {
                _login.value = LoginState(
                    error = when (e.status) {
                        401 -> "Identifiant ou mot de passe incorrect."
                        429 -> "Trop de tentatives. Réessayez dans un quart d'heure."
                        else -> "Erreur du serveur : ${e.message}"
                    },
                )
            } catch (e: IOException) {
                _login.value = LoginState(error = "Impossible de joindre le serveur. Vérifiez la connexion et l'adresse.")
            } catch (e: IllegalArgumentException) {
                _login.value = LoginState(error = "Adresse du serveur invalide.")
            }
        }
    }

    fun setTracking(enabled: Boolean) {
        viewModelScope.launch {
            c.settings.setTrackingEnabled(enabled)
            if (enabled) LocationService.start(getApplication()) else LocationService.stop(getApplication())
        }
    }

    fun setMode(mode: TrackingMode) {
        viewModelScope.launch {
            c.settings.setTrackingMode(mode)
            if (c.settings.current().trackingEnabled) LocationService.start(getApplication())
        }
    }

    fun syncNow() = SyncScheduler.syncNow(getApplication())

    fun loadDevices() {
        val token = c.tokens.get() ?: return
        _devices.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            _devices.value = try {
                DevicesState(devices = c.api.devices(c.settings.current().serverUrl, token))
            } catch (e: IOException) {
                DevicesState(error = "Impossible de charger les appareils : ${e.message}")
            }
        }
    }

    fun revokeDevice(id: Long) {
        val token = c.tokens.get() ?: return
        viewModelScope.launch {
            try {
                c.api.revokeDevice(c.settings.current().serverUrl, token, id)
                if (_devices.value.devices.any { it.id == id && it.current }) {
                    // Ce téléphone vient d'être déconnecté.
                    LocationService.stop(getApplication())
                    c.tokens.clear()
                    c.settings.setLoggedOut()
                } else {
                    loadDevices()
                }
            } catch (e: IOException) {
                _devices.update { it.copy(error = "Échec de la déconnexion : ${e.message}") }
            }
        }
    }

    fun logout() {
        viewModelScope.launch {
            LocationService.stop(getApplication())
            val token = c.tokens.get()
            if (token != null) {
                // Au mieux : si le serveur est injoignable, le jeton est quand même oublié ici.
                try {
                    c.api.logout(c.settings.current().serverUrl, token)
                } catch (e: IOException) {
                    Log.w("MainViewModel", "logout request failed", e)
                }
            }
            c.tokens.clear()
            Notifier.cancelAll(getApplication())
            c.settings.setLoggedOut()
        }
    }
}
