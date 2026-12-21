package fr.johanbaskovec.voyage.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import coil3.network.NetworkHeaders
import coil3.network.httpHeaders
import coil3.request.CachePolicy
import coil3.request.ImageRequest
import fr.johanbaskovec.voyage.R
import fr.johanbaskovec.voyage.net.ContactDetailDto
import fr.johanbaskovec.voyage.net.ContactDto
import fr.johanbaskovec.voyage.net.ContactInDto

class ContactsActions(
    val onLoad: () -> Unit,
    val onCreate: (ContactInDto) -> Unit,
    val onOpen: (Long) -> Unit,
    val onDismissError: () -> Unit,
    val onBack: () -> Unit,
)

class ContactDetailActions(
    val onLoad: () -> Unit,
    val onUpdate: (ContactInDto, onSaved: () -> Unit) -> Unit,
    val onDelete: () -> Unit,
    val onSetShared: (Boolean) -> Unit,
    val onRegenerateLink: () -> Unit,
    val onPickPhoto: () -> Unit,
    val onDeletePhoto: () -> Unit,
    val onOpenThread: (visitorId: Long) -> Unit,
    val onOpenPost: (postId: Long) -> Unit,
    val onReplyComment: (postId: Long, body: String) -> Unit,
    val onDeleteComment: (commentId: Long) -> Unit,
    val onCall: (phone: String) -> Unit,
    val onEmail: (email: String) -> Unit,
    val onDismissError: () -> Unit,
    val onBack: () -> Unit,
)

/** Liste privée des fiches contacts. */
@Composable
fun ContactsScreen(
    state: ContactsState,
    actions: ContactsActions,
    modifier: Modifier = Modifier,
) {
    LaunchedEffect(Unit) { actions.onLoad() }
    var creating by rememberSaveable { mutableStateOf(false) }

    Box(modifier.fillMaxSize()) {
        LazyColumn(
            contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 24.dp, bottom = 100.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            item {
                ScreenHeader("Contacts", actions.onBack)
                Text(
                    "Vos fiches contacts privées (jamais publiées sur le site) avec un lien d'invitation dédié.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(vertical = 12.dp),
                )
                if (state.loading || state.busy) {
                    LinearProgressIndicator(Modifier.fillMaxWidth().padding(bottom = 8.dp))
                }
                state.error?.let {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(it, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                        TextButton(onClick = actions.onLoad) { Text("Réessayer") }
                        TextButton(onClick = actions.onDismissError) { Text("OK") }
                    }
                }
                if (!state.loading && state.error == null && state.contacts.isEmpty()) {
                    Text(
                        "Aucun contact pour l'instant. Ajoutez une première personne pour générer son lien d'invitation.",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 12.dp),
                    )
                }
            }
            items(state.contacts, key = { it.id }) { contact ->
                ContactRow(
                    contact = contact,
                    serverUrl = state.serverUrl,
                    authToken = state.authToken,
                    onClick = { actions.onOpen(contact.id) },
                )
            }
        }
        ExtendedFloatingActionButton(
            onClick = { creating = true },
            icon = { Icon(painterResource(R.drawable.ic_add), contentDescription = null) },
            text = { Text("Ajouter") },
            modifier = Modifier.align(Alignment.BottomEnd).padding(20.dp),
        )
    }

    if (creating) {
        ContactFormDialog(
            title = "Nouveau contact",
            confirmLabel = "Créer la fiche",
            initial = null,
            busy = state.busy,
            onDismiss = { creating = false },
            onSave = { data ->
                creating = false
                actions.onCreate(data)
            },
        )
    }
}

@Composable
private fun ContactRow(
    contact: ContactDto,
    serverUrl: String,
    authToken: String?,
    onClick: () -> Unit,
) {
    val status = inviteStatusVisual(contact.inviteStatus)
    val subtitle = listOfNotNull(
        contact.phone.takeIf { it.isNotBlank() },
        contact.email.takeIf { it.isNotBlank() },
        contact.visitorUsername?.let { "@$it" },
    ).joinToString(" · ")

    Card(
        onClick = onClick,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(
            Modifier.padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            ContactAvatar(
                name = contact.name,
                photoUrl = contact.photoUrl,
                serverUrl = serverUrl,
                authToken = authToken,
                size = 48.dp,
            )
            Column(Modifier.weight(1f)) {
                Text(
                    contact.name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (subtitle.isNotBlank()) {
                    Text(
                        subtitle,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    status.label + if (contact.accountDeleted) " (compte supprimé)" else "",
                    style = MaterialTheme.typography.labelSmall,
                    color = status.color,
                )
            }
            if (contact.unreadMessages > 0) {
                Badge(containerColor = MaterialTheme.colorScheme.tertiary) {
                    Text("${contact.unreadMessages}")
                }
            }
            Icon(
                painterResource(status.iconRes),
                contentDescription = status.label,
                tint = status.color,
                modifier = Modifier.size(22.dp),
            )
        }
    }
}

/** Fiche détaillée d'un contact : infos, photo privée, lien d'invitation, commentaires et conversation. */
@Composable
fun ContactDetailScreen(
    state: ContactDetailState,
    myName: String?,
    actions: ContactDetailActions,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var editing by rememberSaveable(state.contactId) { mutableStateOf(false) }
    var confirmDelete by rememberSaveable(state.contactId) { mutableStateOf(false) }
    var replyToId by rememberSaveable(state.contactId) { mutableStateOf<Long?>(null) }
    var toDeleteCommentId by rememberSaveable(state.contactId) { mutableStateOf<Long?>(null) }
    var lastClosedSent by remember(state.contactId) { mutableIntStateOf(state.replySent) }
    val contact = state.contact

    LaunchedEffect(state.replySent) {
        if (state.replySent > lastClosedSent) {
            replyToId = null
            lastClosedSent = state.replySent
        } else if (state.replySent < lastClosedSent) {
            lastClosedSent = state.replySent
        }
    }

    val replyTo = replyToId?.let { id -> contact?.comments?.find { it.id == id } }
    val toDeleteComment = toDeleteCommentId?.let { id -> contact?.comments?.find { it.id == id } }

    LazyColumn(
        modifier.fillMaxSize(),
        contentPadding = PaddingValues(horizontal = 20.dp, vertical = 24.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item {
            ScreenHeader(contact?.name ?: "Contact", actions.onBack)
            if (state.loading || state.busy) {
                LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 8.dp))
            }
            if (state.error != null && replyTo == null) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.padding(top = 8.dp)) {
                    Text(state.error, color = MaterialTheme.colorScheme.error, modifier = Modifier.weight(1f))
                    if (contact == null) TextButton(onClick = actions.onLoad) { Text("Réessayer") }
                    TextButton(onClick = actions.onDismissError) { Text("OK") }
                }
            }
        }

        if (contact != null) {
            item {
                ContactIdentityCard(
                    contact = contact,
                    serverUrl = state.serverUrl,
                    authToken = state.authToken,
                    busy = state.busy,
                    onPickPhoto = actions.onPickPhoto,
                    onDeletePhoto = actions.onDeletePhoto,
                    onEdit = { editing = true },
                    onDelete = { confirmDelete = true },
                    onCall = actions.onCall,
                    onEmail = actions.onEmail,
                )
            }

            item {
                InvitationCard(
                    contact = contact,
                    busy = state.busy,
                    context = context,
                    onSetShared = actions.onSetShared,
                    onRegenerateLink = actions.onRegenerateLink,
                    onOpenThread = { uid -> actions.onOpenThread(uid) },
                )
            }

            if (contact.userId != null) {
                item {
                    Text(
                        if (contact.comments.isEmpty()) "Commentaires postés"
                        else "Commentaires postés (${contact.comments.size})",
                        style = MaterialTheme.typography.titleMedium,
                        modifier = Modifier.padding(top = 4.dp),
                    )
                    if (contact.comments.isEmpty()) {
                        Text(
                            "Cette personne n'a pas encore posté de commentaire.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                }
                items(contact.comments, key = { "c${it.id}" }) { c ->
                    CommentRow(
                        c = c,
                        isNew = false,
                        busy = state.deletingComment != null,
                        onReply = { replyToId = c.id },
                        onDelete = { toDeleteCommentId = c.id },
                        onOpen = { actions.onOpenPost(c.postId) },
                    )
                }
            }
        }
    }

    if (editing && contact != null) {
        ContactFormDialog(
            title = "Modifier le contact",
            confirmLabel = "Enregistrer",
            initial = contact,
            busy = state.busy,
            onDismiss = { editing = false },
            onSave = { data ->
                actions.onUpdate(data) { editing = false }
            },
        )
    }

    if (confirmDelete && contact != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Supprimer ${contact.name} ?") },
            text = {
                Text(
                    buildString {
                        append("La fiche contact et sa photo seront supprimées.")
                        if (contact.userId == null) {
                            append(" Le lien d'invitation associé sera annulé.")
                        } else {
                            append(" Le compte invité déjà créé sur le site sera conservé.")
                        }
                    },
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    actions.onDelete()
                }) { Text("Supprimer") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Annuler") } },
        )
    }

    replyTo?.let { c ->
        ReplyDialog(
            comment = c,
            myName = myName,
            sending = state.sendingReply,
            error = state.error,
            onSend = { actions.onReplyComment(c.postId, it) },
            onDismiss = {
                replyToId = null
                actions.onDismissError()
            },
        )
    }

    toDeleteComment?.let { c ->
        AlertDialog(
            onDismissRequest = { toDeleteCommentId = null },
            title = { Text("Supprimer ce commentaire ?") },
            text = { Text("« ${c.body.take(140)} » disparaîtra du site.") },
            confirmButton = {
                TextButton(onClick = {
                    actions.onDeleteComment(c.id)
                    toDeleteCommentId = null
                }) { Text("Supprimer") }
            },
            dismissButton = { TextButton(onClick = { toDeleteCommentId = null }) { Text("Annuler") } },
        )
    }
}

@Composable
private fun ContactIdentityCard(
    contact: ContactDetailDto,
    serverUrl: String,
    authToken: String?,
    busy: Boolean,
    onPickPhoto: () -> Unit,
    onDeletePhoto: () -> Unit,
    onEdit: () -> Unit,
    onDelete: () -> Unit,
    onCall: (String) -> Unit,
    onEmail: (String) -> Unit,
) {
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                Box(Modifier.clickable(enabled = !busy, onClick = onPickPhoto)) {
                    ContactAvatar(
                        name = contact.name,
                        photoUrl = contact.photoUrl,
                        serverUrl = serverUrl,
                        authToken = authToken,
                        size = 76.dp,
                    )
                }
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(contact.name, style = MaterialTheme.typography.titleLarge)
                    Text(
                        "Fiche privée (non visible sur le site)",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                        TextButton(onClick = onPickPhoto, enabled = !busy, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp)) {
                            Icon(painterResource(R.drawable.ic_photo), contentDescription = null, modifier = Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text(if (contact.hasPhoto) "Changer" else "Photo")
                        }
                        if (contact.hasPhoto) {
                            TextButton(onClick = onDeletePhoto, enabled = !busy, contentPadding = PaddingValues(horizontal = 8.dp, vertical = 2.dp)) {
                                Text("Retirer")
                            }
                        }
                    }
                }
            }

            if (contact.phone.isNotBlank() || contact.email.isNotBlank() || contact.address.isNotBlank() || contact.description.isNotBlank()) {
                HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
                if (contact.description.isNotBlank()) {
                    InfoField(label = "Description", value = contact.description, onClick = null)
                }
                if (contact.phone.isNotBlank()) {
                    InfoField(
                        label = "Téléphone",
                        value = contact.phone,
                        onClick = { onCall(contact.phone) },
                    )
                }
                if (contact.email.isNotBlank()) {
                    InfoField(
                        label = "E-mail",
                        value = contact.email,
                        onClick = { onEmail(contact.email) },
                    )
                }
                if (contact.address.isNotBlank()) {
                    InfoField(label = "Adresse", value = contact.address, onClick = null)
                }
            }

            HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                TextButton(onClick = onEdit, enabled = !busy) {
                    Icon(painterResource(R.drawable.ic_edit), contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Modifier")
                }
                TextButton(onClick = onDelete, enabled = !busy) {
                    Icon(painterResource(R.drawable.ic_delete), contentDescription = null, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Text("Supprimer", color = MaterialTheme.colorScheme.error)
                }
            }
        }
    }
}

@Composable
private fun InfoField(label: String, value: String, onClick: (() -> Unit)?) {
    Column(
        Modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clickable(onClick = onClick) else Modifier),
    ) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        SelectionContainer {
            Text(
                value,
                style = MaterialTheme.typography.bodyLarge,
                color = if (onClick != null) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
            )
        }
    }
}

@Composable
private fun InvitationCard(
    contact: ContactDetailDto,
    busy: Boolean,
    context: Context,
    onSetShared: (Boolean) -> Unit,
    onRegenerateLink: () -> Unit,
    onOpenThread: (Long) -> Unit,
) {
    val status = inviteStatusVisual(contact.inviteStatus)
    val isShared = contact.sharedAt != null

    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Invitation", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                Icon(
                    painterResource(status.iconRes),
                    contentDescription = status.label,
                    tint = status.color,
                    modifier = Modifier.size(20.dp),
                )
                Text(
                    status.label,
                    style = MaterialTheme.typography.labelMedium,
                    color = status.color,
                    fontWeight = FontWeight.SemiBold,
                )
            }

            if (contact.userId != null) {
                val visitorLabel = buildString {
                    append(contact.visitorDisplayName ?: contact.name)
                    contact.visitorUsername?.let { append(" (@$it)") }
                    if (contact.visitorBlocked) append(" · compte bloqué")
                }
                Text(
                    visitorLabel,
                    style = MaterialTheme.typography.bodyMedium,
                    color = if (contact.visitorBlocked) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface,
                )
                StatusTimeline(contact)
                Button(
                    onClick = { onOpenThread(contact.userId) },
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Icon(painterResource(R.drawable.ic_chat), contentDescription = null, modifier = Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text("Ouvrir la conversation")
                    if (contact.unreadMessages > 0) {
                        Spacer(Modifier.width(8.dp))
                        Badge(containerColor = MaterialTheme.colorScheme.tertiary) {
                            Text("${contact.unreadMessages}")
                        }
                    }
                }
            } else if (contact.inviteUrl != null) {
                SelectionContainer(
                    Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(10.dp))
                        .background(MaterialTheme.colorScheme.surface)
                        .padding(12.dp),
                ) {
                    Text(contact.inviteUrl, style = MaterialTheme.typography.bodySmall)
                }

                Row(
                    Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FilledTonalButton(
                        onClick = {
                            shareText(
                                context,
                                "Invitation pour ${contact.name}",
                                "Suis notre voyage et écris-nous ! Crée ton compte ici (lien personnel, valable 30 jours) :\n${contact.inviteUrl}",
                            )
                            onSetShared(true)
                        },
                        enabled = !busy,
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(painterResource(R.drawable.ic_share), contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Partager", maxLines = 1)
                    }
                    OutlinedButton(
                        onClick = {
                            copyText(context, "Invitation pour ${contact.name}", contact.inviteUrl)
                            onSetShared(true)
                        },
                        enabled = !busy,
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(painterResource(R.drawable.ic_copy), contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Copier", maxLines = 1)
                    }
                }

                // Case « Partagé » (cochée automatiquement lors du partage/copie) et icône de statut côte à côte.
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(
                        Modifier
                            .clip(RoundedCornerShape(8.dp))
                            .clickable { onSetShared(!isShared) }
                            .padding(end = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Checkbox(
                            checked = isShared,
                            onCheckedChange = { onSetShared(it) },
                            modifier = Modifier.semantics {
                                contentDescription = "Lien partagé"
                            },
                        )
                        Text("Partagé", style = MaterialTheme.typography.bodyMedium)
                    }
                    Spacer(Modifier.weight(1f))
                    Icon(
                        painterResource(status.iconRes),
                        contentDescription = status.label,
                        tint = status.color,
                        modifier = Modifier.size(22.dp),
                    )
                    Text(
                        status.label,
                        style = MaterialTheme.typography.labelMedium,
                        color = status.color,
                    )
                }

                StatusTimeline(contact)
            } else {
                Text(
                    when {
                        contact.accountDeleted -> "Le compte créé avec ce lien a été supprimé."
                        contact.inviteStatus == "expired" -> "Ce lien d'invitation a expiré."
                        contact.inviteStatus == "revoked" -> "Ce lien d'invitation a été annulé."
                        else -> "Aucun lien d'invitation actif."
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedButton(onClick = onRegenerateLink, enabled = !busy) {
                    Text("Créer un nouveau lien")
                }
            }
        }
    }
}

@Composable
private fun StatusTimeline(contact: ContactDetailDto) {
    val parts = buildList {
        contact.sharedAt?.let { add("Partagé ${relativeTime(it)}") }
        contact.clickedAt?.let { add("Ouvert ${relativeTime(it)}") }
        contact.usedAt?.let { add("Compte créé ${relativeTime(it)}") }
        if (contact.userId == null && contact.usedAt == null) {
            contact.inviteExpiresAt?.let { add("Expire ${relativeTime(it)}") }
        }
    }
    if (parts.isNotEmpty()) {
        Text(
            parts.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

private data class StatusVisual(val iconRes: Int, val label: String, val color: Color)

@Composable
private fun inviteStatusVisual(status: String): StatusVisual = when (status) {
    "joined" -> StatusVisual(R.drawable.ic_check_circle, "Compte créé", MaterialTheme.colorScheme.primary)
    "clicked" -> StatusVisual(R.drawable.ic_visibility, "Lien ouvert", MaterialTheme.colorScheme.secondary)
    "shared" -> StatusVisual(R.drawable.ic_send, "Partagé", MaterialTheme.colorScheme.tertiary)
    "expired" -> StatusVisual(R.drawable.ic_link, "Lien expiré", MaterialTheme.colorScheme.error)
    "revoked" -> StatusVisual(R.drawable.ic_link, "Lien annulé", MaterialTheme.colorScheme.error)
    else -> StatusVisual(R.drawable.ic_link, "Non partagé", MaterialTheme.colorScheme.onSurfaceVariant)
}

/** Avatar privé chargé avec le jeton d'auteur (jamais mis en cache disque public). */
@Composable
private fun ContactAvatar(
    name: String,
    photoUrl: String?,
    serverUrl: String,
    authToken: String?,
    size: Dp,
) {
    val context = LocalContext.current
    val initials = remember(name) {
        name.trim()
            .split(Regex("\\s+"))
            .filter { it.isNotEmpty() }
            .take(2)
            .joinToString("") { it.first().uppercase() }
            .ifEmpty { "?" }
    }
    Box(
        Modifier
            .size(size)
            .clip(CircleShape)
            .background(MaterialTheme.colorScheme.primaryContainer),
        contentAlignment = Alignment.Center,
    ) {
        Text(
            initials,
            style = if (size >= 64.dp) MaterialTheme.typography.headlineSmall else MaterialTheme.typography.titleMedium,
            color = MaterialTheme.colorScheme.onPrimaryContainer,
        )
        if (photoUrl != null && serverUrl.isNotBlank() && !authToken.isNullOrBlank()) {
            val fullUrl = serverUrl.trimEnd('/') + photoUrl
            val request = remember(fullUrl, authToken) {
                ImageRequest.Builder(context)
                    .data(fullUrl)
                    .httpHeaders(NetworkHeaders.Builder().set("Authorization", "Bearer $authToken").build())
                    .diskCachePolicy(CachePolicy.DISABLED)
                    .memoryCacheKey(fullUrl)
                    .build()
            }
            AsyncImage(
                model = request,
                contentDescription = "Photo de $name",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        }
    }
}

@Composable
private fun ContactFormDialog(
    title: String,
    confirmLabel: String,
    initial: ContactDetailDto?,
    busy: Boolean,
    onDismiss: () -> Unit,
    onSave: (ContactInDto) -> Unit,
) {
    var name by rememberSaveable { mutableStateOf(initial?.name ?: "") }
    var phone by rememberSaveable { mutableStateOf(initial?.phone ?: "") }
    var email by rememberSaveable { mutableStateOf(initial?.email ?: "") }
    var address by rememberSaveable { mutableStateOf(initial?.address ?: "") }
    var description by rememberSaveable { mutableStateOf(initial?.description ?: "") }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it.take(80) },
                    label = { Text("Nom *") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Words),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = description,
                    onValueChange = { description = it.take(2000) },
                    label = { Text("Description") },
                    minLines = 2,
                    maxLines = 5,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = phone,
                    onValueChange = { phone = it.take(40) },
                    label = { Text("Téléphone") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Phone),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = email,
                    onValueChange = { email = it.take(120) },
                    label = { Text("E-mail") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Email),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = address,
                    onValueChange = { address = it.take(300) },
                    label = { Text("Adresse") },
                    minLines = 2,
                    maxLines = 4,
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    modifier = Modifier.fillMaxWidth(),
                )
                Text(
                    "Seul le nom est obligatoire. Cette fiche reste privée.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onSave(
                        ContactInDto(
                            name = name.trim(),
                            phone = phone.trim(),
                            email = email.trim(),
                            address = address.trim(),
                            description = description.trim(),
                        ),
                    )
                },
                enabled = name.isNotBlank() && !busy,
            ) { Text(confirmLabel) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Annuler") }
        },
    )
}
