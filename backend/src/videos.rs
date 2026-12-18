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

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path as FsPath, PathBuf};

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

async fn received(path: PathBuf) -> u64 {
    tokio::task::spawn_blocking(move || std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
        .await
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
    let n = received(part_path(state, client_id)).await;
    Ok(Json(json!({ "complete": false, "received": n })).into_response())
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
    let path = part_path(&state, &client_id);
    let current = received(path.clone()).await;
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
fn looks_like_mp4(path: &FsPath) -> bool {
    let mut header = [0u8; 8];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut header))
        .is_ok()
        && &header[4..8] == b"ftyp"
}

/// Efface sur place les métadonnées (position GPS `©xyz`, modèle du téléphone,
/// dates de création) d'un fichier MP4, sans déplacer aucun bloc de données :
/// les boîtes `udta` et `meta` deviennent des boîtes `free` remplies de zéros
/// et les horodatages `mvhd`/`tkhd`/`mdhd` sont mis à zéro.
pub fn strip_mp4_metadata(path: &FsPath) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;
    let len = file.metadata()?.len();
    scrub_boxes(&mut file, 0, len, 0)
}

fn scrub_boxes(file: &mut std::fs::File, mut pos: u64, end: u64, depth: u8) -> std::io::Result<()> {
    if depth > 8 {
        return Ok(());
    }
    while end.saturating_sub(pos) >= 8 {
        file.seek(SeekFrom::Start(pos))?;
        let mut header = [0u8; 8];
        if file.read_exact(&mut header).is_err() {
            break;
        }
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let kind = [header[4], header[5], header[6], header[7]];
        let (box_size, header_len) = match size32 {
            0 => (end - pos, 8u64),
            1 => {
                if end.saturating_sub(pos) < 16 {
                    break;
                }
                let mut ext = [0u8; 8];
                file.read_exact(&mut ext)?;
                (u64::from_be_bytes(ext), 16u64)
            }
            n => (u64::from(n), 8u64),
        };
        let Some(body_end) = pos.checked_add(box_size) else {
            break;
        };
        if box_size < header_len || body_end > end {
            break;
        }
        let body_start = pos + header_len;

        match &kind {
            b"udta" | b"meta" => {
                // Remplace la boîte par une boîte `free` de même taille, remplie de zéros.
                file.seek(SeekFrom::Start(pos + 4))?;
                file.write_all(b"free")?;
                zero_range(file, body_start, body_end)?;
            }
            b"mvhd" | b"tkhd" | b"mdhd" => {
                // FullBox : 1 octet version + 3 octets flags, puis creation_time & modification_time.
                if body_end.saturating_sub(body_start) >= 12 {
                    file.seek(SeekFrom::Start(body_start))?;
                    let mut version = [0u8; 1];
                    file.read_exact(&mut version)?;
                    let ts_len: u64 = if version[0] == 1 { 16 } else { 8 };
                    if body_end.saturating_sub(body_start) >= 4 + ts_len {
                        zero_range(file, body_start + 4, body_start + 4 + ts_len)?;
                    }
                }
            }
            b"moov" | b"trak" | b"mdia" => {
                scrub_boxes(file, body_start, body_end, depth + 1)?;
            }
            _ => {}
        }
        pos = body_end;
    }
    Ok(())
}

fn zero_range(file: &mut std::fs::File, start: u64, end: u64) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(start))?;
    let zeros = [0u8; 8192];
    let mut left = end - start;
    while left > 0 {
        let n = (left as usize).min(zeros.len());
        file.write_all(&zeros[..n])?;
        left -= n as u64;
    }
    Ok(())
}

async fn finish(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(client_id): Path<String>,
    Query(q): Query<FinishQuery>,
    poster: Bytes,
) -> AppResult<Json<PhotoOut>> {
    check(&auth, &client_id)?;
    // Décode l'image d'aperçu hors verrou d'upload pour ne pas bloquer les autres morceaux.
    let processed = {
        let _permit = state
            .photo_semaphore
            .acquire()
            .await
            .map_err(|e| anyhow::anyhow!("photo semaphore closed: {e}"))?;
        tokio::task::spawn_blocking(move || photos::process(&poster))
            .await?
            .map_err(|InvalidImage(msg)| AppError::BadRequest(format!("poster: {msg}")))?
    };

    let _guard = state.upload_lock.lock().await;
    if let Some(row) = photo_by_client_id(&state.db, &client_id).await? {
        return Ok(Json(row.into()));
    }
    let part = part_path(&state, &client_id);
    let check_part = part.clone();
    let valid_part = tokio::task::spawn_blocking(move || -> Result<(), &'static str> {
        if !check_part.exists() {
            return Err("nothing uploaded");
        }
        if !looks_like_mp4(&check_part) {
            let _ = std::fs::remove_file(&check_part);
            return Err("not an MP4 video");
        }
        Ok(())
    })
    .await?;
    if let Err(msg) = valid_part {
        return Err(AppError::BadRequest(msg.into()));
    }

    let (width, height) = (processed.width, processed.height);
    let name = photos::random_name()?;
    let dir = state.config.media_dir();
    {
        let (dir, name, part) = (dir.clone(), name.clone(), part.clone());
        tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
            if let Err(err) = strip_mp4_metadata(&part) {
                tracing::warn!("mp4 metadata scrub skipped: {err}");
            }
            photos::save(&dir, &name, &processed)?;
            let dest = photos::video_path(&dir, &name);
            if let Err(err) = std::fs::rename(&part, &dest) {
                photos::remove(&dir, &name);
                return Err(err.into());
            }
            Ok(())
        })
        .await??;
    }

    let insert = sqlx::query(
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
    .await;
    if let Err(err) = insert {
        // Si l'insertion SQLite échoue, on remet .part en place et on nettoie les fichiers créés.
        let (dir, name, part) = (dir.clone(), name.clone(), part.clone());
        let _ = tokio::task::spawn_blocking(move || {
            let _ = std::fs::rename(photos::video_path(&dir, &name), &part);
            photos::remove(&dir, &name);
        })
        .await;
        return Err(err.into());
    }

    tracing::info!(user = auth.user.username, file = name, "video received");
    let row = photo_by_client_id(&state.db, &client_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("video disappeared"))?;
    Ok(Json(row.into()))
}

/// Efface les envois de vidéo abandonnés depuis plus d'une semaine.
pub fn cleanup_stale_uploads(dir: &FsPath) -> usize {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = ((8 + payload.len()) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn strip_mp4_metadata_removes_gps_and_timestamps_in_place() {
        let dir = std::env::temp_dir().join(format!("voyage-mp4-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip.mp4");

        let mut mvhd = vec![0u8; 24];
        mvhd[4..8].copy_from_slice(&0x12345678u32.to_be_bytes());
        mvhd[8..12].copy_from_slice(&0x87654321u32.to_be_bytes());
        let gps = b"\x00\x00\x00\x18\xa9xyz+48.8566+002.3522/";
        let udta = mp4_box(b"udta", gps);
        let meta = mp4_box(b"meta", b"secret-phone-model");
        let mut moov_body = mp4_box(b"mvhd", &mvhd);
        moov_body.extend_from_slice(&udta);
        moov_body.extend_from_slice(&meta);
        let mut mp4 = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00");
        mp4.extend_from_slice(&mp4_box(b"moov", &moov_body));
        mp4.extend_from_slice(&mp4_box(b"mdat", b"video-frames-stay-intact"));
        let orig_len = mp4.len();
        std::fs::write(&path, &mp4).unwrap();

        strip_mp4_metadata(&path).unwrap();
        let after = std::fs::read(&path).unwrap();
        assert_eq!(after.len(), orig_len);
        assert!(looks_like_mp4(&path));
        assert!(!after.windows(8).any(|w| w == b"+48.8566"));
        assert!(!after.windows(18).any(|w| w == b"secret-phone-model"));
        assert!(after.windows(24).any(|w| w == b"video-frames-stay-intact"));
        // Les horodatages mvhd ont été remis à zéro.
        let mvhd_pos = after.windows(4).position(|w| w == b"mvhd").unwrap();
        assert_eq!(&after[mvhd_pos + 8..mvhd_pos + 16], &[0u8; 8]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strip_mp4_metadata_handles_overflowing_64bit_box() {
        let dir = std::env::temp_dir().join(format!("voyage-mp4-ovf-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bad.mp4");

        // Boîte ftyp valide suivie d'une boîte udta 64 bits dont la taille vaut u64::MAX.
        let mut mp4 = mp4_box(b"ftyp", b"isom\x00\x00\x02\x00");
        mp4.extend_from_slice(&1u32.to_be_bytes());
        mp4.extend_from_slice(b"udta");
        mp4.extend_from_slice(&u64::MAX.to_be_bytes());
        mp4.extend_from_slice(b"payload-unchanged");
        let orig = mp4.clone();
        std::fs::write(&path, &mp4).unwrap();

        strip_mp4_metadata(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), orig);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
