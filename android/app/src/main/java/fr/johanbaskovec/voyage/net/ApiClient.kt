package fr.johanbaskovec.voyage.net

import fr.johanbaskovec.voyage.data.PointEntity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.Call
import okhttp3.Callback
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.asRequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import okhttp3.Response
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile
import java.util.concurrent.TimeUnit
import kotlin.coroutines.resume
import kotlin.coroutines.resumeWithException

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
    val activity: String? = null,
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
    /** Date de départ (AAAA-MM-JJ) : les positions d'avant ne comptent pas. */
    @SerialName("trip_start") val tripStart: String? = null,
)

@Serializable
private data class SiteSettingsRequest(
    @SerialName("public_delay_hours") val publicDelayHours: Int? = null,
    /** Chaîne vide : efface la date. */
    @SerialName("trip_start") val tripStart: String? = null,
)

/** Statistiques publiques du voyage (les mêmes que sur le site). */
@Serializable
data class StatsDto(
    @SerialName("first_date") val firstDate: String? = null,
    @SerialName("last_date") val lastDate: String? = null,
    val days: Int = 0,
    @SerialName("distance_km") val distanceKm: Double = 0.0,
    val posts: Int = 0,
    val photos: Int = 0,
    val videos: Int = 0,
    val departements: DepartementsDto = DepartementsDto(),
    val daily: List<DailyKmDto> = emptyList(),
    val records: RecordsDto = RecordsDto(),
)

@Serializable
data class DepartementsDto(
    val total: Int = 96,
    val crossed: Int = 0,
    val slept: Int = 0,
    val list: List<DepartementVisitDto> = emptyList(),
)

@Serializable
data class DepartementVisitDto(
    val code: String,
    val name: String,
    val status: String,
    @SerialName("first_date") val firstDate: String,
    val days: Int,
    val nights: Int,
)

@Serializable
data class DailyKmDto(val date: String, val km: Double)

@Serializable
data class RecordsDto(
    @SerialName("longest_day") val longestDay: DailyKmDto? = null,
    val highest: PlaceDto? = null,
    val north: PlaceDto? = null,
    val south: PlaceDto? = null,
    val east: PlaceDto? = null,
    val west: PlaceDto? = null,
    @SerialName("longest_stay") val longestStay: StayDto? = null,
)

@Serializable
data class PlaceDto(
    val lat: Double,
    val lon: Double,
    val date: String,
    val departement: String? = null,
    @SerialName("altitude_m") val altitudeM: Double? = null,
)

@Serializable
data class StayDto(
    val lat: Double,
    val lon: Double,
    val from: String,
    val to: String,
    val nights: Int,
    val departement: String? = null,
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

// ---------------------------------------------------------------------------
// Invités, commentaires, messages (étape 4)

@Serializable
data class InboxDto(
    @SerialName("unread_messages") val unreadMessages: Int = 0,
    @SerialName("new_comments") val newComments: Int = 0,
    @SerialName("latest_comment_id") val latestCommentId: Long = 0,
)

@Serializable
data class CommentDto(
    val id: Long,
    @SerialName("post_id") val postId: Long,
    @SerialName("user_id") val userId: Long,
    val author: String,
    @SerialName("is_author") val isAuthor: Boolean = false,
    val body: String,
    @SerialName("created_at") val createdAt: Long,
    @SerialName("post_title") val postTitle: String = "",
    @SerialName("author_blocked") val authorBlocked: Boolean = false,
)

@Serializable
private data class CommentsResponse(val comments: List<CommentDto>)

@Serializable
private data class TextRequest(val body: String)

@Serializable
data class ThreadDto(
    @SerialName("visitor_id") val visitorId: Long,
    val username: String,
    @SerialName("display_name") val displayName: String,
    val blocked: Boolean = false,
    @SerialName("last_body") val lastBody: String,
    @SerialName("last_at") val lastAt: Long,
    @SerialName("last_from_visitor") val lastFromVisitor: Boolean,
    val unread: Int = 0,
)

@Serializable
private data class ThreadsResponse(val threads: List<ThreadDto>)

@Serializable
data class VisitorRefDto(
    val id: Long,
    val username: String,
    @SerialName("display_name") val displayName: String,
    val blocked: Boolean = false,
)

@Serializable
data class MessageDto(
    val id: Long,
    val sender: String,
    @SerialName("from_visitor") val fromVisitor: Boolean,
    val body: String,
    @SerialName("created_at") val createdAt: Long,
    @SerialName("read_at") val readAt: Long? = null,
)

@Serializable
data class ThreadDetailDto(val visitor: VisitorRefDto, val messages: List<MessageDto>)

@Serializable
data class InvitationDto(
    val id: Long,
    val note: String = "",
    @SerialName("created_by") val createdBy: String,
    @SerialName("created_at") val createdAt: Long,
    @SerialName("expires_at") val expiresAt: Long,
    @SerialName("used_at") val usedAt: Long? = null,
    @SerialName("used_by") val usedBy: String? = null,
    val status: String,
)

@Serializable
private data class InvitationsResponse(val invitations: List<InvitationDto>)

@Serializable
private data class InviteRequest(val note: String)

@Serializable
data class LinkDto(val id: Long, val url: String, @SerialName("expires_at") val expiresAt: Long)

@Serializable
data class VisitorDto(
    val id: Long,
    val username: String,
    @SerialName("display_name") val displayName: String,
    @SerialName("created_at") val createdAt: Long,
    @SerialName("disabled_at") val disabledAt: Long? = null,
    @SerialName("last_seen_at") val lastSeenAt: Long? = null,
    @SerialName("comment_count") val commentCount: Int = 0,
    @SerialName("message_count") val messageCount: Int = 0,
    @SerialName("invited_as") val invitedAs: String? = null,
)

@Serializable
private data class VisitorsResponse(val visitors: List<VisitorDto>)

// ---------------------------------------------------------------------------
// Contacts privés (auteurs uniquement)

@Serializable
data class ContactDto(
    val id: Long,
    val name: String,
    val phone: String = "",
    val email: String = "",
    val address: String = "",
    val description: String = "",
    @SerialName("has_photo") val hasPhoto: Boolean = false,
    @SerialName("photo_url") val photoUrl: String? = null,
    @SerialName("invite_status") val inviteStatus: String = "none",
    @SerialName("invite_url") val inviteUrl: String? = null,
    @SerialName("invite_created_at") val inviteCreatedAt: Long? = null,
    @SerialName("invite_expires_at") val inviteExpiresAt: Long? = null,
    @SerialName("shared_at") val sharedAt: Long? = null,
    @SerialName("clicked_at") val clickedAt: Long? = null,
    @SerialName("used_at") val usedAt: Long? = null,
    @SerialName("revoked_at") val revokedAt: Long? = null,
    @SerialName("user_id") val userId: Long? = null,
    @SerialName("visitor_username") val visitorUsername: String? = null,
    @SerialName("visitor_display_name") val visitorDisplayName: String? = null,
    @SerialName("visitor_blocked") val visitorBlocked: Boolean = false,
    @SerialName("visitor_last_seen_at") val visitorLastSeenAt: Long? = null,
    @SerialName("account_deleted") val accountDeleted: Boolean = false,
    @SerialName("comment_count") val commentCount: Int = 0,
    @SerialName("message_count") val messageCount: Int = 0,
    @SerialName("unread_messages") val unreadMessages: Int = 0,
    @SerialName("created_at") val createdAt: Long = 0,
    @SerialName("updated_at") val updatedAt: Long = 0,
)

@Serializable
data class ContactDetailDto(
    val id: Long,
    val name: String,
    val phone: String = "",
    val email: String = "",
    val address: String = "",
    val description: String = "",
    @SerialName("has_photo") val hasPhoto: Boolean = false,
    @SerialName("photo_url") val photoUrl: String? = null,
    @SerialName("invite_status") val inviteStatus: String = "none",
    @SerialName("invite_url") val inviteUrl: String? = null,
    @SerialName("invite_created_at") val inviteCreatedAt: Long? = null,
    @SerialName("invite_expires_at") val inviteExpiresAt: Long? = null,
    @SerialName("shared_at") val sharedAt: Long? = null,
    @SerialName("clicked_at") val clickedAt: Long? = null,
    @SerialName("used_at") val usedAt: Long? = null,
    @SerialName("revoked_at") val revokedAt: Long? = null,
    @SerialName("user_id") val userId: Long? = null,
    @SerialName("visitor_username") val visitorUsername: String? = null,
    @SerialName("visitor_display_name") val visitorDisplayName: String? = null,
    @SerialName("visitor_blocked") val visitorBlocked: Boolean = false,
    @SerialName("visitor_last_seen_at") val visitorLastSeenAt: Long? = null,
    @SerialName("account_deleted") val accountDeleted: Boolean = false,
    @SerialName("comment_count") val commentCount: Int = 0,
    @SerialName("message_count") val messageCount: Int = 0,
    @SerialName("unread_messages") val unreadMessages: Int = 0,
    @SerialName("created_at") val createdAt: Long = 0,
    @SerialName("updated_at") val updatedAt: Long = 0,
    val comments: List<CommentDto> = emptyList(),
) {
    fun toContact(): ContactDto = ContactDto(
        id = id,
        name = name,
        phone = phone,
        email = email,
        address = address,
        description = description,
        hasPhoto = hasPhoto,
        photoUrl = photoUrl,
        inviteStatus = inviteStatus,
        inviteUrl = inviteUrl,
        inviteCreatedAt = inviteCreatedAt,
        inviteExpiresAt = inviteExpiresAt,
        sharedAt = sharedAt,
        clickedAt = clickedAt,
        usedAt = usedAt,
        revokedAt = revokedAt,
        userId = userId,
        visitorUsername = visitorUsername,
        visitorDisplayName = visitorDisplayName,
        visitorBlocked = visitorBlocked,
        visitorLastSeenAt = visitorLastSeenAt,
        accountDeleted = accountDeleted,
        commentCount = commentCount,
        messageCount = messageCount,
        unreadMessages = unreadMessages,
        createdAt = createdAt,
        updatedAt = updatedAt,
    )
}

@Serializable
private data class ContactsResponse(val contacts: List<ContactDto>)

@Serializable
data class ContactInDto(
    val name: String,
    val phone: String = "",
    val email: String = "",
    val address: String = "",
    val description: String = "",
)

@Serializable
private data class SharedRequest(val shared: Boolean)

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
        .callTimeout(5, TimeUnit.MINUTES)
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
            call(server, "settings", token, json.encodeToString(SiteSettingsRequest(publicDelayHours = hours))),
        )

    /** [date] au format AAAA-MM-JJ, ou null pour l'effacer. */
    suspend fun setTripStart(server: String, token: String, date: String?): SiteSettingsDto =
        json.decodeFromString(
            call(server, "settings", token, json.encodeToString(SiteSettingsRequest(tripStart = date ?: ""))),
        )

    /** Statistiques publiques : pas besoin d'être connecté. */
    suspend fun stats(server: String): StatsDto =
        json.decodeFromString(call(server, "/api/public/stats", null, null))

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
        if (status.received > length) throw IOException("décalage vidéo incohérent (${status.received} > $length)")
        var offset = status.received
        var conflicts = 0
        withContext(Dispatchers.IO) {
            RandomAccessFile(video, "r").use { file ->
                val buffer = ByteArray(VIDEO_CHUNK)
                while (offset < length) {
                    file.seek(offset)
                    val n = file.read(buffer, 0, minOf(VIDEO_CHUNK.toLong(), length - offset).toInt())
                    if (n <= 0) throw IOException("lecture de la vidéo impossible")
                    status = try {
                        json.decodeFromString<VideoStatusDto>(
                            call(server, "$path?offset=$offset", token, buffer.toRequestBody(binaryType, 0, n), "PUT"),
                        ).also { conflicts = 0 }
                    } catch (e: ApiException) {
                        if (e.status != 409) throw e
                        if (++conflicts > 5) throw IOException("trop de conflits lors de l'envoi vidéo", e)
                        // Décalage (morceau déjà reçu) : on demande où reprendre.
                        json.decodeFromString(call(server, path, token, null))
                    }
                    if (status.complete) break
                    if (status.received > length) {
                        throw IOException("décalage vidéo incohérent (${status.received} > $length)")
                    }
                    offset = status.received
                }
            }
        }
        status.video?.let { return it }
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

    // --- Invités, commentaires, messages ---

    suspend fun inbox(server: String, token: String, commentsAfter: Long): InboxDto =
        json.decodeFromString(call(server, "inbox?comments_after=$commentsAfter", token, null))

    suspend fun recentComments(server: String, token: String): List<CommentDto> =
        json.decodeFromString<CommentsResponse>(call(server, "comments?limit=200", token, null)).comments

    suspend fun postComment(server: String, token: String, postId: Long, body: String): CommentDto =
        json.decodeFromString(call(server, "posts/$postId/comments", token, json.encodeToString(TextRequest(body))))

    suspend fun deleteComment(server: String, token: String, id: Long) {
        call(server, "comments/$id", token, null, "DELETE")
    }

    suspend fun threads(server: String, token: String): List<ThreadDto> =
        json.decodeFromString<ThreadsResponse>(call(server, "messages/threads", token, null)).threads

    suspend fun thread(server: String, token: String, visitorId: Long): ThreadDetailDto =
        json.decodeFromString(call(server, "messages/threads/$visitorId", token, null))

    suspend fun reply(server: String, token: String, visitorId: Long, body: String): ThreadDetailDto =
        json.decodeFromString(
            call(server, "messages/threads/$visitorId", token, json.encodeToString(TextRequest(body))),
        )

    suspend fun invitations(server: String, token: String): List<InvitationDto> =
        json.decodeFromString<InvitationsResponse>(call(server, "invitations", token, null)).invitations

    suspend fun createInvitation(server: String, token: String, note: String): LinkDto =
        json.decodeFromString(call(server, "invitations", token, json.encodeToString(InviteRequest(note))))

    suspend fun revokeInvitation(server: String, token: String, id: Long) {
        call(server, "invitations/$id", token, null, "DELETE")
    }

    suspend fun visitors(server: String, token: String): List<VisitorDto> =
        json.decodeFromString<VisitorsResponse>(call(server, "visitors", token, null)).visitors

    suspend fun passwordLink(server: String, token: String, visitorId: Long): LinkDto =
        json.decodeFromString(call(server, "visitors/$visitorId/reset-link", token, "{}"))

    suspend fun setBlocked(server: String, token: String, visitorId: Long, blocked: Boolean) {
        call(server, "visitors/$visitorId/" + if (blocked) "block" else "unblock", token, "{}")
    }

    // --- Contacts privés ---

    suspend fun contacts(server: String, token: String): List<ContactDto> =
        json.decodeFromString<ContactsResponse>(call(server, "contacts", token, null)).contacts

    suspend fun contact(server: String, token: String, id: Long): ContactDetailDto =
        json.decodeFromString(call(server, "contacts/$id", token, null))

    suspend fun createContact(server: String, token: String, data: ContactInDto): ContactDetailDto =
        json.decodeFromString(call(server, "contacts", token, json.encodeToString(data)))

    suspend fun updateContact(server: String, token: String, id: Long, data: ContactInDto): ContactDetailDto =
        json.decodeFromString(
            call(server, "contacts/$id", token, json.encodeToString(data).toRequestBody(jsonType), "PUT"),
        )

    suspend fun deleteContact(server: String, token: String, id: Long) {
        call(server, "contacts/$id", token, null, "DELETE")
    }

    suspend fun setContactShared(server: String, token: String, id: Long, shared: Boolean): ContactDto =
        json.decodeFromString(
            call(server, "contacts/$id/shared", token, json.encodeToString(SharedRequest(shared))),
        )

    suspend fun regenerateContactInvitation(server: String, token: String, id: Long): ContactDetailDto =
        json.decodeFromString(call(server, "contacts/$id/invitation", token, "{}"))

    suspend fun uploadContactPhoto(server: String, token: String, id: Long, file: File): ContactDto =
        json.decodeFromString(
            call(server, "contacts/$id/photo", token, file.asRequestBody(jpegType), "PUT"),
        )

    suspend fun deleteContactPhoto(server: String, token: String, id: Long) {
        call(server, "contacts/$id/photo", token, null, "DELETE")
    }

    suspend fun uploadPoints(server: String, token: String, points: List<PointEntity>): PointsResponse {
        val body = PointsRequest(
            points.map {
                PointDto(it.clientId, it.recordedAt, it.lat, it.lon, it.accuracy, it.altitude, it.speed, it.bearing, it.activity)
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
    ): String {
        // Chemin absolu (« /api/public/… ») ou relatif à l'API des auteurs.
        val url = server.trimEnd('/') + (if (path.startsWith("/")) path else "/api/v1/$path")
        val builder = Request.Builder().url(url).method(method, body)
        if (token != null) builder.header("Authorization", "Bearer $token")
        val okCall = http.newCall(builder.build())
        return suspendCancellableCoroutine { cont ->
            cont.invokeOnCancellation { okCall.cancel() }
            okCall.enqueue(
                object : Callback {
                    override fun onFailure(call: Call, e: IOException) {
                        if (cont.isActive) cont.resumeWithException(e)
                    }

                    override fun onResponse(call: Call, response: Response) {
                        try {
                            val result = response.use { res ->
                                val text = res.body.string()
                                if (!res.isSuccessful) {
                                    val message = runCatching {
                                        json.parseToJsonElement(text).jsonObject["error"]?.jsonPrimitive?.contentOrNull
                                    }.getOrNull() ?: "HTTP ${res.code}"
                                    throw ApiException(res.code, message)
                                }
                                text
                            }
                            if (cont.isActive) cont.resume(result)
                        } catch (e: Throwable) {
                            if (cont.isActive) cont.resumeWithException(e)
                        }
                    }
                },
            )
        }
    }
}
