//! Posts placés sur la carte (texte en Markdown et photos).
//!
//! L'appli envoie d'abord les photos (`POST /api/v1/photos`), puis le post
//! qui les cite (`POST /api/v1/posts`). Renvoyer un post avec le même
//! `client_id` le met à jour : l'appli peut tout renvoyer sans risque après
//! une coupure de réseau.

use std::path::Path;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use tower::ServiceExt;

use crate::AppState;
use crate::auth::AuthUser;
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::markdown;
use crate::photos::{self, InvalidImage};
use crate::settings;

pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_BODY_CHARS: usize = 50_000;
pub const MAX_PHOTOS_PER_POST: usize = 30;
pub const MAX_CAPTION_CHARS: usize = 500;

/// Routes réservées aux auteurs, sous /api/v1.
pub fn api_router() -> Router<AppState> {
    Router::new()
        .merge(crate::videos::api_router())
        .route(
            "/photos",
            post(upload_photo).layer(DefaultBodyLimit::max(photos::MAX_UPLOAD_BYTES)),
        )
        .route("/posts", get(list_posts).post(upsert_post))
        .route("/posts/{id}", delete(delete_post))
}

/// Routes publiques.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/api/public/posts", get(public_posts))
        .route("/api/public/posts/{id}", get(public_post))
        .route("/media/{file}", get(media))
}

// ---------------------------------------------------------------------------
// Photos

#[derive(Serialize, Clone)]
pub struct PhotoOut {
    pub id: i64,
    pub client_id: String,
    /// « photo » ou « video ».
    pub kind: String,
    /// Image (pour une vidéo : son image d'aperçu).
    pub url: String,
    pub thumb_url: String,
    pub video_url: Option<String>,
    pub duration_ms: Option<i64>,
    pub width: i64,
    pub height: i64,
    pub caption: String,
}

#[derive(sqlx::FromRow)]
pub(crate) struct PhotoRow {
    id: i64,
    client_id: String,
    kind: String,
    duration_ms: Option<i64>,
    post_id: Option<i64>,
    file: String,
    width: i64,
    height: i64,
    caption: String,
}

impl From<PhotoRow> for PhotoOut {
    fn from(r: PhotoRow) -> Self {
        PhotoOut {
            id: r.id,
            client_id: r.client_id,
            video_url: (r.kind == "video").then(|| photos::video_url(&r.file)),
            duration_ms: r.duration_ms,
            kind: r.kind,
            url: photos::large_url(&r.file),
            thumb_url: photos::thumb_url(&r.file),
            width: r.width,
            height: r.height,
            caption: r.caption,
        }
    }
}

const PHOTO_COLUMNS: &str =
    "id, client_id, kind, duration_ms, post_id, file, width, height, caption";

pub(crate) async fn photo_by_client_id(
    db: &SqlitePool,
    client_id: &str,
) -> sqlx::Result<Option<PhotoRow>> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PHOTO_COLUMNS} FROM photos WHERE client_id = ?"
    )))
    .bind(client_id)
    .fetch_optional(db)
    .await
}

#[derive(Deserialize)]
struct UploadQuery {
    client_id: String,
}

pub(crate) fn valid_client_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn upload_photo(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<UploadQuery>,
    body: Bytes,
) -> AppResult<Json<PhotoOut>> {
    auth.require_author()?;
    if !valid_client_id(&q.client_id) {
        return Err(AppError::BadRequest("invalid client_id".into()));
    }
    // Déjà reçue (renvoi après une coupure) : rien à refaire.
    if let Some(existing) = photo_by_client_id(&state.db, &q.client_id).await? {
        return Ok(Json(existing.into()));
    }
    if body.len() > photos::MAX_UPLOAD_BYTES {
        return Err(AppError::BadRequest("photo too large".into()));
    }
    if body.is_empty() {
        return Err(AppError::BadRequest("empty body".into()));
    }

    let processed = {
        let _permit = state
            .photo_semaphore
            .acquire()
            .await
            .map_err(|e| anyhow::anyhow!("photo semaphore closed: {e}"))?;
        tokio::task::spawn_blocking(move || photos::process(&body))
            .await?
            .map_err(|InvalidImage(msg)| AppError::BadRequest(msg))?
    };
    let (width, height) = (processed.width, processed.height);
    let name = photos::random_name()?;
    let dir = state.config.media_dir();
    {
        let (dir, name) = (dir.clone(), name.clone());
        tokio::task::spawn_blocking(move || photos::save(&dir, &name, &processed)).await??;
    }

    let inserted = match sqlx::query(
        "INSERT INTO photos (client_id, user_id, file, width, height, created_at)
         SELECT ?, ?, ?, ?, ?, ?
         WHERE NOT EXISTS (SELECT 1 FROM photos WHERE client_id = ?)",
    )
    .bind(&q.client_id)
    .bind(auth.user.id)
    .bind(&name)
    .bind(i64::from(width))
    .bind(i64::from(height))
    .bind(now_ms())
    .bind(&q.client_id)
    .execute(&state.db)
    .await
    {
        Ok(res) => res,
        Err(err) => {
            let (dir, name) = (dir.clone(), name.clone());
            let _ = tokio::task::spawn_blocking(move || photos::remove(&dir, &name)).await;
            return Err(err.into());
        }
    };
    if inserted.rows_affected() == 0 {
        // Envoi simultané du même fichier : on garde le premier.
        let (dir, name) = (dir.clone(), name.clone());
        let _ = tokio::task::spawn_blocking(move || photos::remove(&dir, &name)).await;
    } else {
        tracing::info!(user = auth.user.username, file = name, "photo received");
    }
    let row = photo_by_client_id(&state.db, &q.client_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("photo disappeared"))?;
    Ok(Json(row.into()))
}

// ---------------------------------------------------------------------------
// Posts (auteurs)

#[derive(Deserialize)]
struct PhotoRef {
    id: i64,
    #[serde(default)]
    caption: String,
}

#[derive(Deserialize)]
struct PostIn {
    client_id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
    lat: f64,
    lon: f64,
    happened_at: i64,
    #[serde(default)]
    publish_now: bool,
    #[serde(default)]
    photos: Vec<PhotoRef>,
}

#[derive(Serialize)]
struct Author {
    username: String,
    display_name: String,
}

#[derive(Serialize)]
struct PostOut {
    id: i64,
    client_id: String,
    author: Author,
    title: String,
    body: String,
    lat: f64,
    lon: f64,
    happened_at: i64,
    publish_now: bool,
    /// Moment où le post devient (ou est devenu) visible sur le site.
    public_at: i64,
    public: bool,
    created_at: i64,
    updated_at: i64,
    photos: Vec<PhotoOut>,
}

#[derive(sqlx::FromRow)]
struct PostRow {
    id: i64,
    client_id: String,
    username: String,
    display_name: String,
    title: String,
    body: String,
    lat: f64,
    lon: f64,
    happened_at: i64,
    publish_now: bool,
    created_at: i64,
    updated_at: i64,
}

const POST_SELECT: &str = "SELECT p.id, p.client_id, u.username, u.display_name, p.title, p.body,
           p.lat, p.lon, p.happened_at, p.publish_now, p.created_at, p.updated_at
    FROM posts p JOIN users u ON u.id = p.user_id";

/// Photos des posts donnés, dans l'ordre choisi par l'auteur.
async fn photos_of(db: &SqlitePool, post_ids: &[i64]) -> sqlx::Result<Vec<PhotoRow>> {
    if post_ids.is_empty() {
        return Ok(Vec::new());
    }
    let ids = post_ids
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",");
    // Les identifiants sont des entiers : pas d'injection possible.
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {PHOTO_COLUMNS} FROM photos WHERE post_id IN ({ids}) ORDER BY position, id"
    )))
    .fetch_all(db)
    .await
}

fn public_at(row: &PostRow, delay_ms: i64) -> i64 {
    if row.publish_now {
        row.created_at
    } else {
        row.happened_at + delay_ms
    }
}

async fn posts_out(state: &AppState, rows: Vec<PostRow>) -> AppResult<Vec<PostOut>> {
    let delay_ms = settings::public_delay_hours(state).await? * 3_600_000;
    let now = now_ms();
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let mut all_photos = photos_of(&state.db, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|r| {
            let photos = all_photos
                .extract_if(.., |p| p.post_id == Some(r.id))
                .map(PhotoOut::from)
                .collect();
            let public_at = public_at(&r, delay_ms);
            PostOut {
                id: r.id,
                client_id: r.client_id,
                author: Author {
                    username: r.username,
                    display_name: r.display_name,
                },
                title: r.title,
                body: r.body,
                lat: r.lat,
                lon: r.lon,
                happened_at: r.happened_at,
                publish_now: r.publish_now,
                public: r.publish_now || public_at <= now,
                public_at,
                created_at: r.created_at,
                updated_at: r.updated_at,
                photos,
            }
        })
        .collect())
}

async fn list_posts(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let rows: Vec<PostRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{POST_SELECT} ORDER BY p.happened_at DESC, p.id DESC"
    )))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "posts": posts_out(&state, rows).await? })))
}

fn validate_post(p: &PostIn) -> Result<(), String> {
    if !valid_client_id(&p.client_id) {
        return Err("invalid client_id".into());
    }
    if p.title.chars().count() > MAX_TITLE_CHARS {
        return Err(format!("title longer than {MAX_TITLE_CHARS} characters"));
    }
    if p.body.chars().count() > MAX_BODY_CHARS {
        return Err(format!("body longer than {MAX_BODY_CHARS} characters"));
    }
    if p.title.trim().is_empty() && p.body.trim().is_empty() && p.photos.is_empty() {
        return Err("empty post".into());
    }
    if !(-90.0..=90.0).contains(&p.lat) || !(-180.0..=180.0).contains(&p.lon) {
        return Err("invalid coordinates".into());
    }
    if p.happened_at < 1_704_067_200_000 || p.happened_at > now_ms() + 24 * 3_600_000 {
        return Err("invalid happened_at".into());
    }
    if p.photos.len() > MAX_PHOTOS_PER_POST {
        return Err(format!("at most {MAX_PHOTOS_PER_POST} photos per post"));
    }
    if p.photos
        .iter()
        .any(|ph| ph.caption.chars().count() > MAX_CAPTION_CHARS)
    {
        return Err(format!(
            "caption longer than {MAX_CAPTION_CHARS} characters"
        ));
    }
    Ok(())
}

async fn upsert_post(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(p): Json<PostIn>,
) -> AppResult<Json<PostOut>> {
    auth.require_author()?;
    validate_post(&p).map_err(AppError::BadRequest)?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;

    let existing: Option<i64> = sqlx::query_scalar("SELECT id FROM posts WHERE client_id = ?")
        .bind(&p.client_id)
        .fetch_optional(&mut *tx)
        .await?;
    let id = match existing {
        // Les deux auteurs peuvent corriger les posts l'un de l'autre.
        Some(id) => {
            sqlx::query(
                "UPDATE posts SET title = ?, body = ?, lat = ?, lon = ?, happened_at = ?,
                        publish_now = ?, updated_at = ?
                 WHERE id = ?",
            )
            .bind(p.title.trim())
            .bind(&p.body)
            .bind(p.lat)
            .bind(p.lon)
            .bind(p.happened_at)
            .bind(p.publish_now)
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            id
        }
        None => {
            sqlx::query_scalar(
                "INSERT INTO posts (client_id, user_id, title, body, lat, lon, happened_at,
                                publish_now, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
            )
            .bind(&p.client_id)
            .bind(auth.user.id)
            .bind(p.title.trim())
            .bind(&p.body)
            .bind(p.lat)
            .bind(p.lon)
            .bind(p.happened_at)
            .bind(p.publish_now)
            .bind(now)
            .bind(now)
            .fetch_one(&mut *tx)
            .await?
        }
    };

    // Photos : rattache celles de la liste, dans l'ordre, et détache les autres.
    sqlx::query("UPDATE photos SET post_id = NULL WHERE post_id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for (position, photo) in p.photos.iter().enumerate() {
        let updated =
            sqlx::query("UPDATE photos SET post_id = ?, position = ?, caption = ? WHERE id = ?")
                .bind(id)
                .bind(position as i64)
                .bind(photo.caption.trim())
                .bind(photo.id)
                .execute(&mut *tx)
                .await?;
        if updated.rows_affected() == 0 {
            return Err(AppError::BadRequest(format!("unknown photo {}", photo.id)));
        }
    }
    tx.commit().await?;
    state.track_cache.clear();
    tracing::info!(user = auth.user.username, id, "post saved");

    let row: PostRow = sqlx::query_as(sqlx::AssertSqlSafe(format!("{POST_SELECT} WHERE p.id = ?")))
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    let mut out = posts_out(&state, vec![row]).await?;
    Ok(Json(out.remove(0)))
}

async fn delete_post(
    State(state): State<AppState>,
    auth: AuthUser,
    UrlPath(id): UrlPath<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    let deleted = sqlx::query("DELETE FROM posts WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    if deleted.rows_affected() == 0 {
        return Err(AppError::NotFound);
    }
    state.track_cache.clear();
    tracing::info!(user = auth.user.username, id, "post deleted");
    // Ses photos, détachées, seront effacées par le nettoyage quotidien.
    Ok(StatusCode::NO_CONTENT)
}

/// Efface les photos rattachées à aucun post depuis plus d'une semaine
/// (envois abandonnés, posts supprimés).
pub async fn cleanup_orphan_photos(db: &SqlitePool, media_dir: &Path) -> anyhow::Result<usize> {
    let cutoff = now_ms() - 7 * 24 * 3_600_000;
    let orphans: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, file FROM photos WHERE post_id IS NULL AND created_at < ?")
            .bind(cutoff)
            .fetch_all(db)
            .await?;
    let mut removed = 0;
    for (id, file) in orphans {
        let deleted = sqlx::query("DELETE FROM photos WHERE id = ? AND post_id IS NULL")
            .bind(id)
            .execute(db)
            .await?;
        if deleted.rows_affected() > 0 {
            let dir = media_dir.to_path_buf();
            tokio::task::spawn_blocking(move || photos::remove(&dir, &file)).await?;
            removed += 1;
        }
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// Site public

/// Condition SQL « visible sur le site » (un paramètre : la date limite).
const VISIBLE: &str = "(p.publish_now = 1 OR p.happened_at <= ?)";

async fn public_cutoff(state: &AppState) -> anyhow::Result<i64> {
    Ok(now_ms() - settings::public_delay_hours(state).await? * 3_600_000)
}

/// Post tel qu'affiché sur le site.
#[derive(Serialize)]
pub struct PublicPost {
    pub id: i64,
    pub title: String,
    pub html: String,
    pub excerpt: String,
    pub author: String,
    pub lat: f64,
    pub lon: f64,
    pub happened_at: i64,
    pub photos: Vec<PhotoOut>,
}

/// Le post est-il visible sur le site ?
/// Nombre de posts publics, et de photos et vidéos qu'ils contiennent.
pub async fn public_counts(state: &AppState) -> anyhow::Result<(i64, i64, i64)> {
    let cutoff = public_cutoff(state).await?;
    let posts: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT COUNT(*) FROM posts p WHERE {VISIBLE}"
    )))
    .bind(cutoff)
    .fetch_one(&state.db)
    .await?;
    let (photos, videos): (i64, i64) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT COALESCE(SUM(m.kind = 'photo'), 0), COALESCE(SUM(m.kind = 'video'), 0)
         FROM photos m JOIN posts p ON p.id = m.post_id WHERE {VISIBLE}"
    )))
    .bind(cutoff)
    .fetch_one(&state.db)
    .await?;
    Ok((posts, photos, videos))
}

pub async fn is_public(state: &AppState, id: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT EXISTS(SELECT 1 FROM posts p WHERE p.id = ? AND {VISIBLE})"
    )))
    .bind(id)
    .bind(public_cutoff(state).await?)
    .fetch_one(&state.db)
    .await?)
}

pub async fn load_public_post(state: &AppState, id: i64) -> anyhow::Result<Option<PublicPost>> {
    let row: Option<PostRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{POST_SELECT} WHERE p.id = ? AND {VISIBLE}"
    )))
    .bind(id)
    .bind(public_cutoff(state).await?)
    .fetch_optional(&state.db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let photos = photos_of(&state.db, &[row.id])
        .await?
        .into_iter()
        .map(PhotoOut::from)
        .collect();
    Ok(Some(PublicPost {
        id: row.id,
        html: markdown::to_html(&row.body),
        excerpt: markdown::excerpt(&row.body, 200),
        title: row.title,
        author: row.display_name,
        lat: row.lat,
        lon: row.lon,
        happened_at: row.happened_at,
        photos,
    }))
}

async fn public_post(
    State(state): State<AppState>,
    UrlPath(id): UrlPath<i64>,
) -> AppResult<Response> {
    let post = load_public_post(&state, id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(([(CACHE_CONTROL, "public, max-age=60")], Json(post)).into_response())
}

/// Tous les posts visibles, en GeoJSON, pour les marqueurs de la carte.
async fn public_posts(State(state): State<AppState>) -> AppResult<Response> {
    let rows: Vec<PostRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{POST_SELECT} WHERE {VISIBLE} ORDER BY p.happened_at"
    )))
    .bind(public_cutoff(&state).await?)
    .fetch_all(&state.db)
    .await?;
    let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
    let photos = photos_of(&state.db, &ids).await?;
    let features: Vec<Value> = rows
        .iter()
        .map(|r| {
            let mine: Vec<&PhotoRow> = photos.iter().filter(|p| p.post_id == Some(r.id)).collect();
            json!({
                "type": "Feature",
                "geometry": { "type": "Point", "coordinates": [r.lon, r.lat] },
                "properties": {
                    "id": r.id,
                    "title": r.title,
                    "excerpt": markdown::excerpt(&r.body, 120),
                    "happened_at": r.happened_at,
                    "thumb": mine.first().map(|p| photos::thumb_url(&p.file)),
                    "photo_count": mine.len(),
                    "has_video": mine.iter().any(|p| p.kind == "video"),
                },
            })
        })
        .collect();
    Ok((
        [(CACHE_CONTROL, "public, max-age=60")],
        Json(json!({ "type": "FeatureCollection", "features": features })),
    )
        .into_response())
}

/// Fichiers photo et vidéo. Leurs noms sont aléatoires (128 bits) :
/// impossible de deviner celui d'un post pas encore publié. Les requêtes
/// partielles (Range) sont acceptées : indispensable pour avancer dans une
/// vidéo, et exigé par Safari.
async fn media(
    State(state): State<AppState>,
    UrlPath(file): UrlPath<String>,
    req: axum::extract::Request,
) -> Response {
    if !photos::is_valid_file_name(&file) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let path = state.config.media_dir().join(&file);
    let Ok(res) = tower_http::services::ServeFile::new(path)
        .oneshot(req)
        .await;
    let mut res = res.map(axum::body::Body::new);
    if res.status().is_success() || res.status() == StatusCode::PARTIAL_CONTENT {
        res.headers_mut().insert(
            CACHE_CONTROL,
            axum::http::HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
    }
    res
}
