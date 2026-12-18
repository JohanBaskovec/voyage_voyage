package fr.johanbaskovec.voyage.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.lerp
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import fr.johanbaskovec.voyage.net.DailyKmDto
import fr.johanbaskovec.voyage.net.StatsDto
import fr.johanbaskovec.voyage.ui.theme.Sand
import fr.johanbaskovec.voyage.ui.theme.StatNumber
import fr.johanbaskovec.voyage.ui.theme.Teal
import fr.johanbaskovec.voyage.ui.theme.Terracotta
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import kotlin.math.roundToInt

private val dayMonth = DateTimeFormatter.ofPattern("d MMM", Locale.FRENCH)

internal fun shortDate(iso: String): String =
    runCatching { LocalDate.parse(iso).format(dayMonth) }.getOrDefault(iso)

internal fun nights(n: Int) = if (n <= 1) "$n nuit" else "$n nuits"

private fun km(x: Double) = String.format(Locale.FRENCH, "%,d", x.roundToInt())

private fun plural(n: Int, word: String) = "$n $word" + if (n > 1) "s" else ""

/** « Le voyage en chiffres » : les mêmes statistiques que sur le site. */
@Composable
fun StatsCard(state: StatsState, onOpenDepartements: () -> Unit) {
    val s = state.stats
    Card(colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer)) {
        Column(Modifier.padding(20.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("Le voyage en chiffres", style = MaterialTheme.typography.titleMedium)
            when {
                s == null && state.error != null -> Note(state.error)
                s == null -> Note("Chargement…")
                s.firstDate == null -> Note(
                    "Rien de publié pour l'instant : les chiffres apparaîtront avec le trajet sur le site.",
                )
                else -> StatsContent(s)
            }
            if (s != null && state.error != null) {
                Text(state.error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
            if (s?.firstDate != null) {
                HorizontalDivider()
                Note(
                    "Calculés sur les positions déjà publiées sur le site (délai compris). " +
                        "Les zones floues ne comptent pas.",
                )
                TextButton(onClick = onOpenDepartements) {
                    Text("Voir la carte des départements")
                }
            }
        }
    }
}

@Composable
private fun StatsContent(s: StatsDto) {
    val d = s.departements
    Row(Modifier.fillMaxWidth()) {
        BigStat("Jour ${s.days}", "depuis le ${s.firstDate?.let(::shortDate)}", Modifier.weight(1f))
        BigStat(km(s.distanceKm), "km parcourus", Modifier.weight(1f))
    }
    Row(Modifier.fillMaxWidth()) {
        BigStat("${d.crossed} / ${d.total}", "départements traversés", Modifier.weight(1f))
        BigStat("${d.slept}", "où nous avons dormi", Modifier.weight(1f))
    }
    Text(
        "${plural(s.posts, "post")} · ${plural(s.photos, "photo")} · ${plural(s.videos, "vidéo")}",
        style = MaterialTheme.typography.bodyMedium,
    )
    if (s.daily.size > 1) {
        Text("Kilomètres par jour", style = MaterialTheme.typography.labelLarge)
        DailyChart(s.daily)
    }
    val r = s.records
    r.longestDay?.let { Record("La plus longue journée", "${km(it.km)} km · ${shortDate(it.date)}") }
    r.longestStay?.let {
        Record(
            "Le plus long séjour",
            "${nights(it.nights)} · ${it.departement ?: "hors de France"} · ${shortDate(it.from)} – ${shortDate(it.to)}",
        )
    }
    r.highest?.let {
        val alt = it.altitudeM?.let { a -> "≈ ${km(a)} m · " } ?: ""
        Record("Le point le plus haut", "$alt${it.departement ?: "hors de France"} · ${shortDate(it.date)}")
    }
}

@Composable
private fun BigStat(value: String, label: String, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(value, style = StatNumber)
        Text(label, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun Record(label: String, value: String) {
    Column {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(value, style = MaterialTheme.typography.bodyLarge)
    }
}

@Composable
private fun Note(text: String) {
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
}

/** Une barre par jour, colorée comme le tracé du site (du vert d'eau à la terre cuite). */
@Composable
private fun DailyChart(daily: List<DailyKmDto>) {
    val max = daily.maxOf { it.km }.coerceAtLeast(1.0)
    val best = daily.maxBy { it.km }
    val baseline = MaterialTheme.colorScheme.outlineVariant
    Column {
        Canvas(
            Modifier
                .fillMaxWidth()
                .height(72.dp)
                .semantics {
                    contentDescription = "Kilomètres par jour, ${daily.size} jours, " +
                        "au plus ${km(best.km)} km le ${shortDate(best.date)}"
                },
        ) {
            val n = daily.size
            val slot = size.width / n
            val gap = if (n > 60) 0f else slot * 0.2f
            daily.forEachIndexed { i, d ->
                val t = if (n > 1) i.toFloat() / (n - 1) else 1f
                val color = if (t < 0.5f) lerp(Teal, Sand, t * 2) else lerp(Sand, Terracotta, (t - 0.5f) * 2)
                val h = (d.km / max * size.height).toFloat().coerceAtLeast(if (d.km > 0) 2f else 0f)
                drawRoundRect(
                    color = color,
                    topLeft = Offset(i * slot + gap / 2, size.height - h),
                    size = Size(slot - gap, h),
                    cornerRadius = CornerRadius(2f, 2f),
                )
            }
            drawLine(baseline, Offset(0f, size.height), Offset(size.width, size.height), strokeWidth = 1f)
        }
        Row(Modifier.fillMaxWidth().padding(top = 4.dp)) {
            Note(shortDate(daily.first().date))
            Text(
                "max ${km(max)} km",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f).padding(horizontal = 8.dp),
                textAlign = TextAlign.Center,
            )
            Note(shortDate(daily.last().date))
        }
    }
}
