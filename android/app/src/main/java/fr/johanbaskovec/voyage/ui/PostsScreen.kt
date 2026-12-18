package fr.johanbaskovec.voyage.ui

import android.content.Context
import android.text.format.DateUtils
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExtendedFloatingActionButton
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import fr.johanbaskovec.voyage.R
import fr.johanbaskovec.voyage.data.PostPhotoEntity
import fr.johanbaskovec.voyage.data.PostWithPhotos
import java.io.File

/** Image d'une photo : la copie sur le téléphone si elle existe, sinon celle du serveur. */
fun photoModel(photo: PostPhotoEntity, serverUrl: String, thumb: Boolean): Any? =
    photo.localPath?.let(::File)?.takeIf { it.isFile }
        ?: (if (thumb) photo.thumbUrl else photo.url)?.let { serverUrl + it }

@Composable
fun PostsScreen(
    state: PostsState,
    onOpen: (String) -> Unit,
    onNew: () -> Unit,
    onRetry: () -> Unit,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val now = System.currentTimeMillis()
    Box(modifier.fillMaxSize()) {
        LazyColumn(
            contentPadding = PaddingValues(start = 20.dp, end = 20.dp, top = 24.dp, bottom = 100.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            item {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text("Nos posts", style = MaterialTheme.typography.headlineMedium, modifier = Modifier.weight(1f))
                    TextButton(onClick = onBack) { Text("Retour") }
                }
                if (state.pending > 0) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            "${state.pending} en attente d'envoi : ils partiront dès qu'il y aura du réseau.",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.secondary,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(onClick = onRetry) { Text("Envoyer") }
                    }
                }
            }
            if (state.posts.isEmpty()) {
                item {
                    Text(
                        "Aucun post pour l'instant. Un premier souvenir à raconter ?",
                        style = MaterialTheme.typography.bodyLarge,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 24.dp),
                    )
                }
            }
            items(state.posts, key = { it.post.clientId }) { item ->
                PostRow(item, state.serverUrl, now, onClick = { onOpen(item.post.clientId) })
            }
        }
        ExtendedFloatingActionButton(
            onClick = onNew,
            icon = { Icon(painterResource(R.drawable.ic_add), contentDescription = null) },
            text = { Text("Écrire") },
            modifier = Modifier.align(Alignment.BottomEnd).padding(20.dp),
        )
    }
}

@Composable
private fun PostRow(item: PostWithPhotos, serverUrl: String, now: Long, onClick: () -> Unit) {
    val p = item.post
    val cover = item.photos.firstOrNull()
    Card(
        onClick = onClick,
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Row(Modifier.padding(12.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
            Box(
                Modifier
                    .size(76.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(MaterialTheme.colorScheme.surfaceVariant),
                contentAlignment = Alignment.Center,
            ) {
                if (cover != null) {
                    AsyncImage(
                        model = photoModel(cover, serverUrl, thumb = true),
                        contentDescription = null,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize(),
                    )
                    if (item.photos.any { it.isVideo }) {
                        VideoBadge(null, Modifier.align(Alignment.BottomEnd).padding(4.dp))
                    }
                } else {
                    Text("✎", style = MaterialTheme.typography.headlineMedium, color = MaterialTheme.colorScheme.secondary)
                }
            }
            Column(Modifier.weight(1f)) {
                Text(
                    p.title.ifBlank { p.body.lineSequence().firstOrNull { it.isNotBlank() }?.trimStart('#', ' ') ?: "Photos" },
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    buildString {
                        append(DateUtils.formatDateTime(LocalContext.current, p.happenedAt, DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH))
                        p.authorName?.let { append(" · ").append(it) }
                        val videos = item.photos.count { it.isVideo }
                        val photos = item.photos.size - videos
                        if (photos > 1 || (photos == 1 && videos > 0)) append(" · $photos photo${if (photos > 1) "s" else ""}")
                        if (videos > 0) append(" · $videos vidéo${if (videos > 1) "s" else ""}")
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Status(p.dirty, p.syncError, p.publicAt, now, LocalContext.current)
            }
        }
    }
}

@Composable
private fun Status(dirty: Boolean, error: String?, publicAt: Long?, now: Long, context: Context) {
    val (text, color) = when {
        error != null -> "Refusé par le serveur : $error" to MaterialTheme.colorScheme.error
        dirty -> "En attente d'envoi" to MaterialTheme.colorScheme.secondary
        publicAt == null || publicAt <= now -> "Publié sur le site" to MaterialTheme.colorScheme.primary
        else -> "Public ${relativeFuture(context, publicAt, now)}" to Color.Unspecified
    }
    Text(text, style = MaterialTheme.typography.labelMedium, color = color, modifier = Modifier.padding(top = 4.dp))
}

/** « dans 31 h » ou « le 18 déc. à 14:00 ». */
fun relativeFuture(context: Context, time: Long, now: Long): String {
    val hours = (time - now + 3_599_999) / 3_600_000
    return if (hours <= 48) {
        "dans $hours h"
    } else {
        "le " + DateUtils.formatDateTime(
            context,
            time,
            DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_MONTH or DateUtils.FORMAT_SHOW_TIME,
        )
    }
}
