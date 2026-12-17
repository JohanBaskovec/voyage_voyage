//! Messages privés entre un invité et vous deux. Chaque invité a une seule
//! conversation, que vous lisez tous les deux (depuis l'appli).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::SqlitePool;

use crate::AppState;
use crate::auth::AuthUser;
use crate::comments::clean_text;
use crate::db::now_ms;
use crate::error::{AppError, AppResult};

pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/messages", get(my_messages).post(send_to_authors))
        .route("/messages/threads", get(threads))
        .route(
            "/messages/threads/{visitor_id}",
            get(thread).post(reply_to_visitor),
        )
}

/// Messages non lus : pour un invité, vos réponses ; pour vous, les
/// messages des invités.
pub async fn unread_count(db: &SqlitePool, auth: &AuthUser) -> sqlx::Result<i64> {
    if auth.is_author() {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages WHERE sender_id = visitor_id AND read_at IS NULL",
        )
        .fetch_one(db)
        .await
    } else {
        sqlx::query_scalar(
            "SELECT COUNT(*) FROM messages
             WHERE visitor_id = ? AND sender_id != visitor_id AND read_at IS NULL",
        )
        .bind(auth.user.id)
        .fetch_one(db)
        .await
    }
}

#[derive(Serialize, sqlx::FromRow)]
pub struct MessageOut {
    id: i64,
    sender: String,
    from_visitor: bool,
    body: String,
    created_at: i64,
    read_at: Option<i64>,
}

async fn messages_of(db: &SqlitePool, visitor_id: i64) -> sqlx::Result<Vec<MessageOut>> {
    sqlx::query_as(
        "SELECT m.id, u.display_name AS sender, m.sender_id = m.visitor_id AS from_visitor,
                m.body, m.created_at, m.read_at
         FROM messages m JOIN users u ON u.id = m.sender_id
         WHERE m.visitor_id = ? ORDER BY m.created_at, m.id",
    )
    .bind(visitor_id)
    .fetch_all(db)
    .await
}

/// Marque comme lus les messages reçus par ce côté de la conversation.
async fn mark_read(db: &SqlitePool, visitor_id: i64, by_visitor: bool) -> sqlx::Result<()> {
    let cond = if by_visitor {
        "sender_id != visitor_id"
    } else {
        "sender_id = visitor_id"
    };
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "UPDATE messages SET read_at = ? WHERE visitor_id = ? AND {cond} AND read_at IS NULL"
    )))
    .bind(now_ms())
    .bind(visitor_id)
    .execute(db)
    .await?;
    Ok(())
}

async fn insert(state: &AppState, visitor_id: i64, auth: &AuthUser, body: &str) -> AppResult<()> {
    let body = clean_text(body)?;
    if !state
        .action_limiter
        .try_acquire(&format!("message:{}", auth.user.id))
    {
        return Err(AppError::TooManyRequests);
    }
    sqlx::query(
        "INSERT INTO messages (visitor_id, sender_id, body, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(visitor_id)
    .bind(auth.user.id)
    .bind(body)
    .bind(now_ms())
    .execute(&state.db)
    .await?;
    Ok(())
}

#[derive(Deserialize)]
struct MessageIn {
    body: String,
}

// ---------------------------------------------------------------------------
// Côté invité (site)

async fn my_messages(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_visitor()?;
    let messages = messages_of(&state.db, auth.user.id).await?;
    mark_read(&state.db, auth.user.id, true).await?;
    Ok(Json(json!({ "messages": messages })))
}

async fn send_to_authors(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<MessageIn>,
) -> AppResult<(StatusCode, Json<Value>)> {
    auth.require_visitor()?;
    insert(&state, auth.user.id, &auth, &req.body).await?;
    tracing::info!(username = auth.user.username, "message to authors");
    let messages = messages_of(&state.db, auth.user.id).await?;
    Ok((StatusCode::CREATED, Json(json!({ "messages": messages }))))
}

// ---------------------------------------------------------------------------
// Côté auteurs (appli)

#[derive(Serialize, sqlx::FromRow)]
struct ThreadOut {
    visitor_id: i64,
    username: String,
    display_name: String,
    blocked: bool,
    last_body: String,
    last_at: i64,
    last_from_visitor: bool,
    unread: i64,
}

async fn threads(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let rows: Vec<ThreadOut> = sqlx::query_as(
        "SELECT u.id AS visitor_id, u.username, u.display_name,
                u.disabled_at IS NOT NULL AS blocked,
                m.body AS last_body, m.created_at AS last_at,
                m.sender_id = m.visitor_id AS last_from_visitor,
                (SELECT COUNT(*) FROM messages x
                 WHERE x.visitor_id = u.id AND x.sender_id = x.visitor_id
                   AND x.read_at IS NULL) AS unread
         FROM users u
         JOIN messages m ON m.id = (SELECT id FROM messages WHERE visitor_id = u.id
                                    ORDER BY created_at DESC, id DESC LIMIT 1)
         ORDER BY m.created_at DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "threads": rows })))
}

#[derive(Serialize, sqlx::FromRow)]
struct VisitorRef {
    id: i64,
    username: String,
    display_name: String,
    blocked: bool,
}

async fn visitor(state: &AppState, id: i64) -> AppResult<VisitorRef> {
    sqlx::query_as(
        "SELECT id, username, display_name, disabled_at IS NOT NULL AS blocked
         FROM users WHERE id = ? AND role = 'visitor'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)
}

async fn thread(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(visitor_id): Path<i64>,
) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let v = visitor(&state, visitor_id).await?;
    let messages = messages_of(&state.db, visitor_id).await?;
    mark_read(&state.db, visitor_id, false).await?;
    Ok(Json(json!({ "visitor": v, "messages": messages })))
}

async fn reply_to_visitor(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(visitor_id): Path<i64>,
    Json(req): Json<MessageIn>,
) -> AppResult<(StatusCode, Json<Value>)> {
    auth.require_author()?;
    let v = visitor(&state, visitor_id).await?;
    insert(&state, visitor_id, &auth, &req.body).await?;
    // Répondre vaut lecture.
    mark_read(&state.db, visitor_id, false).await?;
    tracing::info!(
        by = auth.user.username,
        visitor = visitor_id,
        "reply to visitor"
    );
    let messages = messages_of(&state.db, visitor_id).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({ "visitor": v, "messages": messages })),
    ))
}
