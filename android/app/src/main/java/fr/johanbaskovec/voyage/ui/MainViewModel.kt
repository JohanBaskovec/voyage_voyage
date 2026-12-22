package fr.johanbaskovec.voyage.ui

import android.app.Application
import android.os.Build
import android.util.Log
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import fr.johanbaskovec.voyage.container
import fr.johanbaskovec.voyage.data.AppSettings
import fr.johanbaskovec.voyage.data.PointEntity
import fr.johanbaskovec.voyage.data.TokenRead
import fr.johanbaskovec.voyage.net.ApiException
import fr.johanbaskovec.voyage.net.DeviceDto
import fr.johanbaskovec.voyage.net.StatsDto
import fr.johanbaskovec.voyage.notify.Notifier
import fr.johanbaskovec.voyage.sync.SyncScheduler
import fr.johanbaskovec.voyage.tracking.LocationService
import fr.johanbaskovec.voyage.tracking.PermissionState
import fr.johanbaskovec.voyage.tracking.TrackingMode
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.flatMapLatest
import kotlinx.coroutines.flow.flow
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
    val revoking: Long? = null,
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
    val tripStartError: String? = null,
)

/** Statistiques du voyage, telles que publiées sur le site. */
data class StatsState(
    val stats: StatsDto? = null,
    val error: String? = null,
)

@OptIn(ExperimentalCoroutinesApi::class)
class MainViewModel(app: Application) : AndroidViewModel(app) {
    private val c = app.container
    private val dao = c.database.points()

    /** null tant que les réglages ne sont pas chargés. */
    val settings: StateFlow<AppSettings?> = c.settings.settings
        .stateIn(viewModelScope, SharingStarted.Eagerly, null)

    /** Fenêtre glissante de 24 h, recalculée toutes les minutes. */
    private val recentCountFlow = flow {
        while (true) {
            emit(System.currentTimeMillis() - 24 * 3600 * 1000L)
            delay(60_000)
        }
    }.flatMapLatest { since -> dao.countSinceFlow(since) }

    val home: StateFlow<HomeState> = combine(
        c.settings.settings,
        dao.lastFlow(),
        dao.pendingCountFlow(),
        recentCountFlow,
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

    private suspend fun readToken(): TokenRead {
        val read = c.tokens.readAsync()
        if (read is TokenRead.Invalidated && c.settings.current().username != null) {
            c.settings.setNeedsLogin()
        }
        return read
    }

    private suspend fun handleUnauthorized(e: Throwable) {
        if (e is ApiException && e.isUnauthorized) {
            c.settings.setNeedsLogin()
        }
    }

    fun loadPublication() {
        viewModelScope.launch {
            val token = when (val read = readToken()) {
                is TokenRead.Present -> read.token
                TokenRead.TransientError -> {
                    _publication.update { it.copy(error = KEYSTORE_TRANSIENT_ERROR) }
                    return@launch
                }
                TokenRead.Empty, TokenRead.Invalidated -> return@launch
            }
            try {
                val res = c.api.siteSettings(c.settings.current().serverUrl, token)
                _publication.update { cur ->
                    if (cur.saving) cur else PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
                }
            } catch (e: ApiException) {
                handleUnauthorized(e)
                _publication.update { it.copy(error = "Délai de publication inconnu : ${e.message}") }
            } catch (e: IOException) {
                _publication.update { it.copy(error = "Délai de publication inconnu : ${e.message}") }
            } catch (e: SerializationException) {
                _publication.update { it.copy(error = "Réponse du serveur illisible (portail Wi-Fi ?).") }
            }
        }
    }

    fun setPublicDelay(hours: Int) {
        if (_publication.value.saving) return
        val previous = _publication.value
        _publication.value = previous.copy(hours = hours, saving = true, error = null)
        viewModelScope.launch {
            val token = when (val read = readToken()) {
                is TokenRead.Present -> read.token
                TokenRead.TransientError -> {
                    _publication.value = previous.copy(saving = false, error = KEYSTORE_TRANSIENT_ERROR)
                    return@launch
                }
                TokenRead.Empty, TokenRead.Invalidated -> {
                    _publication.value = previous
                    return@launch
                }
            }
            var ok = false
            _publication.value = try {
                val res = c.api.setPublicDelay(c.settings.current().serverUrl, token, hours)
                ok = true
                PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
            } catch (e: ApiException) {
                handleUnauthorized(e)
                previous.copy(saving = false, error = "Délai non enregistré : ${e.message}")
            } catch (e: IOException) {
                previous.copy(saving = false, error = "Délai non enregistré : ${e.message}")
            } catch (e: SerializationException) {
                previous.copy(saving = false, error = "Réponse du serveur illisible (portail Wi-Fi ?).")
            }
            if (ok) loadStats()
        }
    }

    /** [date] : AAAA-MM-JJ, ou null pour compter toutes les positions. */
    fun setTripStart(date: String?) {
        if (_publication.value.saving) return
        val previous = _publication.value
        _publication.value = previous.copy(tripStart = date, saving = true, tripStartError = null)
        viewModelScope.launch {
            val token = when (val read = readToken()) {
                is TokenRead.Present -> read.token
                TokenRead.TransientError -> {
                    _publication.value = previous.copy(saving = false, tripStartError = KEYSTORE_TRANSIENT_ERROR)
                    return@launch
                }
                TokenRead.Empty, TokenRead.Invalidated -> {
                    _publication.value = previous
                    return@launch
                }
            }
            var ok = false
            _publication.value = try {
                val res = c.api.setTripStart(c.settings.current().serverUrl, token, date)
                ok = true
                PublicationState(hours = res.publicDelayHours, tripStart = res.tripStart)
            } catch (e: ApiException) {
                handleUnauthorized(e)
                previous.copy(saving = false, tripStartError = "Date de départ non enregistrée : ${e.message}")
            } catch (e: IOException) {
                previous.copy(saving = false, tripStartError = "Date de départ non enregistrée : ${e.message}")
            } catch (e: SerializationException) {
                previous.copy(saving = false, tripStartError = "Réponse du serveur illisible (portail Wi-Fi ?).")
            }
            if (ok) loadStats()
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
                _stats.value.copy(error = "Statistiques illisibles (portail Wi-Fi ?).")
            }
        }
    }

    fun refreshPermissions() {
        _permissions.value = PermissionState.of(getApplication())
    }

    /** Relance l'enregistrement si le système (ex. MIUI) l'a coupé alors qu'il est activé. */
    fun ensureTrackingRunning() {
        viewModelScope.launch {
            val s = c.settings.current()
            if (s.username != null && !s.needsLogin && s.trackingEnabled && PermissionState.of(getApplication()).canTrack) {
                LocationService.ensureRunning(getApplication())
            }
        }
    }

    fun login(serverUrl: String, username: String, password: String) {
        val server = serverUrl.trim().trimEnd('/')
        if (username.isBlank() || password.isEmpty() || _login.value.loading) return
        _login.value = LoginState(loading = true)
        viewModelScope.launch {
            try {
                val deviceName = "${Build.MANUFACTURER} ${Build.MODEL}".trim()
                val res = c.api.login(server, username.trim(), password, deviceName)
                c.tokens.setAsync(res.token)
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
            } catch (e: SerializationException) {
                _login.value = LoginState(error = "Réponse inattendue du serveur. Vérifiez l'adresse ou le Wi-Fi.")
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
        _devices.update { it.copy(loading = true, error = null) }
        viewModelScope.launch {
            val token = when (val read = readToken()) {
                is TokenRead.Present -> read.token
                TokenRead.TransientError -> {
                    _devices.update { it.copy(loading = false, error = KEYSTORE_TRANSIENT_ERROR) }
                    return@launch
                }
                TokenRead.Empty, TokenRead.Invalidated -> {
                    _devices.update { it.copy(loading = false) }
                    return@launch
                }
            }
            val serverUrl = c.settings.current().serverUrl
            try {
                val list = c.api.devices(serverUrl, token)
                _devices.update { cur -> cur.copy(devices = list, loading = false, error = null) }
            } catch (e: ApiException) {
                handleUnauthorized(e)
                _devices.update { it.copy(loading = false, error = "Impossible de charger les appareils : ${e.message}") }
            } catch (e: IOException) {
                _devices.update { it.copy(loading = false, error = "Impossible de charger les appareils : ${e.message}") }
            } catch (e: SerializationException) {
                _devices.update { it.copy(loading = false, error = "Réponse du serveur illisible (portail Wi-Fi ?).") }
            }
        }
    }

    fun revokeDevice(id: Long) {
        if (_devices.value.revoking != null) return
        _devices.update { it.copy(revoking = id, error = null) }
        viewModelScope.launch {
            val token = when (val read = readToken()) {
                is TokenRead.Present -> read.token
                TokenRead.TransientError -> {
                    _devices.update { it.copy(revoking = null, error = KEYSTORE_TRANSIENT_ERROR) }
                    return@launch
                }
                TokenRead.Empty, TokenRead.Invalidated -> {
                    _devices.update { it.copy(revoking = null) }
                    return@launch
                }
            }
            try {
                c.api.revokeDevice(c.settings.current().serverUrl, token, id)
                if (_devices.value.devices.any { it.id == id && it.current }) {
                    // Ce téléphone vient d'être déconnecté.
                    LocationService.stop(getApplication())
                    c.tokens.clearAsync()
                    Notifier.cancelAll(getApplication())
                    resetForLogout()
                    c.settings.setLoggedOut()
                } else {
                    _devices.update { it.copy(revoking = null) }
                    loadDevices()
                }
            } catch (e: ApiException) {
                handleUnauthorized(e)
                _devices.update { it.copy(revoking = null, error = "Échec de la déconnexion : ${e.message}") }
            } catch (e: IOException) {
                _devices.update { it.copy(revoking = null, error = "Échec de la déconnexion : ${e.message}") }
            } catch (e: SerializationException) {
                _devices.update { it.copy(revoking = null, error = "Réponse du serveur illisible.") }
            }
        }
    }

    private var loggingOut = false

    fun logout() {
        if (loggingOut) return
        loggingOut = true
        viewModelScope.launch {
            try {
                LocationService.stop(getApplication())
                val serverUrl = c.settings.current().serverUrl
                val token = c.tokens.getAsync()
                c.tokens.clearAsync()
                Notifier.cancelAll(getApplication())
                resetForLogout()
                c.settings.setLoggedOut()
                // Révocation côté serveur en arrière-plan pour ne pas bloquer la sortie hors ligne.
                if (token != null) {
                    launch {
                        try {
                            c.api.logout(serverUrl, token)
                        } catch (e: IOException) {
                            Log.w("MainViewModel", "logout request failed", e)
                        }
                    }
                }
            } finally {
                loggingOut = false
            }
        }
    }

    fun resetForLogout() {
        _devices.value = DevicesState()
        _publication.value = PublicationState()
        _stats.value = StatsState()
        _login.value = LoginState()
    }

    private companion object {
        const val KEYSTORE_TRANSIENT_ERROR = "Clé de session temporairement indisponible, réessayez."
    }
}
