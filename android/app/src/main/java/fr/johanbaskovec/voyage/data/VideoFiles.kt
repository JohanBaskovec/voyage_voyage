package fr.johanbaskovec.voyage.data

import android.content.Context
import android.graphics.Bitmap
import android.media.MediaMetadataRetriever
import android.net.Uri
import android.os.Handler
import android.os.Looper
import androidx.annotation.OptIn
import androidx.core.graphics.scale
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.util.UnstableApi
import androidx.media3.effect.Presentation
import androidx.media3.transformer.Composition
import androidx.media3.transformer.DefaultEncoderFactory
import androidx.media3.transformer.EditedMediaItem
import androidx.media3.transformer.EditedMediaItemSequence
import androidx.media3.transformer.Effects
import androidx.media3.transformer.ExportException
import androidx.media3.transformer.ExportResult
import androidx.media3.transformer.ProgressHolder
import androidx.media3.transformer.Transformer
import androidx.media3.transformer.VideoEncoderSettings
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException
import kotlin.math.max
import kotlin.math.min

/** Vidéo compressée dans l'appli, avec son image d'aperçu. */
data class ImportedVideo(
    val video: File,
    val poster: File,
    val width: Int,
    val height: Int,
    val durationMs: Long,
    val takenAt: Long?,
)

/** Vidéo trop longue pour être envoyée telle quelle. */
class VideoTooLongException(val durationMs: Long) : IOException("video too long")

/**
 * Compresse les vidéos sur le téléphone avant l'envoi : 720p, H.264 à
 * 4 Mbit/s et son AAC, soit environ 30 Mo par minute au lieu de 100 à 400.
 * Ce format se lit dans tous les navigateurs. Les vidéos HDR sont
 * converties en SDR (sinon les couleurs seraient fausses sur le site).
 */
@OptIn(UnstableApi::class)
object VideoFiles {
    /** Au-delà : YouTube. */
    const val MAX_DURATION_MS = 5 * 60_000L
    private const val SHORT_SIDE = 720
    private const val BITRATE = 4_000_000

    private fun dir(context: Context) = File(context.filesDir, "videos").apply { mkdirs() }

    fun isVideo(context: Context, uri: Uri) =
        context.contentResolver.getType(uri)?.startsWith("video/") == true

    /**
     * @param onProgress avancement de la compression, de 0 à 100.
     */
    suspend fun import(
        context: Context,
        uri: Uri,
        clientId: String,
        onProgress: (Int) -> Unit,
    ): ImportedVideo {
        val source = withContext(Dispatchers.IO) { metadata(context, uri, withFrame = false) }
        if (source.durationMs > MAX_DURATION_MS) throw VideoTooLongException(source.durationMs)

        val (output, tmp) = withContext(Dispatchers.IO) {
            val out = File(dir(context), "$clientId.mp4")
            out to File(out.path + ".tmp.mp4")
        }
        val minSide = min(source.width, source.height)
        val needsResize = minSide == 0 || minSide > SHORT_SIDE
        return try {
            transcode(context, uri, tmp, needsResize = needsResize, onProgress)
            withContext(Dispatchers.IO) {
                if (!tmp.renameTo(output)) {
                    throw IOException("Impossible d'enregistrer la vidéo")
                }
                // Efface les métadonnées (GPS ©xyz, dates) sur le téléphone avant tout envoi.
                try {
                    stripMp4Metadata(output)
                } catch (_: Exception) {
                    // Le serveur nettoie également les métadonnées à la réception.
                }
                val result = metadata(context, Uri.fromFile(output), withFrame = true)
                val fallback = if (result.frame == null) metadata(context, uri, withFrame = true) else null
                val frame = result.frame ?: fallback?.frame ?: throw IOException("Pas d'image d'aperçu")
                val poster = File(PhotoFiles.dir(context), "$clientId.jpg")
                val posterTmp = File(poster.path + ".tmp")
                try {
                    val width = frame.width
                    val height = frame.height
                    val ok = posterTmp.outputStream().use { frame.compress(Bitmap.CompressFormat.JPEG, 85, it) }
                    if (!ok) throw IOException("Impossible de compresser l'aperçu vidéo")
                    if (!posterTmp.renameTo(poster)) throw IOException("Impossible d'enregistrer l'aperçu vidéo")
                    ImportedVideo(
                        video = output,
                        poster = poster,
                        width = width,
                        height = height,
                        durationMs = result.durationMs.takeIf { it > 0 } ?: source.durationMs,
                        takenAt = source.takenAt,
                    )
                } catch (t: Throwable) {
                    posterTmp.delete()
                    poster.delete()
                    throw t
                } finally {
                    frame.recycle()
                }
            }
        } catch (t: Throwable) {
            withContext(NonCancellable + Dispatchers.IO) {
                tmp.delete()
                output.delete()
            }
            throw t
        }
    }

    /**
     * Efface sur place les métadonnées MP4 (position GPS `©xyz`, modèle du
     * téléphone, dates de création) sans déplacer les trames : les boîtes
     * `udta` et `meta` deviennent des boîtes `free` remplies de zéros et les
     * horodatages `mvhd`/`tkhd`/`mdhd` sont remis à zéro.
     */
    internal fun stripMp4Metadata(file: File) {
        java.io.RandomAccessFile(file, "rw").use { raf ->
            scrubBoxes(raf, 0L, raf.length(), 0)
        }
    }

    private fun scrubBoxes(raf: java.io.RandomAccessFile, start: Long, end: Long, depth: Int) {
        if (depth > 8) return
        var pos = start
        val header = ByteArray(8)
        while (end - pos >= 8L) {
            raf.seek(pos)
            if (raf.read(header) != 8) break
            val size32 = ((header[0].toLong() and 0xFF) shl 24) or
                ((header[1].toLong() and 0xFF) shl 16) or
                ((header[2].toLong() and 0xFF) shl 8) or
                (header[3].toLong() and 0xFF)
            val kind = String(header, 4, 4, Charsets.ISO_8859_1)
            val boxSize: Long
            val headerLen: Long
            when (size32) {
                0L -> {
                    boxSize = end - pos
                    headerLen = 8L
                }
                1L -> {
                    if (end - pos < 16L) break
                    boxSize = raf.readLong()
                    headerLen = 16L
                }
                else -> {
                    boxSize = size32
                    headerLen = 8L
                }
            }
            if (boxSize < headerLen || boxSize > end - pos) break
            val bodyStart = pos + headerLen
            val bodyEnd = pos + boxSize
            when (kind) {
                "udta", "meta" -> {
                    raf.seek(pos + 4)
                    raf.write("free".toByteArray(Charsets.ISO_8859_1))
                    zeroRange(raf, bodyStart, bodyEnd)
                }
                "mvhd", "tkhd", "mdhd" -> {
                    if (bodyEnd - bodyStart >= 12L) {
                        raf.seek(bodyStart)
                        val version = raf.read()
                        val tsLen = if (version == 1) 16L else 8L
                        if (bodyEnd - bodyStart >= 4L + tsLen) {
                            zeroRange(raf, bodyStart + 4, bodyStart + 4 + tsLen)
                        }
                    }
                }
                "moov", "trak", "mdia" -> scrubBoxes(raf, bodyStart, bodyEnd, depth + 1)
            }
            pos = bodyEnd
        }
    }

    private fun zeroRange(raf: java.io.RandomAccessFile, start: Long, end: Long) {
        raf.seek(start)
        val zeros = ByteArray(8192)
        var left = end - start
        while (left > 0) {
            val n = min(left, zeros.size.toLong()).toInt()
            raf.write(zeros, 0, n)
            left -= n
        }
    }

    private class Meta(val durationMs: Long, val width: Int, val height: Int, val takenAt: Long?, val frame: Bitmap?)

    private fun metadata(context: Context, uri: Uri, withFrame: Boolean): Meta {
        val r = MediaMetadataRetriever()
        try {
            r.setDataSource(context, uri)
            val duration = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull() ?: 0L
            val width = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_WIDTH)?.toIntOrNull() ?: 0
            val height = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_VIDEO_HEIGHT)?.toIntOrNull() ?: 0
            // L'image renvoyée est déjà remise à l'endroit.
            val frame = if (withFrame) {
                r.getFrameAtTime(
                    min(1_000_000L, duration * 500),
                    MediaMetadataRetriever.OPTION_CLOSEST_SYNC,
                )?.let(::shrink)
            } else {
                null
            }
            val date = r.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DATE)?.let(::parseDate)
            return Meta(duration, width, height, date, frame)
        } catch (e: RuntimeException) {
            throw IOException("Vidéo illisible", e)
        } finally {
            r.release()
        }
    }

    /** Image d'aperçu de 1280 px au plus. */
    private fun shrink(frame: Bitmap): Bitmap {
        val scale = 1280f / max(frame.width, frame.height)
        if (scale >= 1f) return frame
        return frame.scale((frame.width * scale).toInt(), (frame.height * scale).toInt())
            .also { if (it !== frame) frame.recycle() }
    }

    /** Date au format « 20261216T140500.000Z » (UTC). */
    private fun parseDate(raw: String): Long? = try {
        java.time.format.DateTimeFormatter.ofPattern("yyyyMMdd'T'HHmmss.SSSX")
            .parse(raw.trim(), java.time.Instant::from)
            .toEpochMilli()
            // Certains téléphones écrivent 1904 quand la date est inconnue.
            .takeIf { it > 1_600_000_000_000L }
    } catch (e: java.time.format.DateTimeParseException) {
        null
    }

    /** Media3 Transformer doit être piloté depuis le fil principal. */
    private suspend fun transcode(
        context: Context,
        uri: Uri,
        output: File,
        needsResize: Boolean,
        onProgress: (Int) -> Unit,
    ) = withContext(Dispatchers.Main) {
        val effects = if (needsResize) {
            Effects(emptyList(), listOf(Presentation.createForShortSide(SHORT_SIDE)))
        } else {
            Effects.EMPTY
        }
        val item = EditedMediaItem.Builder(MediaItem.fromUri(uri)).setEffects(effects).build()
        val composition = Composition.Builder(EditedMediaItemSequence.Builder(item).build())
            .setHdrMode(Composition.HDR_MODE_TONE_MAP_HDR_TO_SDR_USING_OPEN_GL)
            .build()
        val encoder = DefaultEncoderFactory.Builder(context.applicationContext)
            .setRequestedVideoEncoderSettings(VideoEncoderSettings.Builder().setBitrate(BITRATE).build())
            .build()

        var transformer: Transformer? = null
        val progress = ProgressHolder()
        val poll = launch {
            while (true) {
                if (transformer?.getProgress(progress) == Transformer.PROGRESS_STATE_AVAILABLE) {
                    onProgress(progress.progress)
                }
                delay(400)
            }
        }
        try {
            suspendCancellableCoroutine { cont ->
                try {
                    val t = Transformer.Builder(context.applicationContext)
                        .setVideoMimeType(MimeTypes.VIDEO_H264)
                        .setAudioMimeType(MimeTypes.AUDIO_AAC)
                        .setEncoderFactory(encoder)
                        .addListener(object : Transformer.Listener {
                            override fun onCompleted(composition: Composition, exportResult: ExportResult) {
                                if (cont.isActive) cont.resume(Unit)
                            }

                            override fun onError(
                                composition: Composition,
                                exportResult: ExportResult,
                                exportException: ExportException,
                            ) {
                                output.delete()
                                if (cont.isActive) {
                                    cont.resumeWithException(IOException("Compression impossible", exportException))
                                }
                            }
                        })
                        .build()
                    transformer = t
                    t.start(composition, output.path)
                    cont.invokeOnCancellation {
                        Handler(Looper.getMainLooper()).post {
                            t.cancel()
                            output.delete()
                        }
                    }
                } catch (e: RuntimeException) {
                    output.delete()
                    if (cont.isActive) {
                        cont.resumeWithException(IOException("Compression impossible", e))
                    }
                }
            }
        } finally {
            poll.cancel()
        }
    }
}
