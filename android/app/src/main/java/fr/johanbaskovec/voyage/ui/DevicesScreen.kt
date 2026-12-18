package fr.johanbaskovec.voyage.ui

import android.text.format.DateUtils
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import fr.johanbaskovec.voyage.net.DeviceDto

/** Liste des appareils connectés au compte, pour en déconnecter un (téléphone perdu...). */
@Composable
fun DevicesScreen(
    state: DevicesState,
    onLoad: () -> Unit,
    onRevoke: (Long) -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    LaunchedEffect(Unit) { onLoad() }
    var toRevokeId by rememberSaveable { mutableStateOf<Long?>(null) }
    val toRevoke = toRevokeId?.let { id -> state.devices.find { it.id == id } }

    Column(modifier.fillMaxSize().padding(horizontal = 20.dp, vertical = 24.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Appareils", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = onBack) { Text("Retour") }
        }
        Text(
            "Si un téléphone est perdu ou volé, déconnectez-le ici : il n'aura plus accès à rien.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(vertical = 12.dp),
        )
        if (state.loading || state.revoking != null) LinearProgressIndicator(Modifier.fillMaxWidth())
        state.error?.let {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                TextButton(onClick = onLoad) { Text("Réessayer") }
            }
        }

        LazyColumn(verticalArrangement = Arrangement.spacedBy(10.dp)) {
            items(state.devices, key = { it.id }) { d ->
                DeviceRow(d, busy = state.revoking != null, onRevoke = { toRevokeId = d.id })
            }
        }
    }

    toRevoke?.let { d ->
        AlertDialog(
            onDismissRequest = { toRevokeId = null },
            title = { Text("Déconnecter « ${d.name} » ?") },
            text = {
                Text(
                    if (d.current) {
                        "C'est ce téléphone : il faudra vous reconnecter."
                    } else {
                        "Cet appareil devra se reconnecter avec le mot de passe."
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    onRevoke(d.id)
                    toRevokeId = null
                }) { Text("Déconnecter") }
            },
            dismissButton = { TextButton(onClick = { toRevokeId = null }) { Text("Annuler") } },
        )
    }
}

@Composable
private fun DeviceRow(d: DeviceDto, busy: Boolean, onRevoke: () -> Unit) {
    val revoked = d.revokedAt != null
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Row(Modifier.padding(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(
                    d.name + if (d.current) " (ce téléphone)" else "",
                    style = MaterialTheme.typography.titleSmall,
                    color = if (revoked) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.onSurface,
                )
                Text(
                    when {
                        revoked -> "Déconnecté"
                        d.lastUsedAt != null -> "Utilisé " + DateUtils.getRelativeTimeSpanString(d.lastUsedAt)
                        else -> "Jamais utilisé"
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            if (!revoked) TextButton(onClick = onRevoke, enabled = !busy) { Text("Déconnecter") }
        }
    }
}
