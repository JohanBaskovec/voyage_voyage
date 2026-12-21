//! Comptes invités : liens d'invitation, connexion sur le site (cookie),
//! page « Mon compte », gestion des invités depuis l'appli.
//!
//! Il n'y a pas d'e-mail : un lien à usage unique crée un compte, et un
//! lien du même genre permet de choisir un nouveau mot de passe. C'est
//! vous qui les envoyez (SMS, WhatsApp...) depuis l'appli.

use axum::extract::{Path, State};
use axum::http::header::{CACHE_CONTROL, SET_COOKIE, USER_AGENT};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{self, AuthUser, ClientIp, Role, SESSION_COOKIE, User};
use crate::db::now_ms;
use crate::error::{AppError, AppResult};

/// Durée de validité d'une invitation.
const INVITE_TTL_MS: i64 = 30 * 24 * 3_600_000;
/// Durée de validité d'un lien de nouveau mot de passe.
const RESET_TTL_MS: i64 = 7 * 24 * 3_600_000;
/// Durée de vie du cookie de session : un an.
const SESSION_MAX_AGE_S: i64 = 365 * 24 * 3600;

pub fn api_router() -> Router<AppState> {
    Router::new()
        // Site
        .route("/web/login", post(web_login))
        .route("/web/logout", post(web_logout))
        .route("/web/session", get(web_session))
        .route("/join/check", post(join_check))
        .route("/join", post(join))
        .route("/account", get(account).delete(delete_account))
        .route("/account/profile", post(update_profile))
        .route("/account/password", post(change_password))
        // Appli (auteurs)
        .route(
            "/invitations",
            get(list_invitations).post(create_invitation),
        )
        .route("/invitations/{id}", delete(revoke_invitation))
        .route("/visitors", get(list_visitors))
        .route("/visitors/{id}/reset-link", post(create_reset_link))
        .route("/visitors/{id}/block", post(block_visitor))
        .route("/visitors/{id}/unblock", post(unblock_visitor))
}

fn bad(code: &str) -> AppError {
    AppError::BadRequest(code.to_owned())
}

// ---------------------------------------------------------------------------
// Cookie de session

fn session_cookie(state: &AppState, token: &str) -> HeaderValue {
    let secure = if state.config.base_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_MAX_AGE_S}{secure}"
    ))
    .expect("valid cookie")
}

fn clear_cookie(state: &AppState) -> HeaderValue {
    let secure = if state.config.base_url.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0{secure}"
    ))
    .expect("valid cookie")
}

/// Nom lisible du navigateur, pour la liste des appareils.
fn browser_name(headers: &HeaderMap) -> String {
    let ua = headers
        .get(USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let browser = if ua.contains("Firefox/") {
        "Firefox"
    } else if ua.contains("Edg/") {
        "Edge"
    } else if ua.contains("Chrome/") {
        "Chrome"
    } else if ua.contains("Safari/") {
        "Safari"
    } else {
        "Navigateur"
    };
    let os = if ua.contains("Android") {
        " · Android"
    } else if ua.contains("iPhone") || ua.contains("iPad") {
        " · iOS"
    } else if ua.contains("Windows") {
        " · Windows"
    } else if ua.contains("Mac OS") {
        " · Mac"
    } else if ua.contains("Linux") {
        " · Linux"
    } else {
        ""
    };
    format!("{browser}{os} (site)")
}

/// Ouvre une session sur le site et renvoie l'utilisateur avec le cookie.
async fn start_session(state: &AppState, headers: &HeaderMap, user: User) -> AppResult<Response> {
    let (_, token) = auth::create_device(&state.db, user.id, &browser_name(headers)).await?;
    Ok((
        [
            (SET_COOKIE, session_cookie(state, &token)),
            (CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        Json(json!({ "user": user })),
    )
        .into_response())
}

fn require_same_origin(state: &AppState, headers: &HeaderMap) -> AppResult<()> {
    if auth::same_origin(headers, &state.config.base_url) {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

// ---------------------------------------------------------------------------
// Connexion sur le site

#[derive(Deserialize)]
struct WebLogin {
    username: String,
    password: String,
}

async fn web_login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(req): Json<WebLogin>,
) -> AppResult<Response> {
    require_same_origin(&state, &headers)?;
    let username = req.username.trim();
    let ip_str = ip.map(|i| i.to_string()).unwrap_or_default();
    let ip_key = format!("ip:{ip_str}");
    let pair_key = format!("ip_user:{ip_str}:{}", username.to_lowercase());
    if !state.ip_login_limiter.try_acquire(&ip_key) {
        return Err(AppError::TooManyRequests);
    }
    if !state.login_limiter.try_acquire(&pair_key) {
        state.ip_login_limiter.unrecord_one(&ip_key);
        return Err(AppError::TooManyRequests);
    }
    let Some(user) = auth::check_credentials(&state.db, username, &req.password).await? else {
        tracing::warn!(?ip, username, "failed web login");
        return Err(AppError::Unauthorized);
    };
    state.ip_login_limiter.unrecord_one(&ip_key);
    state.login_limiter.reset(&pair_key);
    tracing::info!(username = user.username, "web login");
    start_session(&state, &headers, user).await
}

async fn web_logout(State(state): State<AppState>, auth: AuthUser) -> AppResult<Response> {
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(auth.device_id)
        .execute(&state.db)
        .await?;
    Ok(([(SET_COOKIE, clear_cookie(&state))], StatusCode::NO_CONTENT).into_response())
}

/// Qui est connecté sur le site (jamais d'erreur 401 : `user` vaut null).
async fn web_session(State(state): State<AppState>, headers: HeaderMap) -> AppResult<Response> {
    let user = match auth::cookie_value(&headers, SESSION_COOKIE) {
        Some(token) => auth::user_from_token(&state.db, token).await?,
        None => None,
    };
    let body = match user {
        Some(u) => {
            let unread = crate::messages::unread_count(&state.db, &u).await?;
            json!({
                "user": u.user,
                "is_author": u.is_author(),
                "unread_messages": unread,
            })
        }
        None => json!({ "user": null }),
    };
    Ok(([(CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

// ---------------------------------------------------------------------------
// Liens d'invitation et de nouveau mot de passe

#[derive(sqlx::FromRow)]
struct InviteRow {
    id: i64,
    user_id: Option<i64>,
    username: Option<String>,
    display_name: Option<String>,
}

/// Invitation valide (ni utilisée, ni révoquée, ni expirée) pour ce jeton.
async fn valid_invite(state: &AppState, token: &str) -> AppResult<Option<InviteRow>> {
    Ok(sqlx::query_as(
        "SELECT i.id, i.user_id, u.username, u.display_name
         FROM invitations i LEFT JOIN users u ON u.id = i.user_id
         WHERE i.token_hash = ? AND i.used_at IS NULL AND i.revoked_at IS NULL
           AND i.expires_at > ? AND (i.user_id IS NULL OR u.disabled_at IS NULL)",
    )
    .bind(auth::token_hash(token.trim()))
    .bind(now_ms())
    .fetch_optional(&state.db)
    .await?)
}

#[derive(Deserialize)]
struct TokenIn {
    token: String,
}

/// Le lien est-il encore valable ? Le jeton passe dans le corps d'une
/// requête POST (et dans le fragment `#` de l'URL) : il n'apparaît dans
/// aucun journal du serveur.
async fn join_check(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<TokenIn>,
) -> AppResult<Response> {
    let ip_key = format!("join:{}", ip.map(|i| i.to_string()).unwrap_or_default());
    if !state.login_limiter.try_acquire(&ip_key) {
        return Err(AppError::TooManyRequests);
    }
    let Some(inv) = valid_invite(&state, &req.token).await? else {
        return Err(AppError::NotFound);
    };
    state.login_limiter.unrecord_one(&ip_key);
    sqlx::query("UPDATE invitations SET clicked_at = ? WHERE id = ? AND clicked_at IS NULL")
        .bind(now_ms())
        .bind(inv.id)
        .execute(&state.db)
        .await?;
    let body = match inv.user_id {
        None => json!({ "kind": "invite" }),
        Some(_) => json!({
            "kind": "reset",
            "username": inv.username,
            "display_name": inv.display_name,
        }),
    };
    Ok(([(CACHE_CONTROL, "no-store")], Json(body)).into_response())
}

#[derive(Deserialize)]
struct JoinIn {
    token: String,
    password: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    display_name: String,
}

async fn join(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Json(req): Json<JoinIn>,
) -> AppResult<Response> {
    require_same_origin(&state, &headers)?;
    let ip_key = format!("join:{}", ip.map(|i| i.to_string()).unwrap_or_default());
    if !state.login_limiter.try_acquire(&ip_key) {
        return Err(AppError::TooManyRequests);
    }
    let Some(inv) = valid_invite(&state, &req.token).await? else {
        return Err(AppError::NotFound);
    };
    state.login_limiter.unrecord_one(&ip_key);
    if auth::validate_password(&req.password).is_err() {
        return Err(bad("weak_password"));
    }

    let new_account = if inv.user_id.is_none() {
        let username = req.username.trim().to_owned();
        if auth::validate_username(&username).is_err() {
            return Err(bad("invalid_username"));
        }
        let display_name =
            auth::clean_display_name(&req.display_name).ok_or(bad("invalid_display_name"))?;
        Some((username, display_name))
    } else {
        None
    };

    // Hache le mot de passe avant la transaction pour ne pas bloquer SQLite.
    let hash = auth::hash_password_async(req.password.clone()).await?;

    // Transaction atomique : revérifie l'invitation, met à jour ou crée le compte,
    // puis marque le lien utilisé. Si un double clic ou une révocation a lieu
    // pendant le hachage, rien n'est modifié.
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let current: Option<(i64, Option<i64>)> = sqlx::query_as(
        "SELECT i.id, i.user_id
         FROM invitations i LEFT JOIN users u ON u.id = i.user_id
         WHERE i.id = ? AND i.used_at IS NULL AND i.revoked_at IS NULL
           AND i.expires_at > ? AND (i.user_id IS NULL OR u.disabled_at IS NULL)",
    )
    .bind(inv.id)
    .bind(now)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((inv_id, inv_user_id)) = current else {
        return Err(AppError::NotFound);
    };

    let user_id = match inv_user_id {
        // Nouveau mot de passe pour un compte existant.
        Some(user_id) => {
            sqlx::query("UPDATE users SET password_hash = ? WHERE id = ?")
                .bind(&hash)
                .bind(user_id)
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL",
            )
            .bind(now)
            .bind(user_id)
            .execute(&mut *tx)
            .await?;
            user_id
        }
        // Création d'un compte invité.
        None => {
            let (username, display_name) =
                new_account.ok_or_else(|| anyhow::anyhow!("missing account fields"))?;
            let inserted = sqlx::query_scalar(
                "INSERT INTO users (username, display_name, password_hash, role, created_at)
                 VALUES (?, ?, ?, ?, ?) RETURNING id",
            )
            .bind(&username)
            .bind(&display_name)
            .bind(&hash)
            .bind(Role::Visitor.as_str())
            .bind(now)
            .fetch_one(&mut *tx)
            .await;
            match inserted {
                Ok(id) => id,
                Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
                    return Err(bad("username_taken"));
                }
                Err(e) => return Err(e.into()),
            }
        }
    };

    sqlx::query("UPDATE invitations SET used_at = ?, used_by = ? WHERE id = ?")
        .bind(now)
        .bind(user_id)
        .bind(inv_id)
        .execute(&mut *tx)
        .await?;
    if inv_user_id.is_none() {
        sqlx::query(
            "UPDATE contacts SET user_id = ?, invite_token = NULL, updated_at = ? WHERE invitation_id = ?",
        )
        .bind(user_id)
        .bind(now)
        .bind(inv_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;

    let user: User =
        sqlx::query_as("SELECT id, username, display_name, role FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_one(&state.db)
            .await?;
    tracing::info!(
        username = user.username,
        kind = if inv_user_id.is_some() {
            "reset"
        } else {
            "invite"
        },
        "invitation used"
    );
    start_session(&state, &headers, user).await
}

// ---------------------------------------------------------------------------
// Mon compte (site)

async fn account(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    let created_at: i64 = sqlx::query_scalar("SELECT created_at FROM users WHERE id = ?")
        .bind(auth.user.id)
        .fetch_one(&state.db)
        .await?;
    Ok(Json(json!({
        "user": auth.user,
        "is_author": auth.is_author(),
        "created_at": created_at,
    })))
}

#[derive(Deserialize)]
struct ProfileIn {
    display_name: String,
}

async fn update_profile(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<ProfileIn>,
) -> AppResult<Json<Value>> {
    let name = auth::clean_display_name(&req.display_name).ok_or(bad("invalid_display_name"))?;
    sqlx::query("UPDATE users SET display_name = ? WHERE id = ?")
        .bind(&name)
        .bind(auth.user.id)
        .execute(&state.db)
        .await?;
    Ok(Json(json!({ "display_name": name })))
}

#[derive(Deserialize)]
struct PasswordIn {
    current: String,
    new: String,
}

/// Change le mot de passe : tous les appareils sont déconnectés, sauf ce
/// navigateur qui reçoit une nouvelle session.
async fn change_password(
    State(state): State<AppState>,
    auth: AuthUser,
    headers: HeaderMap,
    Json(req): Json<PasswordIn>,
) -> AppResult<Response> {
    let key = format!("pwd:{}", auth.user.id);
    if !state.pwd_limiter.try_acquire(&key) {
        return Err(AppError::TooManyRequests);
    }
    if auth::check_credentials(&state.db, &auth.user.username, &req.current)
        .await?
        .is_none()
    {
        return Err(bad("wrong_password"));
    }
    state.pwd_limiter.reset(&key);
    if auth::validate_password(&req.new).is_err() {
        return Err(bad("weak_password"));
    }
    auth::set_password(&state.db, &auth.user.username, &req.new).await?;
    start_session(&state, &headers, auth.user).await
}

#[derive(Deserialize)]
struct DeleteAccountIn {
    password: String,
}

/// Un invité peut supprimer son compte, avec ses commentaires et messages.
async fn delete_account(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<DeleteAccountIn>,
) -> AppResult<Response> {
    auth.require_visitor()?;
    let key = format!("pwd:{}", auth.user.id);
    if !state.pwd_limiter.try_acquire(&key) {
        return Err(AppError::TooManyRequests);
    }
    if auth::check_credentials(&state.db, &auth.user.username, &req.password)
        .await?
        .is_none()
    {
        return Err(bad("wrong_password"));
    }
    state.pwd_limiter.reset(&key);
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("UPDATE invitations SET used_by = NULL WHERE used_by = ?")
        .bind(auth.user.id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(auth.user.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    tracing::info!(
        username = auth.user.username,
        "visitor deleted their account"
    );
    Ok(([(SET_COOKIE, clear_cookie(&state))], StatusCode::NO_CONTENT).into_response())
}

// ---------------------------------------------------------------------------
// Invitations (appli)

#[derive(Deserialize)]
struct InviteIn {
    #[serde(default)]
    note: String,
}

#[derive(Serialize)]
struct LinkOut {
    id: i64,
    url: String,
    expires_at: i64,
}

/// Construit l'URL d'invitation avec le jeton dans le fragment `#`.
pub(crate) fn invite_url(base_url: &str, token: &str) -> String {
    format!("{}/join#{}", base_url.trim_end_matches('/'), token)
}

/// Crée une invitation (user_id = None) dans une transaction existante et renvoie `(id, token, url, expires_at)`.
pub(crate) async fn create_invite_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    base_url: &str,
    created_by: i64,
    note: &str,
    now: i64,
) -> AppResult<(i64, String, String, i64)> {
    let note: String = note.trim().chars().take(80).collect();
    let (token, hash) = auth::new_token();
    let expires_at = now + INVITE_TTL_MS;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO invitations (token_hash, created_by, note, user_id, created_at, expires_at)
         VALUES (?, ?, ?, NULL, ?, ?) RETURNING id",
    )
    .bind(hash)
    .bind(created_by)
    .bind(note)
    .bind(now)
    .bind(expires_at)
    .fetch_one(&mut **tx)
    .await?;
    let url = invite_url(base_url, &token);
    Ok((id, token, url, expires_at))
}

async fn new_link(
    state: &AppState,
    created_by: i64,
    note: &str,
    user_id: Option<i64>,
) -> AppResult<LinkOut> {
    let note: String = note.trim().chars().take(80).collect();
    let (token, hash) = auth::new_token();
    let now = now_ms();
    let expires_at = now
        + if user_id.is_some() {
            RESET_TTL_MS
        } else {
            INVITE_TTL_MS
        };
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO invitations (token_hash, created_by, note, user_id, created_at, expires_at)
         VALUES (?, ?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(hash)
    .bind(created_by)
    .bind(note)
    .bind(user_id)
    .bind(now)
    .bind(expires_at)
    .fetch_one(&state.db)
    .await?;
    // Le jeton est dans le fragment (#) : il n'est jamais envoyé au serveur
    // en ouvrant le lien, donc n'apparaît pas dans les journaux de Nginx.
    let url = invite_url(&state.config.base_url, &token);
    Ok(LinkOut {
        id,
        url,
        expires_at,
    })
}

async fn create_invitation(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<InviteIn>,
) -> AppResult<Json<LinkOut>> {
    auth.require_author()?;
    let link = new_link(&state, auth.user.id, &req.note, None).await?;
    tracing::info!(by = auth.user.username, "invitation created");
    Ok(Json(link))
}

#[derive(Serialize, sqlx::FromRow)]
struct InvitationOut {
    id: i64,
    note: String,
    created_by: String,
    created_at: i64,
    expires_at: i64,
    shared_at: Option<i64>,
    clicked_at: Option<i64>,
    used_at: Option<i64>,
    used_by: Option<String>,
    revoked_at: Option<i64>,
    #[sqlx(skip)]
    status: &'static str,
}

/// Invitations à créer un compte (les liens de mot de passe n'y sont pas).
async fn list_invitations(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let mut rows: Vec<InvitationOut> = sqlx::query_as(
        "SELECT i.id, i.note, c.display_name AS created_by, i.created_at, i.expires_at,
                i.shared_at, i.clicked_at, i.used_at, u.display_name AS used_by, i.revoked_at
         FROM invitations i
         JOIN users c ON c.id = i.created_by
         LEFT JOIN users u ON u.id = i.used_by
         WHERE i.user_id IS NULL
         ORDER BY i.created_at DESC LIMIT 200",
    )
    .fetch_all(&state.db)
    .await?;
    let now = now_ms();
    for r in &mut rows {
        r.status = if r.used_at.is_some() {
            "used"
        } else if r.revoked_at.is_some() {
            "revoked"
        } else if r.expires_at <= now {
            "expired"
        } else {
            "pending"
        };
    }
    Ok(Json(json!({ "invitations": rows })))
}

async fn revoke_invitation(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    let now = now_ms();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await?;
    let n = sqlx::query(
        "UPDATE invitations SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL AND used_at IS NULL",
    )
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(AppError::NotFound);
    }
    sqlx::query("UPDATE contacts SET invite_token = NULL, updated_at = ? WHERE invitation_id = ?")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Invités (appli)

#[derive(Serialize, sqlx::FromRow)]
struct VisitorOut {
    id: i64,
    username: String,
    display_name: String,
    created_at: i64,
    disabled_at: Option<i64>,
    last_seen_at: Option<i64>,
    comment_count: i64,
    message_count: i64,
    invited_as: Option<String>,
}

async fn list_visitors(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let rows: Vec<VisitorOut> = sqlx::query_as(
        "SELECT u.id, u.username, u.display_name, u.created_at, u.disabled_at,
                (SELECT MAX(last_used_at) FROM devices WHERE user_id = u.id) AS last_seen_at,
                (SELECT COUNT(*) FROM comments WHERE user_id = u.id) AS comment_count,
                (SELECT COUNT(*) FROM messages WHERE sender_id = u.id) AS message_count,
                (SELECT note FROM invitations
                 WHERE used_by = u.id AND user_id IS NULL AND note != '' LIMIT 1) AS invited_as
         FROM users u WHERE u.role = 'visitor'
         ORDER BY u.disabled_at IS NOT NULL, u.display_name COLLATE NOCASE",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "visitors": rows })))
}

async fn visitor_exists(state: &AppState, id: i64) -> AppResult<()> {
    let ok: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = ? AND role = 'visitor')")
            .bind(id)
            .fetch_one(&state.db)
            .await?;
    if ok { Ok(()) } else { Err(AppError::NotFound) }
}

async fn create_reset_link(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<Json<LinkOut>> {
    auth.require_author()?;
    visitor_exists(&state, id).await?;
    // Un seul lien valable à la fois.
    sqlx::query(
        "UPDATE invitations SET revoked_at = ? WHERE user_id = ? AND used_at IS NULL AND revoked_at IS NULL",
    )
    .bind(now_ms())
    .bind(id)
    .execute(&state.db)
    .await?;
    let link = new_link(&state, auth.user.id, "", Some(id)).await?;
    tracing::info!(
        by = auth.user.username,
        visitor = id,
        "password link created"
    );
    Ok(Json(link))
}

/// Bloque un invité : déconnecté partout, ne peut plus se connecter, ses
/// commentaires sont masqués. Réversible.
async fn block_visitor(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    visitor_exists(&state, id).await?;
    let now = now_ms();
    let mut tx = state.db.begin().await?;
    sqlx::query("UPDATE users SET disabled_at = ? WHERE id = ? AND disabled_at IS NULL")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE invitations SET revoked_at = ? WHERE user_id = ? AND used_at IS NULL AND revoked_at IS NULL",
    )
    .bind(now)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(by = auth.user.username, visitor = id, "visitor blocked");
    Ok(StatusCode::NO_CONTENT)
}

async fn unblock_visitor(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    auth.require_author()?;
    visitor_exists(&state, id).await?;
    sqlx::query("UPDATE users SET disabled_at = NULL WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    tracing::info!(by = auth.user.username, visitor = id, "visitor unblocked");
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_names() {
        let mut h = HeaderMap::new();
        h.insert(
            USER_AGENT,
            "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 Chrome/131.0 Mobile Safari/537.36"
                .parse()
                .unwrap(),
        );
        assert_eq!(browser_name(&h), "Chrome · Android (site)");
        h.insert(
            USER_AGENT,
            "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Version/18.0 Mobile/15E148 Safari/604.1"
                .parse()
                .unwrap(),
        );
        assert_eq!(browser_name(&h), "Safari · iOS (site)");
        assert_eq!(browser_name(&HeaderMap::new()), "Navigateur (site)");
    }
}
