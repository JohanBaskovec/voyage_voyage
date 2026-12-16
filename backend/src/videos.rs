//! Vidéos courtes, envoyées par morceaux.
//!
//! L'appli compresse la vidéo (720p), puis :
//! 1. `GET  /api/v1/videos/{client_id}` : combien d'octets le serveur a déjà ;
//! 2. `PUT  /api/v1/videos/{client_id}?offset=N` : un morceau (16 Mo maximum),
//!    à partir de l'octet N ; après une coupure, on reprend là où on en était ;
//! 3. `POST /api/v1/videos/{client_id}/finish?duration_ms=…` avec l'image
//!    d'aperçu en JPEG : la vidéo rejoint les photos, prête à être citée
//!    dans un post.
//!
//! Les morceaux contournent aussi la limite de 100 Mo par requête de
//! Cloudflare.

use std::io::Write;
use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::AppState;
use crate::auth::AuthUser;
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::photos::{self, InvalidImage};
use crate::posts::{PhotoOut, photo_by_client_id, valid_client_id};

/// Taille maximale d'une vidéo (après compression sur le téléphone).
pub const MAX_VIDEO_BYTES: u64 = 500 * 1024 * 1024;
/// Taille maximale d'un morceau.
pub const MAX_CHUNK_BYTES: usize = 16 * 1024 * 1024;

pub fn api_router() -> Router<AppState> {
    Router::new()
        .route(
            "/videos/{client_id}",
            get(status)
                .put(put_chunk)
                .layer(DefaultBodyLimit::max(MAX_CHUNK_BYTES)),
        )
        .route(
            "/videos/{client_id}/finish",
            post(finish).layer(DefaultBodyLimit::max(photos::MAX_UPLOAD_BYTES)),
        )
}

fn part_path(state: &AppState, client_id: &str) -> PathBuf {
    state.config.upload_dir().join(format!("{client_id}.part"))
}

fn received(state: &AppState, client_id: &str) -> u64 {
    std::fs::metadata(part_path(state, client_id))
        .map(|m| m.len())
        .unwrap_or(0)
}

fn check(auth: &AuthUser, client_id: &str) -> AppResult<()> {
    auth.require_author()?;
    if !valid_client_id(client_id) {
        return Err(AppError::BadRequest("invalid client_id".into()));
    }
    Ok(())
}

/// Réponse commune : la vidéo est complète (avec sa fiche) ou non.
async fn status_response(state: &AppState, client_id: &str) -> AppResult<Response> {
    if let Some(row) = photo_by_client_id(&state.db, client_id).await? {
        let video: PhotoOut = row.into();
        return Ok(
            Json(json!({ "complete": true, "received": 0, "video": video })).into_response(),
        );
    }
    Ok(Json(json!({ "complete": false, "received": received(state, client_id) })).into_response())
}

async fn status(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(client_id): Path<String>,
) -> AppResult<Response> {
    check(&auth, &client_id)?;
    status_response(&state, &client_id).await
}

#[derive(Deserialize)]
struct ChunkQuery {
    offset: u64,
}

async fn put_chunk(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(client_id): Path<String>,
    Query(q): Query<ChunkQuery>,
    body: Bytes,
) -> AppResult<Response> {
    check(&auth, &client_id)?;
    let _guard = state.upload_lock.lock().await;
    if photo_by_client_id(&state.db, &client_id).await?.is_some() {
        return status_response(&state, &client_id).await;
    }
    let current = received(&state, &client_id);
    if q.offset != current {
        // Morceau déjà reçu, ou trou : l'appli reprend à partir de `received`.
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({ "error": "offset mismatch", "received": current })),
        )
            .into_response());
    }
    if current + body.len() as u64 > MAX_VIDEO_BYTES {
        return Err(AppError::BadRequest("video too large".into()));
    }
    let path = part_path(&state, &client_id);
    let dir = state.config.upload_dir();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(&body)?;
        file.sync_data()
    })
    .await?
    .map_err(anyhow::Error::from)?;
    status_response(&state, &client_id).await
}

#[derive(Deserialize)]
struct FinishQuery {
    duration_ms: Option<i64>,
}

/// Les fichiers MP4 commencent par une boîte « ftyp ».
fn looks_like_mp4(path: &std::path::Path) -> bool {
    let mut header = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut header))
        .is_ok()
        && &header[4..8] == b"ftyp"
}

async fn finish(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(client_id): Path<String>,
    Query(q): Query<FinishQuery>,
    poster: Bytes,
) -> AppResult<Json<PhotoOut>> {
    check(&auth, &client_id)?;
    let _guard = state.upload_lock.lock().await;
    if let Some(row) = photo_by_client_id(&state.db, &client_id).await? {
        return Ok(Json(row.into()));
    }
    let part = part_path(&state, &client_id);
    if !part.exists() {
        return Err(AppError::BadRequest("nothing uploaded".into()));
    }
    if !looks_like_mp4(&part) {
        let _ = std::fs::remove_file(&part);
        return Err(AppError::BadRequest("not an MP4 video".into()));
    }
    let processed = tokio::task::spawn_blocking(move || photos::process(&poster))
        .await?
        .map_err(|InvalidImage(msg)| AppError::BadRequest(format!("poster: {msg}")))?;
    let (width, height) = (processed.width, processed.height);
    let name = photos::random_name()?;
    let dir = state.config.media_dir();
    {
        let (dir, name, part) = (dir.clone(), name.clone(), part.clone());
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            photos::save(&dir, &name, &processed)?;
            std::fs::rename(&part, photos::video_path(&dir, &name))?;
            Ok(())
        })
        .await??;
    }
    sqlx::query(
        "INSERT INTO photos (client_id, user_id, kind, duration_ms, file, width, height, created_at)
         VALUES (?, ?, 'video', ?, ?, ?, ?, ?)",
    )
    .bind(&client_id)
    .bind(auth.user.id)
    .bind(q.duration_ms.filter(|d| *d > 0))
    .bind(&name)
    .bind(i64::from(width))
    .bind(i64::from(height))
    .bind(now_ms())
    .execute(&state.db)
    .await?;
    tracing::info!(user = auth.user.username, file = name, "video received");
    let row = photo_by_client_id(&state.db, &client_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("video disappeared"))?;
    Ok(Json(row.into()))
}

/// Efface les envois de vidéo abandonnés depuis plus d'une semaine.
pub fn cleanup_stale_uploads(dir: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let week = std::time::Duration::from_secs(7 * 24 * 3600);
    entries
        .flatten()
        .filter(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > week))
        })
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}
