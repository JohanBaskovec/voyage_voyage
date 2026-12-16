package fr.johanbaskovec.voyage.net

import fr.johanbaskovec.voyage.data.PointEntity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.asRequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.File
import java.io.RandomAccessFile
import java.io.IOException
import java.util.concurrent.TimeUnit

@Serializable
data class UserDto(
    val id: Long,
    val username: String,
    @SerialName("display_name") val displayName: String,
    val role: String,
)

@Serializable
private data class LoginRequest(
    val username: String,
    val password: String,
    @SerialName("device_name") val deviceName: String,
)

@Serializable
data class LoginResponse(
    val token: String,
    @SerialName("device_id") val deviceId: Long,
    val user: UserDto,
)

@Serializable
data class DeviceDto(
    val id: Long,
    val name: String,
    @SerialName("created_at") val createdAt: Long,
    @SerialName("last_used_at") val lastUsedAt: Long? = null,
    @SerialName("revoked_at") val revokedAt: Long? = null,
    val current: Boolean = false,
)

@Serializable
private data class DevicesResponse(val devices: List<DeviceDto>)

@Serializable
private data class PointDto(
    @SerialName("client_id") val clientId: String,
    @SerialName("recorded_at") val recordedAt: Long,
    val lat: Double,
    val lon: Double,
    val accuracy: Float? = null,
    val altitude: Double? = null,
    val speed: Float? = null,
    val bearing: Float? = null,
)

@Serializable
private data class PointsRequest(val points: List<PointDto>)

@Serializable
data class PointsResponse(val received: Int, val inserted: Long)

@Serializable
data class SiteSettingsDto(
    @SerialName("public_delay_hours") val publicDelayHours: Int,
    @SerialName("default_public_delay_hours") val defaultPublicDelayHours: Int = 48,
    @SerialName("max_public_delay_hours") val maxPublicDelayHours: Int = 168,
)

@Serializable
private data class SiteSettingsRequest(
    @SerialName("public_delay_hours") val publicDelayHours: Int,
)

@Serializable
data class PhotoDto(
    val id: Long,
    @SerialName("client_id") val clientId: String,
    val kind: String = "photo",
    val url: String,
    @SerialName("thumb_url") val thumbUrl: String,
    @SerialName("video_url") val videoUrl: String? = null,
    @SerialName("duration_ms") val durationMs: Long? = null,
    val width: Int,
    val height: Int,
    val caption: String = "",
)

@Serializable
private data class VideoStatusDto(
    val complete: Boolean,
    val received: Long = 0,
    val video: PhotoDto? = null,
)

@Serializable
data class AuthorDto(
    val username: String,
    @SerialName("display_name") val displayName: String,
)

@Serializable
data class PostDto(
    val id: Long,
    @SerialName("client_id") val clientId: String,
    val author: AuthorDto,
    val title: String = "",
    val body: String = "",
    val lat: Double,
    val lon: Double,
    @SerialName("happened_at") val happenedAt: Long,
    @SerialName("publish_now") val publishNow: Boolean = false,
    @SerialName("public_at") val publicAt: Long,
    @SerialName("updated_at") val updatedAt: Long,
    val photos: List<PhotoDto> = emptyList(),
)

@Serializable
private data class PostsResponse(val posts: List<PostDto>)

@Serializable
data class PhotoRefDto(val id: Long, val caption: String = "")

@Serializable
data class PostInDto(
    @SerialName("client_id") val clientId: String,
    val title: String,
    val body: String,
    val lat: Double,
    val lon: Double,
    @SerialName("happened_at") val happenedAt: Long,
    @SerialName("publish_now") val publishNow: Boolean,
    val photos: List<PhotoRefDto>,
)

/** Erreur renvoyée par le serveur. */
class ApiException(val status: Int, message: String) : IOException(message) {
    val isUnauthorized get() = status == 401
}

/** Taille des morceaux de vidéo : raisonnable même en 3G. */
private const val VIDEO_CHUNK = 4 * 1024 * 1024

/** Client de l'API du serveur (voir backend/src/api.rs). */
class ApiClient {
    private val http = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(60, TimeUnit.SECONDS)
        // Photos envoyées avec une connexion lente.
        .writeTimeout(180, TimeUnit.SECONDS)
        .build()

    private val json = Json {
        ignoreUnknownKeys = true
        explicitNulls = false
    }

    private val jsonType = "application/json; charset=utf-8".toMediaType()
    private val jpegType = "image/jpeg".toMediaType()
    private val binaryType = "application/octet-stream".toMediaType()

    suspend fun login(server: String, username: String, password: String, deviceName: String): LoginResponse =
        call(server, "login", null, json.encodeToString(LoginRequest(username, password, deviceName)))
            .let { json.decodeFromString(it) }

    suspend fun logout(server: String, token: String) {
        call(server, "logout", token, "{}")
    }

    suspend fun devices(server: String, token: String): List<DeviceDto> =
        json.decodeFromString<DevicesResponse>(call(server, "devices", token, null)).devices

    suspend fun revokeDevice(server: String, token: String, id: Long) {
        call(server, "devices/$id/revoke", token, "{}")
    }

    suspend fun siteSettings(server: String, token: String): SiteSettingsDto =
        json.decodeFromString(call(server, "settings", token, null))

    suspend fun setPublicDelay(server: String, token: String, hours: Int): SiteSettingsDto =
        json.decodeFromString(
            call(server, "settings", token, json.encodeToString(SiteSettingsRequest(hours))),
        )

    suspend fun uploadPhoto(server: String, token: String, clientId: String, file: File): PhotoDto =
        json.decodeFromString(
            call(server, "photos?client_id=$clientId", token, file.asRequestBody(jpegType), "POST"),
        )

    /**
     * Envoie une vidéo par morceaux, en reprenant là où le serveur en est
     * (après une coupure, rien n'est renvoyé deux fois), puis son aperçu.
     */
    suspend fun uploadVideo(
        server: String,
        token: String,
        clientId: String,
        video: File,
        poster: File,
        durationMs: Long?,
    ): PhotoDto {
        val path = "videos/$clientId"
        var status = json.decodeFromString<VideoStatusDto>(call(server, path, token, null))
        status.video?.let { return it }
        val length = video.length()
        var offset = status.received
        withContext(Dispatchers.IO) {
            RandomAccessFile(video, "r").use { file ->
                val buffer = ByteArray(VIDEO_CHUNK)
                while (offset < length) {
                    file.seek(offset)
                    val n = file.read(buffer, 0, minOf(VIDEO_CHUNK.toLong(), length - offset).toInt())
                    if (n <= 0) throw IOException("lecture de la vidéo impossible")
                    status = try {
                        json.decodeFromString(
                            call(server, "$path?offset=$offset", token, buffer.toRequestBody(binaryType, 0, n), "PUT"),
                        )
                    } catch (e: ApiException) {
                        if (e.status != 409) throw e
                        // Décalage (morceau déjà reçu) : on demande où reprendre.
                        json.decodeFromString(call(server, path, token, null))
                    }
                    if (status.complete) break
                    offset = status.received
                }
            }
        }
        val query = durationMs?.let { "?duration_ms=$it" } ?: ""
        return json.decodeFromString(
            call(server, "$path/finish$query", token, poster.asRequestBody(jpegType), "POST"),
        )
    }

    suspend fun posts(server: String, token: String): List<PostDto> =
        json.decodeFromString<PostsResponse>(call(server, "posts", token, null)).posts

    suspend fun savePost(server: String, token: String, post: PostInDto): PostDto =
        json.decodeFromString(call(server, "posts", token, json.encodeToString(post)))

    suspend fun deletePost(server: String, token: String, id: Long) {
        call(server, "posts/$id", token, null, "DELETE")
    }

    suspend fun uploadPoints(server: String, token: String, points: List<PointEntity>): PointsResponse {
        val body = PointsRequest(
            points.map {
                PointDto(it.clientId, it.recordedAt, it.lat, it.lon, it.accuracy, it.altitude, it.speed, it.bearing)
            },
        )
        return json.decodeFromString(call(server, "points", token, json.encodeToString(body)))
    }

    /** Appel HTTP : POST si [body] est donné, GET sinon. */
    private suspend fun call(server: String, path: String, token: String?, body: String?): String =
        call(server, path, token, body?.toRequestBody(jsonType), if (body != null) "POST" else "GET")

    private suspend fun call(
        server: String,
        path: String,
        token: String?,
        body: RequestBody?,
        method: String,
    ): String =
        withContext(Dispatchers.IO) {
            val url = server.trimEnd('/') + "/api/v1/" + path
            val builder = Request.Builder().url(url).method(method, body)
            if (token != null) builder.header("Authorization", "Bearer $token")
            http.newCall(builder.build()).execute().use { res ->
                val text = res.body.string()
                if (!res.isSuccessful) {
                    val message = runCatching {
                        json.decodeFromString<Map<String, String>>(text)["error"]
                    }.getOrNull() ?: "HTTP ${res.code}"
                    throw ApiException(res.code, message)
                }
                text
            }
        }
}
