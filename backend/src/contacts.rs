//! Fiches contacts privées, réservées aux auteurs dans l'appli Android.
//!
//! Rien ici n'est exposé sur le site public : chaque route exige un compte
//! auteur, et les photos sont rangées hors de `/media/` (dans `data/contacts`)
//! et servies uniquement derrière authentification avec `Cache-Control: private, no-store`.

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::AppState;
use crate::accounts;
use crate::auth::AuthUser;
use crate::comments::{self, RecentComment};
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::photos::{self, InvalidImage};

const MAX_NAME_CHARS: usize = 80;
const MAX_PHONE_CHARS: usize = 40;
const MAX_EMAIL_CHARS: usize = 120;
const MAX_ADDRESS_CHARS: usize = 300;
const MAX_DESCRIPTION_CHARS: usize = 2000;
const MAX_CONTACT_COMMENTS: i64 = 200;

pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/contacts", get(list_contacts).post(create_contact))
        .route(
            "/contacts/{id}",
            get(get_contact).put(update_contact).delete(delete_contact),
        )
        .route("/contacts/{id}/shared", post(set_shared))
        .route("/contacts/{id}/invitation", post(regenerate_invitation))
        .route(
            "/contacts/{id}/photo",
            get(get_photo)
                .put(upload_photo)
                .delete(delete_photo)
                .layer(DefaultBodyLimit::max(photos::MAX_AVATAR_UPLOAD_BYTES)),
        )
}

fn bad(code: &str) -> AppError {
    AppError::BadRequest(code.to_owned())
}

fn clean_single_line(value: &str, max_chars: usize, err_code: &str) -> AppResult<String> {
    let cleaned = value.trim();
    if cleaned.chars().count() > max_chars {
        return Err(bad(err_code));
    }
    if cleaned.chars().any(char::is_control) {
        return Err(bad(err_code));
    }
    Ok(cleaned.to_owned())
}

fn clean_multiline(value: &str, max_chars: usize, err_code: &str) -> AppResult<String> {
    let normalized = value.replace("\r\n", "\n");
    let cleaned = normalized.trim();
    if cleaned.chars().count() > max_chars {
        return Err(bad(err_code));
    }
    if cleaned
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(bad(err_code));
    }
    Ok(cleaned.to_owned())
}

struct CleanedContact {
    name: String,
    phone: String,
    email: String,
    address: String,
    description: String,
}

#[derive(Deserialize)]
struct ContactIn {
    name: String,
    #[serde(default)]
    phone: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    description: String,
}

fn validate_contact(req: &ContactIn) -> AppResult<CleanedContact> {
    let name = clean_single_line(&req.name, MAX_NAME_CHARS, "invalid_name")?;
    if name.is_empty() {
        return Err(bad("name_required"));
    }
    let phone = clean_single_line(&req.phone, MAX_PHONE_CHARS, "invalid_phone")?;
    let email = clean_single_line(&req.email, MAX_EMAIL_CHARS, "invalid_email")?;
    let address = clean_multiline(&req.address, MAX_ADDRESS_CHARS, "invalid_address")?;
    let description = clean_multiline(
        &req.description,
        MAX_DESCRIPTION_CHARS,
        "invalid_description",
    )?;
    Ok(CleanedContact {
        name,
        phone,
        email,
        address,
        description,
    })
}

#[derive(sqlx::FromRow)]
struct ContactRow {
    id: i64,
    name: String,
    phone: String,
    email: String,
    address: String,
    description: String,
    photo_file: Option<String>,
    invitation_id: Option<i64>,
    invite_token: Option<String>,
    invite_created_at: Option<i64>,
    invite_expires_at: Option<i64>,
    invite_shared_at: Option<i64>,
    invite_clicked_at: Option<i64>,
    invite_used_at: Option<i64>,
    invite_revoked_at: Option<i64>,
    user_id: Option<i64>,
    visitor_username: Option<String>,
    visitor_display_name: Option<String>,
    visitor_disabled_at: Option<i64>,
    visitor_last_seen_at: Option<i64>,
    comment_count: i64,
    message_count: i64,
    unread_messages: i64,
    created_at: i64,
    updated_at: i64,
}

const CONTACT_SELECT: &str = "
    SELECT c.id, c.name, c.phone, c.email, c.address, c.description, c.photo_file,
           c.invitation_id, c.invite_token,
           i.created_at AS invite_created_at,
           i.expires_at AS invite_expires_at,
           i.shared_at  AS invite_shared_at,
           i.clicked_at AS invite_clicked_at,
           i.used_at    AS invite_used_at,
           i.revoked_at AS invite_revoked_at,
           c.user_id,
           u.username     AS visitor_username,
           u.display_name AS visitor_display_name,
           u.disabled_at  AS visitor_disabled_at,
           (SELECT MAX(last_used_at) FROM devices WHERE user_id = u.id) AS visitor_last_seen_at,
           CASE WHEN u.id IS NULL THEN 0
                ELSE (SELECT COUNT(*) FROM comments WHERE user_id = u.id) END AS comment_count,
           CASE WHEN u.id IS NULL THEN 0
                ELSE (SELECT COUNT(*) FROM messages WHERE visitor_id = u.id) END AS message_count,
           CASE WHEN u.id IS NULL THEN 0
                ELSE (SELECT COUNT(*) FROM messages
                      WHERE visitor_id = u.id AND sender_id = visitor_id AND read_at IS NULL)
           END AS unread_messages,
           c.created_at, c.updated_at
    FROM contacts c
    LEFT JOIN invitations i ON i.id = c.invitation_id
    LEFT JOIN users u ON u.id = c.user_id";

#[derive(Serialize)]
struct ContactOut {
    id: i64,
    name: String,
    phone: String,
    email: String,
    address: String,
    description: String,
    has_photo: bool,
    photo_url: Option<String>,
    /// Statut de l'invitation : `pending`, `shared`, `clicked`, `joined`, `expired`, `revoked`, ou `none`.
    invite_status: &'static str,
    /// Lien d'invitation (uniquement tant que l'invitation est valide et non utilisée).
    invite_url: Option<String>,
    invite_created_at: Option<i64>,
    invite_expires_at: Option<i64>,
    shared_at: Option<i64>,
    clicked_at: Option<i64>,
    used_at: Option<i64>,
    revoked_at: Option<i64>,
    user_id: Option<i64>,
    visitor_username: Option<String>,
    visitor_display_name: Option<String>,
    visitor_blocked: bool,
    visitor_last_seen_at: Option<i64>,
    /// Vrai si le lien a été utilisé pour créer un compte qui a ensuite été supprimé.
    account_deleted: bool,
    comment_count: i64,
    message_count: i64,
    unread_messages: i64,
    created_at: i64,
    updated_at: i64,
}

#[derive(Serialize)]
struct ContactDetailOut {
    #[serde(flatten)]
    contact: ContactOut,
    comments: Vec<RecentComment>,
}

fn invite_status(r: &ContactRow, now: i64) -> &'static str {
    if r.user_id.is_some() || r.invite_used_at.is_some() {
        "joined"
    } else if r.invitation_id.is_none() {
        "none"
    } else if r.invite_revoked_at.is_some() {
        "revoked"
    } else if r.invite_expires_at.is_some_and(|exp| exp <= now) {
        "expired"
    } else if r.invite_clicked_at.is_some() {
        "clicked"
    } else if r.invite_shared_at.is_some() {
        "shared"
    } else {
        "pending"
    }
}

fn to_out(r: ContactRow, base_url: &str, now: i64) -> ContactOut {
    let status = invite_status(&r, now);
    let url = if matches!(status, "pending" | "shared" | "clicked") {
        r.invite_token
            .as_deref()
            .filter(|t| !t.is_empty())
            .map(|t| accounts::invite_url(base_url, t))
    } else {
        None
    };
    let has_photo = r.photo_file.is_some();
    let photo_url =
        has_photo.then(|| format!("/api/v1/contacts/{}/photo?v={}", r.id, r.updated_at));
    let account_deleted = r.invite_used_at.is_some() && r.user_id.is_none();
    ContactOut {
        id: r.id,
        name: r.name,
        phone: r.phone,
        email: r.email,
        address: r.address,
        description: r.description,
        has_photo,
        photo_url,
        invite_status: status,
        invite_url: url,
        invite_created_at: r.invite_created_at,
        invite_expires_at: r.invite_expires_at,
        shared_at: r.invite_shared_at,
        clicked_at: r.invite_clicked_at,
        used_at: r.invite_used_at,
        revoked_at: r.invite_revoked_at,
        user_id: r.user_id,
        visitor_username: r.visitor_username,
        visitor_display_name: r.visitor_display_name,
        visitor_blocked: r.visitor_disabled_at.is_some(),
        visitor_last_seen_at: r.visitor_last_seen_at,
        account_deleted,
        comment_count: r.comment_count,
        message_count: r.message_count,
        unread_messages: r.unread_messages,
        created_at: r.created_at,
        updated_at: r.updated_at,
    }
}

async fn fetch_row(db: &SqlitePool, id: i64) -> AppResult<ContactRow> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{CONTACT_SELECT} WHERE c.id = ?"
    )))
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(AppError::NotFound)
}

async fn fetch_detail(state: &AppState, id: i64) -> AppResult<ContactDetailOut> {
    let row = fetch_row(&state.db, id).await?;
    let comments = match row.user_id {
        Some(uid) => comments::comments_by_user(&state.db, uid, MAX_CONTACT_COMMENTS).await?,
        None => Vec::new(),
    };
    Ok(ContactDetailOut {
        contact: to_out(row, &state.config.base_url, now_ms()),
        comments,
    })
}

async fn list_contacts(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let rows: Vec<ContactRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{CONTACT_SELECT} ORDER BY c.name COLLATE NOCASE, c.id"
    )))
    .fetch_all(&state.db)
    .await?;
    let now = now_ms();
    let contacts: Vec<ContactOut> = rows
        .into_iter()
        .map(|r| to_out(r, &state.config.base_url, now))
        .collect();
    Ok(Json(json!({ "contacts": contacts })))
}

async fn get_contact(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<ContactDetailOut>> {
    auth.require_author()?;
    Ok(Json(fetch_detail(&state, id).await?))
}

async fn create_contact(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ContactIn>,
) -> AppResult<(StatusCode, Json<ContactDetailOut>)> {
    auth.require_author()?;
    let data = validate_contact(&req)?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let (inv_id, token, _url, _expires) = accounts::create_invite_tx(
        &mut tx,
        &state.config.base_url,
        auth.user.id,
        &data.name,
        now,
    )
    .await?;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO contacts (name, phone, email, address, description, invitation_id, invite_token, created_by, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(&data.name)
    .bind(&data.phone)
    .bind(&data.email)
    .bind(&data.address)
    .bind(&data.description)
    .bind(inv_id)
    .bind(&token)
    .bind(auth.user.id)
    .bind(now)
    .bind(now)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(by = auth.user.username, contact_id = id, "contact created");
    Ok((StatusCode::CREATED, Json(fetch_detail(&state, id).await?)))
}

async fn update_contact(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(req): Json<ContactIn>,
) -> AppResult<Json<ContactDetailOut>> {
    auth.require_author()?;
    let data = validate_contact(&req)?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let inv_id: Option<Option<i64>> =
        sqlx::query_scalar("SELECT invitation_id FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(inv_id) = inv_id else {
        return Err(AppError::NotFound);
    };
    sqlx::query(
        "UPDATE contacts SET name = ?, phone = ?, email = ?, address = ?, description = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&data.name)
    .bind(&data.phone)
    .bind(&data.email)
    .bind(&data.address)
    .bind(&data.description)
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    if let Some(inv_id) = inv_id {
        let note: String = data.name.chars().take(80).collect();
        sqlx::query("UPDATE invitations SET note = ? WHERE id = ? AND used_at IS NULL")
            .bind(note)
            .bind(inv_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(Json(fetch_detail(&state, id).await?))
}

async fn delete_contact(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let found: Option<(Option<String>, Option<i64>)> =
        sqlx::query_as("SELECT photo_file, invitation_id FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((photo_file, invitation_id)) = found else {
        return Err(AppError::NotFound);
    };
    sqlx::query("DELETE FROM contacts WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if let Some(inv_id) = invitation_id {
        sqlx::query(
            "UPDATE invitations SET revoked_at = ? WHERE id = ? AND used_at IS NULL AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(inv_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    if let Some(file) = photo_file {
        photos::remove_avatar(&state.config.contacts_dir(), &file);
    }
    tracing::info!(by = auth.user.username, contact_id = id, "contact deleted");
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct SharedIn {
    shared: bool,
}

async fn set_shared(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    Json(req): Json<SharedIn>,
) -> AppResult<Json<ContactOut>> {
    auth.require_author()?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let found: Option<(Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT invitation_id, user_id FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((invitation_id, user_id)) = found else {
        return Err(AppError::NotFound);
    };
    if user_id.is_none()
        && let Some(inv_id) = invitation_id
    {
        if req.shared {
            sqlx::query(
                "UPDATE invitations SET shared_at = COALESCE(shared_at, ?)
                 WHERE id = ? AND used_at IS NULL AND revoked_at IS NULL",
            )
            .bind(now)
            .bind(inv_id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query(
                "UPDATE invitations SET shared_at = NULL
                 WHERE id = ? AND used_at IS NULL AND revoked_at IS NULL",
            )
            .bind(inv_id)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("UPDATE contacts SET updated_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    let row = fetch_row(&state.db, id).await?;
    Ok(Json(to_out(row, &state.config.base_url, now_ms())))
}

/// Régénère un nouveau lien d'invitation pour un contact qui n'a pas encore créé de compte.
async fn regenerate_invitation(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<ContactDetailOut>> {
    auth.require_author()?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let found: Option<(String, Option<i64>, Option<i64>)> =
        sqlx::query_as("SELECT name, invitation_id, user_id FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some((name, old_inv_id, user_id)) = found else {
        return Err(AppError::NotFound);
    };
    if user_id.is_some() {
        return Err(bad("already_joined"));
    }
    if let Some(old_id) = old_inv_id {
        sqlx::query(
            "UPDATE invitations SET revoked_at = ? WHERE id = ? AND used_at IS NULL AND revoked_at IS NULL",
        )
        .bind(now)
        .bind(old_id)
        .execute(&mut *tx)
        .await?;
    }
    let (new_inv_id, token, _url, _expires) =
        accounts::create_invite_tx(&mut tx, &state.config.base_url, auth.user.id, &name, now)
            .await?;
    sqlx::query(
        "UPDATE contacts SET invitation_id = ?, invite_token = ?, updated_at = ? WHERE id = ?",
    )
    .bind(new_inv_id)
    .bind(&token)
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(
        by = auth.user.username,
        contact_id = id,
        "contact invitation regenerated"
    );
    Ok(Json(fetch_detail(&state, id).await?))
}

async fn get_photo(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Response> {
    auth.require_author()?;
    let file: Option<Option<String>> =
        sqlx::query_scalar("SELECT photo_file FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let Some(Some(file)) = file else {
        return Err(AppError::NotFound);
    };
    if !photos::is_valid_avatar_name(&format!("{file}.jpg")) {
        return Err(AppError::NotFound);
    }
    let path = photos::large_path(&state.config.contacts_dir(), &file);
    let data = tokio::fs::read(&path).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            AppError::NotFound
        } else {
            AppError::Internal(e.into())
        }
    })?;
    Ok((
        [
            (CONTENT_TYPE, "image/jpeg"),
            (CACHE_CONTROL, "private, no-store"),
        ],
        data,
    )
        .into_response())
}

async fn upload_photo(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
    body: Bytes,
) -> AppResult<Json<ContactOut>> {
    auth.require_author()?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM contacts WHERE id = ?)")
        .bind(id)
        .fetch_one(&state.db)
        .await?;
    if !exists {
        return Err(AppError::NotFound);
    }
    if body.is_empty() {
        return Err(bad("empty body"));
    }
    if body.len() > photos::MAX_AVATAR_UPLOAD_BYTES {
        return Err(bad("photo too large"));
    }
    let jpeg = {
        let _permit = state
            .photo_semaphore
            .acquire()
            .await
            .map_err(|e| anyhow::anyhow!("photo semaphore closed: {e}"))?;
        tokio::task::spawn_blocking(move || photos::process_avatar(&body))
            .await?
            .map_err(|InvalidImage(msg)| bad(&msg))?
    };
    let name = photos::random_name()?;
    let dir = state.config.contacts_dir();
    let save_name = name.clone();
    tokio::task::spawn_blocking(move || photos::save_avatar(&dir, &save_name, &jpeg)).await??;

    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let old_file: Option<Option<String>> =
        sqlx::query_scalar("SELECT photo_file FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(old_file) = old_file else {
        photos::remove_avatar(&state.config.contacts_dir(), &name);
        return Err(AppError::NotFound);
    };
    sqlx::query("UPDATE contacts SET photo_file = ?, updated_at = ? WHERE id = ?")
        .bind(&name)
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;

    if let Some(old) = old_file {
        photos::remove_avatar(&state.config.contacts_dir(), &old);
    }
    let row = fetch_row(&state.db, id).await?;
    Ok(Json(to_out(row, &state.config.base_url, now_ms())))
}

async fn delete_photo(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let found: Option<Option<String>> =
        sqlx::query_scalar("SELECT photo_file FROM contacts WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(old_file) = found else {
        return Err(AppError::NotFound);
    };
    sqlx::query("UPDATE contacts SET photo_file = NULL, updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if let Some(old) = old_file {
        photos::remove_avatar(&state.config.contacts_dir(), &old);
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_rules() {
        let minimal = ContactIn {
            name: "  Mamie  ".into(),
            phone: "".into(),
            email: "".into(),
            address: "".into(),
            description: "".into(),
        };
        let cleaned = validate_contact(&minimal).unwrap();
        assert_eq!(cleaned.name, "Mamie");
        assert_eq!(cleaned.phone, "");
        assert_eq!(cleaned.email, "");
        assert_eq!(cleaned.address, "");
        assert_eq!(cleaned.description, "");

        let empty_name = ContactIn {
            name: "   ".into(),
            phone: "0600000000".into(),
            email: "".into(),
            address: "".into(),
            description: "".into(),
        };
        assert!(validate_contact(&empty_name).is_err());

        let with_addr = ContactIn {
            name: "Paul".into(),
            phone: "06 12 34 56 78".into(),
            email: "paul@example.fr".into(),
            address: "12 rue des Fleurs\r\n75001 Paris\n".into(),
            description: "  Rencontré sur le chemin\r\nSuper accueil  ".into(),
        };
        let c = validate_contact(&with_addr).unwrap();
        assert_eq!(c.address, "12 rue des Fleurs\n75001 Paris");
        assert_eq!(c.description, "Rencontré sur le chemin\nSuper accueil");

        let ctrl = ContactIn {
            name: "Bad\u{0007}Name".into(),
            phone: "".into(),
            email: "".into(),
            address: "".into(),
            description: "".into(),
        };
        assert!(validate_contact(&ctrl).is_err());

        let bad_desc = ContactIn {
            name: "Paul".into(),
            phone: "".into(),
            email: "".into(),
            address: "".into(),
            description: "ok\u{0007}no".into(),
        };
        assert!(validate_contact(&bad_desc).is_err());
    }
}
