//! Commentaires sous les posts : lisibles par tous, écrits par les invités
//! et par vous deux.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::CACHE_CONTROL;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::AuthUser;
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::posts;

/// Longueur maximale d'un commentaire ou d'un message.
pub const MAX_TEXT_CHARS: usize = 2000;

pub fn api_router() -> Router<AppState> {
    Router::new()
        .route("/posts/{id}/comments", post(create_comment))
        .route("/comments/{id}", delete(delete_comment))
        .route("/comments", get(recent_comments))
        .route("/inbox", get(inbox))
}

pub fn public_router() -> Router<AppState> {
    Router::new().route("/api/public/posts/{id}/comments", get(public_comments))
}

/// Nettoie un texte (commentaire, message) : espaces en trop, lignes vides
/// répétées. Renvoie une erreur si vide ou trop long.
pub fn clean_text(text: &str) -> AppResult<String> {
    let text = text.replace("\r\n", "\n");
    let mut out = String::new();
    let mut blank = 0;
    for line in text.trim().lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    let out = out.trim_end().to_owned();
    if out.is_empty() {
        return Err(AppError::BadRequest("empty".into()));
    }
    if out.chars().count() > MAX_TEXT_CHARS {
        return Err(AppError::BadRequest("too_long".into()));
    }
    if out
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(AppError::BadRequest("invalid_text".into()));
    }
    Ok(out)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct CommentOut {
    pub id: i64,
    pub post_id: i64,
    pub user_id: i64,
    pub author: String,
    pub is_author: bool,
    pub body: String,
    pub created_at: i64,
}

const COMMENT_SELECT: &str = "SELECT c.id, c.post_id, c.user_id, u.display_name AS author,
        u.role = 'author' AS is_author, c.body, c.created_at
    FROM comments c JOIN users u ON u.id = c.user_id";

async fn public_comments(
    State(state): State<AppState>,
    Path(post_id): Path<i64>,
) -> AppResult<Response> {
    if !posts::is_public(&state, post_id).await? {
        return Err(AppError::NotFound);
    }
    let comments: Vec<CommentOut> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{COMMENT_SELECT} WHERE c.post_id = ? AND u.disabled_at IS NULL ORDER BY c.created_at, c.id"
    )))
    .bind(post_id)
    .fetch_all(&state.db)
    .await?;
    Ok((
        [(CACHE_CONTROL, "no-cache")],
        Json(json!({ "comments": comments })),
    )
        .into_response())
}

#[derive(Deserialize)]
struct CommentIn {
    body: String,
}

async fn create_comment(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(post_id): Path<i64>,
    Json(req): Json<CommentIn>,
) -> AppResult<(StatusCode, Json<CommentOut>)> {
    let body = clean_text(&req.body)?;
    // Les invités ne commentent que les posts déjà publiés ; vous deux, tous.
    let exists = if auth.is_author() {
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM posts WHERE id = ?)")
            .bind(post_id)
            .fetch_one(&state.db)
            .await?
    } else {
        posts::is_public(&state, post_id).await?
    };
    if !exists {
        return Err(AppError::NotFound);
    }
    if !state
        .action_limiter
        .try_acquire(&format!("comment:{}", auth.user.id))
    {
        return Err(AppError::TooManyRequests);
    }
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO comments (post_id, user_id, body, created_at) VALUES (?, ?, ?, ?) RETURNING id",
    )
    .bind(post_id)
    .bind(auth.user.id)
    .bind(&body)
    .bind(now_ms())
    .fetch_one(&state.db)
    .await?;
    let comment = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{COMMENT_SELECT} WHERE c.id = ?"
    )))
    .bind(id)
    .fetch_one(&state.db)
    .await?;
    tracing::info!(username = auth.user.username, post_id, "comment");
    Ok((StatusCode::CREATED, Json(comment)))
}

/// Chacun peut supprimer ses commentaires ; vous deux, tous.
async fn delete_comment(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let owner: Option<i64> = sqlx::query_scalar("SELECT user_id FROM comments WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    let owner = owner.ok_or(AppError::NotFound)?;
    if owner != auth.user.id && !auth.is_author() {
        return Err(AppError::Forbidden);
    }
    sqlx::query("DELETE FROM comments WHERE id = ?")
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct RecentComment {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub comment: CommentOut,
    pub post_title: String,
    pub author_blocked: bool,
}

pub async fn comments_by_user(
    db: &sqlx::SqlitePool,
    user_id: i64,
    limit: i64,
) -> sqlx::Result<Vec<RecentComment>> {
    sqlx::query_as(
        "SELECT c.id, c.post_id, c.user_id, u.display_name AS author,
                u.role = 'author' AS is_author, c.body, c.created_at,
                p.title AS post_title, u.disabled_at IS NOT NULL AS author_blocked
         FROM comments c JOIN users u ON u.id = c.user_id JOIN posts p ON p.id = c.post_id
         WHERE c.user_id = ?
         ORDER BY c.id DESC LIMIT ?",
    )
    .bind(user_id)
    .bind(limit)
    .fetch_all(db)
    .await
}

#[derive(Deserialize)]
struct RecentQuery {
    #[serde(default)]
    limit: Option<i64>,
}

/// Derniers commentaires sur tous les posts, pour l'appli.
async fn recent_comments(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<RecentQuery>,
) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let rows: Vec<RecentComment> = sqlx::query_as(
        "SELECT c.id, c.post_id, c.user_id, u.display_name AS author,
                u.role = 'author' AS is_author, c.body, c.created_at,
                p.title AS post_title, u.disabled_at IS NOT NULL AS author_blocked
         FROM comments c JOIN users u ON u.id = c.user_id JOIN posts p ON p.id = c.post_id
         ORDER BY c.id DESC LIMIT ?",
    )
    .bind(limit)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(json!({ "comments": rows })))
}

#[derive(Deserialize)]
struct InboxQuery {
    #[serde(default)]
    comments_after: i64,
}

/// Résumé pour l'écran d'accueil de l'appli : messages non lus et
/// commentaires arrivés depuis le dernier commentaire vu.
async fn inbox(
    State(state): State<AppState>,
    auth: AuthUser,
    Query(q): Query<InboxQuery>,
) -> AppResult<Json<Value>> {
    auth.require_author()?;
    let (new_comments, latest): (i64, Option<i64>) = sqlx::query_as(
        "SELECT COUNT(*) FILTER (WHERE c.id > ? AND c.user_id != ?), MAX(c.id) FROM comments c",
    )
    .bind(q.comments_after)
    .bind(auth.user.id)
    .fetch_one(&state.db)
    .await?;
    let unread = crate::messages::unread_count(&state.db, &auth).await?;
    Ok(Json(json!({
        "unread_messages": unread,
        "new_comments": new_comments,
        "latest_comment_id": latest.unwrap_or(0),
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_cleaning() {
        assert_eq!(
            clean_text("  Bonjour !\r\n\r\n\r\n\nÀ bientôt   \n").unwrap(),
            "Bonjour !\n\nÀ bientôt"
        );
        assert!(clean_text(" \n ").is_err());
        assert!(clean_text(&"a".repeat(MAX_TEXT_CHARS + 1)).is_err());
        assert!(clean_text("a\u{0007}b").is_err());
        assert_eq!(
            clean_text("é".repeat(MAX_TEXT_CHARS).as_str())
                .unwrap()
                .chars()
                .count(),
            MAX_TEXT_CHARS
        );
    }
}
