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
import androidx.compose.material3.Badge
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
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import fr.johanbaskovec.voyage.net.CommentDto

class CommentsActions(
    val onLoad: () -> Unit,
    val onReply: (postId: Long, body: String) -> Unit,
    val onDelete: (Long) -> Unit,
    val onOpenOnSite: (postId: Long) -> Unit,
    val onDismissError: () -> Unit,
    val onBack: () -> Unit,
)

/** Derniers commentaires sur tous les posts : répondre, modérer. */
@Composable
fun CommentsScreen(
    state: CommentsState,
    myName: String?,
    actions: CommentsActions,
    modifier: Modifier = Modifier,
) {
    LaunchedEffect(Unit) { actions.onLoad() }
    var replyTo by remember { mutableStateOf<CommentDto?>(null) }
    var toDelete by remember { mutableStateOf<CommentDto?>(null) }
    // Le dialogue de réponse se ferme une fois la réponse publiée.
    LaunchedEffect(state.sent) { replyTo = null }

    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        item {
            ScreenHeader("Commentaires", actions.onBack)
            Text(
                "Les commentaires de vos proches sous vos posts, visibles par tous sur le site.",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(vertical = 12.dp),
            )
            if (state.loading) LinearProgressIndicator(Modifier.fillMaxWidth())
            if (state.error != null && replyTo == null) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(state.error, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                    TextButton(onClick = actions.onDismissError) { Text("OK") }
                }
            }
            if (!state.loading && state.error == null && state.comments.isEmpty()) {
                Text(
                    "Pas encore de commentaire.",
                    style = MaterialTheme.typography.bodyLarge,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        items(state.comments, key = { it.id }) { c ->
            CommentRow(
                c,
                isNew = c.id > state.lastSeen && !c.isAuthor,
                onReply = { replyTo = c },
                onDelete = { toDelete = c },
                onOpen = { actions.onOpenOnSite(c.postId) },
            )
        }
    }

    replyTo?.let { c ->
        ReplyDialog(
            comment = c,
            myName = myName,
            sending = state.sending,
            error = state.error,
            onSend = { actions.onReply(c.postId, it) },
            onDismiss = {
                replyTo = null
                actions.onDismissError()
            },
        )
    }

    toDelete?.let { c ->
        AlertDialog(
            onDismissRequest = { toDelete = null },
            title = { Text("Supprimer ce commentaire ?") },
            text = { Text("« ${c.body.take(140)} » de ${c.author} disparaîtra du site.") },
            confirmButton = {
                TextButton(onClick = {
                    actions.onDelete(c.id)
                    toDelete = null
                }) { Text("Supprimer") }
            },
            dismissButton = { TextButton(onClick = { toDelete = null }) { Text("Annuler") } },
        )
    }
}

@Composable
private fun CommentRow(c: CommentDto, isNew: Boolean, onReply: () -> Unit, onDelete: () -> Unit, onOpen: () -> Unit) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(start = 16.dp, top = 12.dp, end = 8.dp, bottom = 2.dp)) {
            Text(
                "Sur « ${c.postTitle.ifEmpty { "post sans titre" }} »",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.primary,
            )
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    c.author + (if (c.authorBlocked) " · compte bloqué" else "") + " · " + relativeTime(c.createdAt),
                    style = MaterialTheme.typography.titleSmall,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (isNew) Badge(Modifier.padding(start = 8.dp)) { Text("nouveau") }
            }
            SelectionContainer {
                Text(c.body, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.padding(top = 4.dp))
            }
            Row {
                TextButton(onClick = onReply) { Text("Répondre") }
                TextButton(onClick = onOpen) { Text("Voir le post") }
                TextButton(onClick = onDelete) { Text("Supprimer") }
            }
        }
    }
}

@Composable
private fun ReplyDialog(
    comment: CommentDto,
    myName: String?,
    sending: Boolean,
    error: String?,
    onSend: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var text by remember { mutableStateOf("") }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Répondre à ${comment.author}") },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    "Votre réponse est publiée sous le post, signée ${myName ?: "de votre nom"}.",
                    style = MaterialTheme.typography.bodyMedium,
                )
                OutlinedTextField(
                    value = text,
                    onValueChange = { text = it.take(2000) },
                    minLines = 3,
                    maxLines = 8,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    modifier = Modifier.fillMaxWidth(),
                )
                error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            }
        },
        confirmButton = {
            TextButton(onClick = { onSend(text) }, enabled = text.isNotBlank() && !sending) { Text("Publier") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Annuler") } },
    )
}
