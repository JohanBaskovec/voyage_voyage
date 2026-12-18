package fr.johanbaskovec.voyage.ui

import android.text.format.DateUtils
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableDoubleStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import fr.johanbaskovec.voyage.R
import java.io.File
import java.time.Instant
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.util.Locale

/** Actions de l'éditeur (voir [PostsViewModel]). */
class EditorActions(
    val onTitle: (String) -> Unit,
    val onBody: (TextFieldValue) -> Unit,
    val onPublishNow: (Boolean) -> Unit,
    val onDate: (Long) -> Unit,
    val onPlace: (Double, Double) -> Unit,
    val onPickPhotos: () -> Unit,
    val onCaption: (String, String) -> Unit,
    val onRemovePhoto: (String) -> Unit,
    val onPhotoFirst: (String) -> Unit,
    val onSave: () -> Unit,
    val onDelete: () -> Unit,
    val onDismissError: () -> Unit,
    val onClose: () -> Unit,
)

@Composable
fun PostEditorScreen(
    state: EditorState,
    serverUrl: String,
    delayHours: Int?,
    actions: EditorActions,
    modifier: Modifier = Modifier,
) {
    var pickingPlace by rememberSaveable { mutableStateOf(false) }
    var confirmLeave by rememberSaveable { mutableStateOf(false) }
    var confirmDelete by rememberSaveable { mutableStateOf(false) }
    var editingPhoto by rememberSaveable { mutableStateOf<String?>(null) }
    var pickingDate by rememberSaveable { mutableStateOf(false) }

    LaunchedEffect(state.saved) { if (state.saved) actions.onClose() }

    val hasUnsavedWork = state.changed || state.importing > 0
    BackHandler(enabled = !pickingPlace) {
        if (state.saving) return@BackHandler
        if (hasUnsavedWork) confirmLeave = true else actions.onClose()
    }

    if (pickingPlace) {
        PlacePicker(
            lat = state.lat ?: 46.6,
            lon = state.lon ?: 2.4,
            zoom = if (state.hasPlace) 15.0 else 5.0,
            onDone = { lat, lon ->
                actions.onPlace(lat, lon)
                pickingPlace = false
            },
            onCancel = { pickingPlace = false },
            modifier = modifier,
        )
        return
    }

    Column(
        modifier
            .fillMaxSize()
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(bottom = 32.dp),
    ) {
        Row(
            Modifier.padding(start = 4.dp, end = 12.dp, top = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            IconButton(
                onClick = { if (hasUnsavedWork) confirmLeave = true else actions.onClose() },
                enabled = !state.saving,
            ) {
                Icon(painterResource(R.drawable.ic_back), contentDescription = "Retour")
            }
            Text(
                if (state.isNew) "Nouveau post" else "Modifier le post",
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
            )
            if (!state.isNew) {
                IconButton(onClick = { confirmDelete = true }, enabled = !state.saving) {
                    Icon(painterResource(R.drawable.ic_delete), contentDescription = "Supprimer")
                }
            }
            Button(onClick = actions.onSave, enabled = state.canSave) { Text("Enregistrer") }
        }

        // Photos
        LazyRow(
            contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 20.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            modifier = Modifier.padding(top = 12.dp),
        ) {
            item {
                Surface(
                    onClick = actions.onPickPhotos,
                    enabled = !state.saving,
                    shape = RoundedCornerShape(14.dp),
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    modifier = Modifier.size(112.dp),
                ) {
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Icon(painterResource(R.drawable.ic_photo), contentDescription = null)
                        Text(
                            "Photos\net vidéos",
                            style = MaterialTheme.typography.labelLarge,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.padding(top = 4.dp),
                        )
                    }
                }
            }
            items(state.photos, key = { it.clientId }) { photo ->
                Box(
                    Modifier
                        .size(112.dp)
                        .clip(RoundedCornerShape(14.dp))
                        .clickable { editingPhoto = photo.clientId },
                ) {
                    AsyncImage(
                        model = editorPhotoModel(photo, serverUrl, thumb = true),
                        contentDescription = photo.caption,
                        contentScale = ContentScale.Crop,
                        modifier = Modifier.fillMaxSize().background(MaterialTheme.colorScheme.surfaceVariant),
                    )
                    if (photo.isVideo) VideoBadge(photo.durationMs, Modifier.align(Alignment.TopStart).padding(6.dp))
                    if (photo.caption.isNotBlank()) {
                        Text(
                            "Aa",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onPrimary,
                            modifier = Modifier
                                .align(Alignment.BottomStart)
                                .padding(6.dp)
                                .background(MaterialTheme.colorScheme.primary, RoundedCornerShape(6.dp))
                                .padding(horizontal = 5.dp, vertical = 1.dp),
                        )
                    }
                }
            }
        }
        if (state.importing > 0) {
            Column(Modifier.padding(horizontal = 20.dp, vertical = 8.dp)) {
                val progress = state.videoProgress
                if (progress != null) {
                    Text(
                        "Compression de la vidéo… $progress %" +
                            if (state.importing > 1) " (encore ${state.importing - 1} ensuite)" else "",
                        style = MaterialTheme.typography.bodySmall,
                    )
                    LinearProgressIndicator(
                        progress = { progress / 100f },
                        modifier = Modifier.fillMaxWidth().padding(top = 4.dp),
                    )
                } else {
                    Text("Préparation de ${state.importing} fichier(s)…", style = MaterialTheme.typography.bodySmall)
                    LinearProgressIndicator(Modifier.fillMaxWidth().padding(top = 4.dp))
                }
            }
        }

        Column(
            Modifier.padding(horizontal = 20.dp, vertical = 16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedTextField(
                value = state.title,
                onValueChange = actions.onTitle,
                label = { Text("Titre (facultatif)") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                modifier = Modifier.fillMaxWidth(),
            )
            MarkdownToolbar(state.body, actions.onBody)
            OutlinedTextField(
                value = state.body,
                onValueChange = actions.onBody,
                label = { Text("Texte") },
                placeholder = { Text("Raconte ta journée…") },
                minLines = 6,
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                modifier = Modifier.fillMaxWidth().heightIn(min = 160.dp),
            )
            Text(
                "Mise en forme : **gras**, *italique*, « - » en début de ligne pour une liste, « > » pour une citation. " +
                    "Une ligne vide sépare les paragraphes. Un lien YouTube seul sur sa ligne devient un lecteur vidéo.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )

            HorizontalDivider(Modifier.padding(vertical = 4.dp))

            Text("Lieu", style = MaterialTheme.typography.titleMedium)
            if (state.lat != null && state.lon != null) {
                Box(
                    Modifier
                        .fillMaxWidth()
                        .height(170.dp)
                        .clip(RoundedCornerShape(14.dp)),
                ) {
                    PlaceMap(state.lat, state.lon, Modifier.fillMaxSize(), zoom = 12.0)
                    // Couche transparente : un appui ouvre le choix du lieu.
                    Box(Modifier.fillMaxSize().clickable { pickingPlace = true })
                }
                TextButton(onClick = { pickingPlace = true }) { Text("Déplacer le lieu sur la carte") }
            } else {
                Text(
                    "Position inconnue : choisissez le lieu sur la carte.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.secondary,
                )
                FilledTonalButton(onClick = { pickingPlace = true }) { Text("Choisir le lieu") }
            }

            HorizontalDivider(Modifier.padding(vertical = 4.dp))

            val context = LocalContext.current
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Date", style = MaterialTheme.typography.titleMedium)
                    Text(
                        DateUtils.formatDateTime(
                            context,
                            state.happenedAt,
                            DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_SHOW_YEAR,
                        ),
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
                TextButton(onClick = { pickingDate = true }) { Text("Changer") }
            }

            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Publier tout de suite", style = MaterialTheme.typography.titleMedium)
                    Text(
                        when {
                            state.publishNow -> "Visible sur le site dès l'envoi, sans attendre le délai."
                            delayHours == null -> "Sinon, visible après le délai de publication."
                            delayHours == 0 -> "Le délai de publication est à zéro : visible dès l'envoi."
                            else -> "Sinon, visible sur le site $delayHours h après la date du post."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Spacer(Modifier.width(12.dp))
                Switch(checked = state.publishNow, onCheckedChange = actions.onPublishNow)
            }
        }
    }

    LaunchedEffect(editingPhoto, state.photos) {
        val id = editingPhoto
        if (id != null && state.photos.none { it.clientId == id }) {
            editingPhoto = null
        }
    }

    editingPhoto?.let { id ->
        val photo = state.photos.find { it.clientId == id }
        if (photo != null) {
            PhotoDialog(
                photo = photo,
                serverUrl = serverUrl,
                isFirst = state.photos.first().clientId == id,
                onCaption = { actions.onCaption(id, it) },
                onFirst = { actions.onPhotoFirst(id); editingPhoto = null },
                onRemove = { actions.onRemovePhoto(id); editingPhoto = null },
                onDismiss = { editingPhoto = null },
            )
        }
    }

    if (pickingDate) {
        DateDialog(state.happenedAt, onPick = { actions.onDate(it); pickingDate = false }, onDismiss = { pickingDate = false })
    }

    state.error?.let {
        AlertDialog(
            onDismissRequest = actions.onDismissError,
            text = { Text(it) },
            confirmButton = { TextButton(onClick = actions.onDismissError) { Text("OK") } },
        )
    }

    if (confirmLeave) {
        AlertDialog(
            onDismissRequest = { confirmLeave = false },
            title = { Text("Abandonner les modifications ?") },
            confirmButton = {
                TextButton(onClick = { confirmLeave = false; actions.onClose() }) { Text("Abandonner") }
            },
            dismissButton = { TextButton(onClick = { confirmLeave = false }) { Text("Continuer") } },
        )
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Supprimer ce post ?") },
            text = { Text("Il disparaîtra du site et des deux téléphones.") },
            confirmButton = {
                TextButton(onClick = { confirmDelete = false; actions.onDelete() }) {
                    Text("Supprimer", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Annuler") } },
        )
    }
}

private fun editorPhotoModel(photo: EditorPhoto, serverUrl: String, thumb: Boolean): Any? =
    photo.localPath?.let(::File)?.takeIf { it.isFile }
        ?: (if (thumb) photo.thumbUrl else photo.url)?.let { serverUrl + it }

@Composable
private fun PlacePicker(
    lat: Double,
    lon: Double,
    zoom: Double,
    onDone: (Double, Double) -> Unit,
    onCancel: () -> Unit,
    modifier: Modifier = Modifier,
) {
    var currentLat by rememberSaveable { mutableDoubleStateOf(lat) }
    var currentLon by rememberSaveable { mutableDoubleStateOf(lon) }
    BackHandler(onBack = onCancel)
    Box(modifier.fillMaxSize()) {
        PlaceMap(
            lat = currentLat,
            lon = currentLon,
            modifier = Modifier.fillMaxSize(),
            zoom = zoom,
            onMoved = { a, b ->
                currentLat = a
                currentLon = b
            },
        )
        Surface(
            shape = RoundedCornerShape(16.dp),
            shadowElevation = 6.dp,
            modifier = Modifier.align(Alignment.TopCenter).padding(16.dp),
        ) {
            Column(
                Modifier.padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    "Déplacez la carte pour placer l'épingle",
                    style = MaterialTheme.typography.bodyMedium,
                )
                Text(
                    String.format(Locale.US, "%.4f, %.4f", currentLat, currentLon),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        Row(
            Modifier.align(Alignment.BottomCenter).padding(20.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            OutlinedButton(
                onClick = onCancel,
                colors = androidx.compose.material3.ButtonDefaults.outlinedButtonColors(
                    containerColor = MaterialTheme.colorScheme.surface,
                ),
            ) { Text("Annuler") }
            Button(onClick = { onDone(currentLat, currentLon) }) { Text("Valider ce lieu") }
        }
    }
}

@Composable
private fun PhotoDialog(
    photo: EditorPhoto,
    serverUrl: String,
    isFirst: Boolean,
    onCaption: (String) -> Unit,
    onFirst: () -> Unit,
    onRemove: () -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        text = {
            Column(
                Modifier.verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                AsyncImage(
                    model = editorPhotoModel(photo, serverUrl, thumb = false),
                    contentDescription = photo.caption,
                    contentScale = ContentScale.Fit,
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 260.dp)
                        .aspectRatio(
                            if (photo.width > 0 && photo.height > 0) photo.width.toFloat() / photo.height else 1.5f,
                            matchHeightConstraintsFirst = true,
                        )
                        .clip(RoundedCornerShape(10.dp)),
                )
                if (photo.isVideo) {
                    Text(
                        "Vidéo" + (photo.durationMs?.let { " · " + formatDuration(it) } ?: ""),
                        style = MaterialTheme.typography.labelLarge,
                    )
                }
                OutlinedTextField(
                    value = photo.caption,
                    onValueChange = onCaption,
                    label = { Text("Légende (facultative)") },
                    keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (!isFirst) OutlinedButton(onClick = onFirst) { Text("Mettre en premier") }
                    TextButton(onClick = onRemove) { Text("Retirer", color = MaterialTheme.colorScheme.error) }
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("OK") } },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun DateDialog(current: Long, onPick: (Long) -> Unit, onDismiss: () -> Unit) {
    val zone = ZoneId.systemDefault()
    val local = Instant.ofEpochMilli(current).atZone(zone).toLocalDateTime()
    val today = LocalDateTime.now(zone).toLocalDate()
    val state = rememberDatePickerState(
        initialSelectedDateMillis = local.toLocalDate().atStartOfDay(ZoneOffset.UTC).toInstant().toEpochMilli(),
        selectableDates = object : SelectableDates {
            override fun isSelectableDate(utcTimeMillis: Long) =
                !Instant.ofEpochMilli(utcTimeMillis).atZone(ZoneOffset.UTC).toLocalDate().isAfter(today)
        },
    )
    DatePickerDialog(
        onDismissRequest = onDismiss,
        confirmButton = {
            TextButton(onClick = {
                val picked = state.selectedDateMillis
                if (picked == null) {
                    onDismiss()
                } else {
                    val date = Instant.ofEpochMilli(picked).atZone(ZoneOffset.UTC).toLocalDate()
                    // Garde l'heure, sans dépasser l'instant présent.
                    val millis = LocalDateTime.of(date, local.toLocalTime()).atZone(zone).toInstant().toEpochMilli()
                    onPick(minOf(millis, System.currentTimeMillis()))
                }
            }) { Text("OK") }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text("Annuler") } },
    ) {
        DatePicker(state = state)
    }
}

/** Pastille « ▶ 0:42 » sur l'aperçu d'une vidéo. */
@Composable
fun VideoBadge(durationMs: Long?, modifier: Modifier = Modifier) {
    Text(
        "▶" + (durationMs?.let { " " + formatDuration(it) } ?: ""),
        style = MaterialTheme.typography.labelSmall,
        color = androidx.compose.ui.graphics.Color.White,
        modifier = modifier
            .background(androidx.compose.ui.graphics.Color(0x99000000), RoundedCornerShape(6.dp))
            .padding(horizontal = 6.dp, vertical = 2.dp),
    )
}

fun formatDuration(ms: Long): String {
    val s = (ms + 500) / 1000
    return "%d:%02d".format(s / 60, s % 60)
}

// ---------------------------------------------------------------------------
// Barre de mise en forme

@Composable
private fun MarkdownToolbar(value: TextFieldValue, onChange: (TextFieldValue) -> Unit) {
    Row(
        Modifier.horizontalScroll(rememberScrollState()),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        ToolButton("G", description = "Gras", weight = FontWeight.Bold) { onChange(value.wrap("**", "texte en gras")) }
        ToolButton("I", description = "Italique", style = FontStyle.Italic) { onChange(value.wrap("*", "texte en italique")) }
        ToolButton("Titre") { onChange(value.prefixLines("## ")) }
        ToolButton("• Liste") { onChange(value.prefixLines("- ")) }
        ToolButton("❝", description = "Citation") { onChange(value.prefixLines("> ")) }
        ToolButton("Lien") { onChange(value.link()) }
    }
}

@Composable
private fun ToolButton(
    label: String,
    description: String? = null,
    weight: FontWeight? = null,
    style: FontStyle? = null,
    onClick: () -> Unit,
) {
    TextButton(
        onClick = onClick,
        contentPadding = androidx.compose.foundation.layout.PaddingValues(horizontal = 10.dp),
        modifier = if (description != null) Modifier.semantics { contentDescription = description } else Modifier,
    ) {
        Text(label, fontWeight = weight, fontStyle = style)
    }
}

/** Entoure la sélection (ou un exemple sélectionné) de [marker]. */
internal fun TextFieldValue.wrap(marker: String, placeholder: String): TextFieldValue {
    val start = selection.min
    val end = selection.max
    val inner = if (start == end) placeholder else text.substring(start, end)
    val newText = text.substring(0, start) + marker + inner + marker + text.substring(end)
    val innerStart = start + marker.length
    return TextFieldValue(newText, TextRange(innerStart, innerStart + inner.length))
}

/** Ajoute [prefix] au début de chaque ligne de la sélection. */
internal fun TextFieldValue.prefixLines(prefix: String): TextFieldValue {
    val lineStart = text.lastIndexOf('\n', (selection.min - 1).coerceAtLeast(0)).let {
        if (selection.min == 0) 0 else it + 1
    }
    // Une sélection se terminant juste après un saut de ligne ne doit pas préfixer la ligne suivante.
    val end = if (selection.max > lineStart && text[selection.max - 1] == '\n') selection.max - 1 else selection.max
    val lines = text.substring(lineStart, end).split('\n')
    val replaced = lines.joinToString("\n") { prefix + it }
    val newText = text.substring(0, lineStart) + replaced + text.substring(end)
    return TextFieldValue(newText, TextRange(lineStart + replaced.length))
}

/** Transforme la sélection en lien et place le curseur sur l'adresse. */
internal fun TextFieldValue.link(): TextFieldValue {
    val start = selection.min
    val end = selection.max
    val label = if (start == end) "texte du lien" else text.substring(start, end)
    val url = "https://"
    val inserted = "[$label]($url)"
    val newText = text.substring(0, start) + inserted + text.substring(end)
    val cursor = start + inserted.length - 1
    return TextFieldValue(newText, TextRange(cursor))
}
