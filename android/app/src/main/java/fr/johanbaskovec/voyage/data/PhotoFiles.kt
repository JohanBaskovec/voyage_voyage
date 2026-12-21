package fr.johanbaskovec.voyage.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.net.Uri
import androidx.exifinterface.media.ExifInterface
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.time.LocalDateTime
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.time.format.DateTimeParseException
import kotlin.math.max

/** Photo copiée dans l'appli, prête à être envoyée. */
data class ImportedPhoto(val file: File, val width: Int, val height: Int, val takenAt: Long?)

/**
 * Copie les photos choisies dans le stockage de l'appli, réduites à
 * [MAX_PX] pixels et remises à l'endroit. Le serveur les réduit encore,
 * mais envoyer 3 Mo au lieu de 12 compte en 4G au fond d'une vallée.
 * Le réencodage efface aussi les métadonnées (position GPS comprise).
 */
object PhotoFiles {
    const val MAX_PX = 2560
    private const val QUALITY = 88
    const val AVATAR_MAX_PX = 800
    private const val AVATAR_QUALITY = 84

    fun dir(context: Context) = File(context.filesDir, "photos").apply { mkdirs() }

    suspend fun importAvatar(context: Context, uri: Uri, name: String): ImportedPhoto =
        import(context, uri, name, maxPx = AVATAR_MAX_PX, quality = AVATAR_QUALITY)

    suspend fun import(
        context: Context,
        uri: Uri,
        clientId: String,
        maxPx: Int = MAX_PX,
        quality: Int = QUALITY,
    ): ImportedPhoto =
        withContext(Dispatchers.IO) {
            val resolver = context.contentResolver
            val (orientation, takenAt) = runCatching {
                resolver.openInputStream(uri)?.use { input ->
                    val exif = ExifInterface(input)
                    exif.getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL) to
                        takenAt(exif)
                }
            }.getOrNull() ?: (ExifInterface.ORIENTATION_NORMAL to null)

            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            resolver.openInputStream(uri)?.use { BitmapFactory.decodeStream(it, null, bounds) }
            if (bounds.outWidth <= 0) throw IOException("Image illisible")

            var sample = 1
            while (max(bounds.outWidth, bounds.outHeight) / (sample * 2) >= maxPx) sample *= 2
            val decoded = resolver.openInputStream(uri)?.use {
                BitmapFactory.decodeStream(it, null, BitmapFactory.Options().apply { inSampleSize = sample })
            } ?: throw IOException("Image illisible")

            val scale = maxPx.toFloat() / max(decoded.width, decoded.height)
            val matrix = Matrix().apply {
                if (scale < 1f) postScale(scale, scale)
                when (orientation) {
                    ExifInterface.ORIENTATION_ROTATE_90 -> postRotate(90f)
                    ExifInterface.ORIENTATION_ROTATE_180 -> postRotate(180f)
                    ExifInterface.ORIENTATION_ROTATE_270 -> postRotate(270f)
                    ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> postScale(-1f, 1f)
                    ExifInterface.ORIENTATION_FLIP_VERTICAL -> postScale(1f, -1f)
                    ExifInterface.ORIENTATION_TRANSPOSE -> { postRotate(90f); postScale(-1f, 1f) }
                    ExifInterface.ORIENTATION_TRANSVERSE -> { postRotate(270f); postScale(-1f, 1f) }
                }
            }
            val bitmap = if (matrix.isIdentity) {
                decoded
            } else {
                try {
                    Bitmap.createBitmap(decoded, 0, 0, decoded.width, decoded.height, matrix, true)
                        .also { if (it !== decoded) decoded.recycle() }
                } catch (e: RuntimeException) {
                    decoded.recycle()
                    throw IOException("Image illisible", e)
                }
            }

            val file = File(dir(context), "$clientId.jpg")
            val tmp = File(file.path + ".tmp")
            try {
                val width = bitmap.width
                val height = bitmap.height
                val ok = tmp.outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, quality, it) }
                if (!ok) throw IOException("Impossible de compresser la photo")
                if (!tmp.renameTo(file)) throw IOException("Impossible d'enregistrer la photo")
                ImportedPhoto(file, width, height, takenAt)
            } catch (e: Exception) {
                tmp.delete()
                throw e
            } finally {
                bitmap.recycle()
            }
        }

    /** Date de prise de vue (« 2026:12:16 14:05:00 », fuseau du téléphone si absent). */
    private fun takenAt(exif: ExifInterface): Long? {
        val raw = exif.getAttribute(ExifInterface.TAG_DATETIME_ORIGINAL) ?: return null
        return try {
            val local = LocalDateTime.parse(raw.trim(), EXIF_DATE)
            val offset = exif.getAttribute(ExifInterface.TAG_OFFSET_TIME_ORIGINAL)
                ?.let { runCatching { ZoneOffset.of(it.trim()) }.getOrNull() }
            (offset?.let { local.atOffset(it).toInstant() } ?: local.atZone(ZoneId.systemDefault()).toInstant())
                .toEpochMilli()
        } catch (e: DateTimeParseException) {
            null
        }
    }

    private val EXIF_DATE = DateTimeFormatter.ofPattern("yyyy:MM:dd HH:mm:ss")

    fun delete(path: String?) {
        if (path != null) File(path).delete()
    }
}
