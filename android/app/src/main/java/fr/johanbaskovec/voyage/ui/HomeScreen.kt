package fr.johanbaskovec.voyage.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import fr.johanbaskovec.voyage.tracking.LocationService
import fr.johanbaskovec.voyage.tracking.MotionState
import fr.johanbaskovec.voyage.tracking.PermissionState
import fr.johanbaskovec.voyage.tracking.TrackingMode
import fr.johanbaskovec.voyage.ui.theme.StatNumber
import kotlinx.coroutines.delay
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToInt

/** Actions déclenchées depuis l'écran d'accueil. */
class HomeActions(
    val onTrackingChange: (Boolean) -> Unit,
    val onModeChange: (TrackingMode) -> Unit,
    val onSyncNow: () -> Unit,
    val onPublicDelayChange: (Int) -> Unit,
    val onTripStartChange: (String?) -> Unit,
    val onOpenDepartements: () -> Unit,
    val onOpenLocationSettings: () -> Unit,
    val onRequestLocation: () -> Unit,
    val onRequestBackgroundLocation: () -> Unit,
    val onRequestNotifications: () -> Unit,
    val onRequestBatteryExemption: () -> Unit,
    val onRequestActivity: () -> Unit,
    val onOpenAppSettings: () -> Unit,
    val onOpenDevices: () -> Unit,
    val onOpenPosts: () -> Unit,
    val onOpenMessages: () -> Unit,
    val onOpenComments: () -> Unit,
    val onOpenContacts: () -> Unit,
    val onOpenGuests: () -> Unit,
    val onNewPost: () -> Unit,
    val onOpenSite: () -> Unit,
    val onLogout: () -> Unit,
)

@Composable
fun HomeScreen(
    state: HomeState,
    permissions: PermissionState,
    publication: PublicationState,
    stats: StatsState,
    inbox: InboxState,
    actions: HomeActions,
    modifier: Modifier = Modifier,
) {
    // Rafraîchit les « il y a 3 min » toutes les 30 secondes.
    val now by produceState(System.currentTimeMillis()) {
        while (true) {
            delay(30_000)
            value = System.currentTimeMillis()
        }
    }
    var confirmLogout by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
    val s = state.settings

    Column(
        modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column {
            Text("Voyage Voyage", style = MaterialTheme.typography.headlineMedium)
            Text(
                "Connecté en tant que ${s.displayName ?: s.username}",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        if (!permissions.allGood) {
            PermissionsCard(permissions, actions)
        }

        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Button(onClick = actions.onNewPost, modifier = Modifier.weight(1f)) { Text("Écrire un post") }
            FilledTonalButton(onClick = actions.onOpenPosts, modifier = Modifier.weight(1f)) { Text("Nos posts") }
        }

        ProchesCard(inbox, actions)

        StatsCard(stats, actions.onOpenDepartements)

        TrackingCard(
            enabled = s.trackingEnabled,
            canTrack = permissions.canTrack,
            locationEnabled = permissions.locationEnabled,
            mode = s.trackingMode,
            onEnabledChange = actions.onTrackingChange,
            onModeChange = actions.onModeChange,
        )

        StatusCard(state, now, actions.onSyncNow)

        PublicationCard(publication, actions.onPublicDelayChange)

        TripStartCard(publication, actions.onTripStartChange)

        Text(
            "Un seul téléphone doit enregistrer le trajet à la fois, sinon il apparaîtra en double.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            OutlinedButton(onClick = actions.onOpenSite) { Text("Voir le site") }
            OutlinedButton(onClick = actions.onOpenDevices) { Text("Appareils") }
        }
        TextButton(onClick = { confirmLogout = true }) { Text("Se déconnecter") }
    }

    if (confirmLogout) {
        AlertDialog(
            onDismissRequest = { confirmLogout = false },
            title = { Text("Se déconnecter ?") },
            text = {
                Text(
                    buildString {
                        append("L'enregistrement du trajet s'arrêtera sur ce téléphone.")
                        if (state.pendingCount > 0) {
                            append(" ${state.pendingCount} positions pas encore envoyées restent sur le téléphone ")
                            append("et partiront à la prochaine connexion.")
                        }
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmLogout = false
                    actions.onLogout()
                }) { Text("Se déconnecter") }
            },
            dismissButton = { TextButton(onClick = { confirmLogout = false }) { Text("Annuler") } },
        )
    }
}

@Composable
private fun TrackingCard(
    enabled: Boolean,
    canTrack: Boolean,
    locationEnabled: Boolean,
    mode: TrackingMode,
    onEnabledChange: (Boolean) -> Unit,
    onModeChange: (TrackingMode) -> Unit,
) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Enregistrer le trajet", style = MaterialTheme.typography.titleLarge)
                    val gpsPaused by MotionState.gpsPaused.collectAsStateWithLifecycle()
                    val serviceRunning by LocationService.running.collectAsStateWithLifecycle()
                    val serviceLocationEnabled by LocationService.locationEnabled.collectAsStateWithLifecycle()
                    val requestFailed by LocationService.requestFailed.collectAsStateWithLifecycle()
                    val gpsOn = if (serviceRunning) serviceLocationEnabled else locationEnabled
                    val warning = enabled && canTrack && (!gpsOn || requestFailed)
                    Text(
                        when {
                            !canTrack -> "Autorisez d'abord l'accès à la position."
                            enabled && !gpsOn -> "Localisation du téléphone désactivée : aucune position enregistrée."
                            enabled && requestFailed -> "Accès au GPS impossible."
                            enabled && gpsPaused -> "Téléphone immobile : GPS au ralenti."
                            enabled -> "En cours, même écran éteint."
                            else -> "En pause."
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = when {
                            warning -> MaterialTheme.colorScheme.error
                            enabled && canTrack -> MaterialTheme.colorScheme.primary
                            else -> MaterialTheme.colorScheme.onSurfaceVariant
                        },
                    )
                }
                Switch(checked = enabled && canTrack, onCheckedChange = onEnabledChange, enabled = canTrack)
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth()) {
                TrackingMode.entries.forEachIndexed { i, m ->
                    SegmentedButton(
                        selected = m == mode,
                        onClick = { onModeChange(m) },
                        shape = SegmentedButtonDefaults.itemShape(i, TrackingMode.entries.size),
                    ) { Text(m.label()) }
                }
            }
            Text(
                mode.description(),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

/** Messages, commentaires et invités, avec ce qui est nouveau. */
@Composable
private fun ProchesCard(inbox: InboxState, actions: HomeActions) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(vertical = 6.dp)) {
            Text(
                "Nos proches",
                style = MaterialTheme.typography.titleMedium,
                modifier = Modifier.padding(start = 16.dp, top = 8.dp, bottom = 2.dp),
            )
            ProchesRow("Messages", inbox.unreadMessages, "non lu", "non lus", actions.onOpenMessages)
            ProchesRow("Commentaires", inbox.newComments, "nouveau", "nouveaux", actions.onOpenComments)
            ProchesRow("Contacts", 0, "", "", actions.onOpenContacts)
            ProchesRow("Invitations et comptes", 0, "", "", actions.onOpenGuests)
        }
    }
}

@Composable
private fun ProchesRow(label: String, count: Int, one: String, many: String, onClick: () -> Unit) {
    TextButton(onClick = onClick, modifier = Modifier.fillMaxWidth().padding(horizontal = 4.dp)) {
        Text(label, modifier = Modifier.weight(1f))
        if (count > 0) {
            Badge(containerColor = MaterialTheme.colorScheme.tertiary) {
                Text("$count " + if (count > 1) many else one, modifier = Modifier.padding(horizontal = 4.dp))
            }
        }
    }
}

private fun TrackingMode.label() = when (this) {
    TrackingMode.ECO -> "Économe"
    TrackingMode.NORMAL -> "Normal"
    TrackingMode.PRECISE -> "Précis"
}

private fun TrackingMode.description() = when (this) {
    TrackingMode.ECO -> "Un point tous les 250 m environ. Idéal pour les longues journées loin d'une prise."
    TrackingMode.NORMAL -> "Un point tous les 100 m environ. Le bon compromis pour la voiture, le train ou la ville."
    TrackingMode.PRECISE -> "Un point tous les 25 m. Pour la randonnée ou le vélo, mais la batterie descend vite."
}

@Composable
private fun StatusCard(state: HomeState, now: Long, onSyncNow: () -> Unit) {
    val s = state.settings
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
            Row {
                Stat(state.recentCount.toString(), "points ces dernières 24 h", Modifier.weight(1f))
                Stat(
                    state.pendingCount.toString(),
                    "en attente d'envoi",
                    Modifier.weight(1f),
                    highlight = state.pendingCount > 0,
                )
            }
            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            InfoLine(
                "Dernière position",
                state.lastPoint?.let {
                    "${relative(it.recordedAt, now)} · " +
                        String.format(Locale.FRANCE, "%.4f, %.4f", it.lat, it.lon)
                } ?: "aucune pour l'instant",
            )
            InfoLine("Dernier envoi", s.lastSyncAt?.let { relative(it, now) } ?: "jamais")
            s.lastSyncError?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
            FilledTonalButton(onClick = onSyncNow) { Text("Envoyer maintenant") }
        }
    }
}

/** Crans du curseur de délai, en heures. */
private val DELAY_STEPS = listOf(0, 1, 2, 6, 12, 24, 48, 72, 168)

private fun delayLabel(hours: Int) = when {
    hours == 0 -> "Immédiat"
    hours == 168 -> "1 semaine"
    else -> "$hours h"
}

@Composable
private fun PublicationCard(state: PublicationState, onChange: (Int) -> Unit) {
    val hours = state.hours
    // Position du curseur pendant qu'on le fait glisser, null sinon.
    var dragged by remember { mutableStateOf<Float?>(null) }
    val index = dragged ?: DELAY_STEPS.indexOfLast { it <= (hours ?: 48) }.coerceAtLeast(0).toFloat()
    // La valeur du serveur peut ne pas tomber sur un cran : on l'affiche telle quelle.
    val shown = dragged?.let { DELAY_STEPS[it.roundToInt().coerceIn(DELAY_STEPS.indices)] } ?: hours
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Délai de publication", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Text(
                    when {
                        shown == null -> "…"
                        state.saving -> "${delayLabel(shown)} · envoi…"
                        else -> delayLabel(shown)
                    },
                    style = MaterialTheme.typography.titleMedium,
                    color = if (shown == 0) MaterialTheme.colorScheme.secondary else MaterialTheme.colorScheme.primary,
                )
            }
            Slider(
                value = index,
                onValueChange = { dragged = it },
                onValueChangeFinished = {
                    val finalIndex = dragged ?: index
                    val chosen = DELAY_STEPS[finalIndex.roundToInt().coerceIn(DELAY_STEPS.indices)]
                    dragged = null
                    if (chosen != hours) onChange(chosen)
                },
                valueRange = 0f..(DELAY_STEPS.size - 1).toFloat(),
                steps = DELAY_STEPS.size - 2,
                enabled = hours != null && !state.saving,
            )
            Text(
                when (shown) {
                    null -> "Chargement du réglage…"
                    0 -> "Les positions apparaissent sur le site dès leur envoi. Pratique pour tester : " +
                        "pensez à remettre un délai avant de partir."
                    else -> "Les positions apparaissent sur le site ${delayLabel(shown)} après leur enregistrement."
                } + " Réglage commun à vous deux.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            state.error?.let {
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }
        }
    }
}

@Composable
private fun Stat(value: String, label: String, modifier: Modifier = Modifier, highlight: Boolean = false) {
    Column(modifier) {
        Text(
            value,
            style = StatNumber,
            color = if (highlight) MaterialTheme.colorScheme.secondary else Color.Unspecified,
        )
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun InfoLine(label: String, value: String) {
    Column {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodyLarge)
    }
}

private fun relative(time: Long, now: Long): String =
    if (now - time < DateUtils.MINUTE_IN_MILLIS) {
        "à l'instant"
    } else {
        DateUtils.getRelativeTimeSpanString(time, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }

@Composable
private fun PermissionsCard(p: PermissionState, actions: HomeActions) {
    Card(
        colors = CardDefaults.cardColors(
            containerColor = MaterialTheme.colorScheme.secondaryContainer,
            contentColor = MaterialTheme.colorScheme.onSecondaryContainer,
        ),
    ) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Pour un enregistrement fiable", style = MaterialTheme.typography.titleMedium)
            if (!p.locationEnabled) {
                PermissionRow(
                    "Localisation du téléphone désactivée",
                    "Activez la localisation (GPS) dans les réglages du téléphone pour enregistrer le trajet.",
                    "Activer",
                    actions.onOpenLocationSettings,
                )
            }
            if (!p.fineLocation) {
                PermissionRow(
                    "Accès à la position précise",
                    "Indispensable pour enregistrer le trajet.",
                    "Autoriser",
                    actions.onRequestLocation,
                )
            } else if (!p.backgroundLocation) {
                PermissionRow(
                    "Position « Toujours autoriser »",
                    "Pour continuer écran éteint et redémarrer après une extinction du téléphone. " +
                        "Choisissez « Toujours autoriser » dans la page qui s'ouvre.",
                    "Ouvrir",
                    actions.onRequestBackgroundLocation,
                )
            }
            if (!p.notifications) {
                PermissionRow(
                    "Notifications",
                    "Pour voir que l'enregistrement est en cours, et être prévenus quand vos proches écrivent.",
                    "Autoriser",
                    actions.onRequestNotifications,
                )
            }
            if (!p.ignoringBatteryOptimizations) {
                PermissionRow(
                    "Pas d'économie de batterie pour Voyage",
                    "Sinon, Android peut couper l'enregistrement au bout de quelques heures " +
                        "(surtout sur Samsung et Xiaomi).",
                    "Désactiver",
                    actions.onRequestBatteryExemption,
                )
            }
            if (!p.activityRecognition) {
                PermissionRow(
                    "Activité physique (conseillé)",
                    "Le GPS se met au ralenti quand le téléphone ne bouge pas : moins de batterie, " +
                        "et plus de zigzags sur la carte quand vous êtes à l'intérieur.",
                    "Autoriser",
                    actions.onRequestActivity,
                )
            }
            TextButton(onClick = actions.onOpenAppSettings) { Text("Ouvrir les réglages de l'appli") }
        }
    }
}

@Composable
private fun PermissionRow(title: String, text: String, button: String, onClick: () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(text, style = MaterialTheme.typography.bodySmall)
        }
        Spacer(Modifier.width(12.dp))
        FilledTonalButton(onClick = onClick) { Text(button) }
    }
    Spacer(Modifier.height(2.dp))
}

/** Date de départ : les positions d'avant (les essais) ne comptent pas. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun TripStartCard(state: PublicationState, onChange: (String?) -> Unit) {
    var picking by androidx.compose.runtime.saveable.rememberSaveable { mutableStateOf(false) }
    val start = state.tripStart
    val loaded = state.hours != null
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Date de départ", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Text(
                    when {
                        !loaded -> "…"
                        start != null -> runCatching { LocalDate.parse(start).format(longDate) }.getOrDefault(start)
                        else -> "Aucune"
                    },
                    style = MaterialTheme.typography.titleMedium,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
            Text(
                if (start == null) {
                    "Les positions enregistrées avant cette date (vos essais) ne seront ni sur la carte ni " +
                        "dans les statistiques, et le compteur de jours partira de là."
                } else {
                    "Les positions d'avant cette date ne sont ni sur la carte ni dans les statistiques. " +
                        "Elles restent sur le serveur : effacer la date les fait réapparaître."
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            state.tripStartError?.let {
                Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedButton(onClick = { picking = true }, enabled = loaded && !state.saving) {
                    Text(if (start == null) "Choisir la date" else "Changer")
                }
                if (start != null) {
                    TextButton(onClick = { onChange(null) }, enabled = loaded && !state.saving) { Text("Effacer") }
                }
            }
        }
    }
    if (picking) {
        // Le sélecteur travaille en millisecondes UTC (minuit du jour choisi).
        val initial = (start?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: LocalDate.now())
            .atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli()
        val pickerState = rememberDatePickerState(initialSelectedDateMillis = initial)
        DatePickerDialog(
            onDismissRequest = { picking = false },
            confirmButton = {
                TextButton(onClick = {
                    picking = false
                    pickerState.selectedDateMillis?.let {
                        onChange(Instant.ofEpochMilli(it).atZone(ZoneOffset.UTC).toLocalDate().toString())
                    }
                }) { Text("OK") }
            },
            dismissButton = { TextButton(onClick = { picking = false }) { Text("Annuler") } },
        ) {
            DatePicker(state = pickerState)
        }
    }
}

private val longDate = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.FRENCH)
