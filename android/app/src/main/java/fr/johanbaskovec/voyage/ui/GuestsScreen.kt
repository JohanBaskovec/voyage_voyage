package fr.johanbaskovec.voyage.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import fr.johanbaskovec.voyage.net.InvitationDto
import fr.johanbaskovec.voyage.net.VisitorDto

class GuestsActions(
    val onLoad: () -> Unit,
    val onInvite: (note: String) -> Unit,
    val onRevokeInvitation: (Long) -> Unit,
    val onPasswordLink: (VisitorDto) -> Unit,
    val onSetBlocked: (Long, Boolean) -> Unit,
    val onDismissLink: () -> Unit,
    val onBack: () -> Unit,
)

/** Invitations et comptes de vos proches. */
@Composable
fun GuestsScreen(state: GuestsState, actions: GuestsActions, modifier: Modifier = Modifier) {
    LaunchedEffect(Unit) { actions.onLoad() }
    var inviting by rememberSaveable { mutableStateOf(false) }
    var toRevokeId by rememberSaveable { mutableStateOf<Long?>(null) }
    var toBlockId by rememberSaveable { mutableStateOf<Long?>(null) }
    val pending = state.invitations.filter { it.status == "pending" }
    val toRevoke = toRevokeId?.let { id -> pending.find { it.id == id } }
    val toBlock = toBlockId?.let { id -> state.visitors.find { it.id == id } }

    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            ScreenHeader("Nos proches", actions.onBack)
            Text(
                "Le site est public, mais seuls vos invités peuvent commenter et vous écrire. " +
                    "Chaque invitation est un lien à usage unique, à envoyer par SMS ou messagerie.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(vertical = 12.dp),
            )
            Button(
                onClick = { inviting = true },
                enabled = !state.busy,
                modifier = Modifier.fillMaxWidth(),
            ) { Text("Inviter quelqu'un") }
            if (state.loading || state.busy) LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 12.dp))
            state.error?.let {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
                    Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                    TextButton(onClick = actions.onLoad) { Text("Réessayer") }
                }
            }
        }

        if (pending.isNotEmpty()) {
            item { SectionTitle("Invitations en attente") }
            items(pending, key = { "i${it.id}" }) { inv ->
                InvitationRow(inv, busy = state.busy, onRevoke = { toRevokeId = inv.id })
            }
        }

        item { SectionTitle(if (state.visitors.isEmpty()) "Aucun compte pour l'instant" else "Comptes (${state.visitors.size})") }
        items(state.visitors, key = { "v${it.id}" }) { v ->
            VisitorRow(
                v,
                busy = state.busy,
                onPasswordLink = { actions.onPasswordLink(v) },
                onBlock = { if (v.disabledAt == null) toBlockId = v.id else actions.onSetBlocked(v.id, false) },
            )
        }
    }

    if (inviting) InviteDialog(onDismiss = { inviting = false }, onCreate = {
        inviting = false
        actions.onInvite(it)
    })

    state.link?.let { link -> LinkDialog(link, onDismiss = actions.onDismissLink) }

    toRevoke?.let { inv ->
        AlertDialog(
            onDismissRequest = { toRevokeId = null },
            title = { Text("Annuler cette invitation ?") },
            text = { Text("Le lien ne fonctionnera plus. Vous pourrez en créer un autre.") },
            confirmButton = {
                TextButton(onClick = {
                    actions.onRevokeInvitation(inv.id)
                    toRevokeId = null
                }) { Text("Annuler l'invitation") }
            },
            dismissButton = { TextButton(onClick = { toRevokeId = null }) { Text("Garder") } },
        )
    }

    toBlock?.let { v ->
        AlertDialog(
            onDismissRequest = { toBlockId = null },
            title = { Text("Bloquer ${v.displayName} ?") },
            text = {
                Text(
                    "Son compte est déconnecté partout, ne peut plus se connecter, et ses commentaires " +
                        "disparaissent du site. Rien n'est supprimé : vous pourrez le débloquer.",
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    actions.onSetBlocked(v.id, true)
                    toBlockId = null
                }) { Text("Bloquer") }
            },
            dismissButton = { TextButton(onClick = { toBlockId = null }) { Text("Annuler") } },
        )
    }
}

@Composable
private fun SectionTitle(text: String) {
    Text(text, style = MaterialTheme.typography.titleMedium, modifier = Modifier.padding(top = 16.dp))
}

@Composable
private fun InvitationRow(inv: InvitationDto, busy: Boolean, onRevoke: () -> Unit) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Row(Modifier.padding(start = 16.dp, top = 12.dp, bottom = 12.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Text(inv.note.ifEmpty { "Invitation sans nom" }, style = MaterialTheme.typography.titleSmall)
                Text(
                    "Créée par ${inv.createdBy} ${relativeTime(inv.createdAt)} · expire ${relativeTime(inv.expiresAt)}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            TextButton(onClick = onRevoke, enabled = !busy) { Text("Annuler") }
        }
    }
}

@Composable
private fun VisitorRow(v: VisitorDto, busy: Boolean, onPasswordLink: () -> Unit, onBlock: () -> Unit) {
    val blocked = v.disabledAt != null
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(start = 16.dp, top = 12.dp, end = 8.dp, bottom = 4.dp)) {
            Text(
                v.displayName + if (blocked) " · compte bloqué" else "",
                style = MaterialTheme.typography.titleSmall,
                color = if (blocked) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
            )
            val invited = v.invitedAs?.takeIf { it != v.displayName }?.let { " · invitation « $it »" } ?: ""
            Text(
                "Identifiant ${v.username}$invited",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Text(
                listOfNotNull(
                    plural(v.commentCount, "commentaire"),
                    plural(v.messageCount, "message"),
                    v.lastSeenAt?.let { "vu ${relativeTime(it)}" },
                ).joinToString(" · "),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Row {
                if (!blocked) TextButton(onClick = onPasswordLink, enabled = !busy) { Text("Lien mot de passe") }
                TextButton(onClick = onBlock, enabled = !busy) { Text(if (blocked) "Débloquer" else "Bloquer") }
            }
        }
    }
}

private fun plural(n: Int, word: String) = "$n $word" + if (n > 1) "s" else ""

@Composable
private fun InviteDialog(onDismiss: () -> Unit, onCreate: (String) -> Unit) {
    var note by rememberSaveable { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Inviter quelqu'un") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text("Pour qui ? Juste pour vous y retrouver, la personne choisira son nom elle-même.")
                OutlinedTextField(
                    value = note,
                    onValueChange = { note = it.take(80) },
                    label = { Text("Par exemple : Mamie") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onCreate(note) }) { Text("Créer le lien") } },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Annuler") } },
    )
}

@Composable
private fun LinkDialog(link: ShareLink, onDismiss: () -> Unit) {
    val context = LocalContext.current
    AlertDialog(
        onDismissRequest = {},
        title = { Text(link.title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                SelectionContainer {
                    Text(link.url, style = MaterialTheme.typography.bodySmall)
                }
                Text(
                    "Envoyez-le maintenant : pour votre sécurité, le serveur ne le garde pas " +
                        "et il ne sera plus affiché. Il ne sert qu'une fois.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {
            TextButton(onClick = { shareText(context, link.title, link.message + "\n" + link.url) }) { Text("Partager") }
        },
        dismissButton = {
            Row {
                TextButton(onClick = { copyText(context, link.title, link.url) }) { Text("Copier") }
                TextButton(onClick = onDismiss) { Text("Fermer") }
            }
        },
    )
}
