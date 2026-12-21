pub mod accounts;
pub mod api;
pub mod auth;
pub mod backup;
pub mod comments;
pub mod config;
pub mod contacts;
pub mod db;
pub mod departements;
pub mod error;
pub mod markdown;
pub mod matching;
pub mod messages;
pub mod pages;
pub mod photos;
pub mod posts;
pub mod settings;
pub mod stats;
pub mod track;
pub mod videos;
pub mod web;

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::http::HeaderValue;
use axum::http::header::{REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS};
use sqlx::SqlitePool;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{DefaultPredicate, NotForContentType, Predicate};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

use crate::auth::RateLimiter;
use crate::config::Config;
use crate::web::TrackCache;

#[derive(Clone)]
pub struct AppState {
    pub db: SqlitePool,
    pub config: Arc<Config>,
    pub login_limiter: Arc<RateLimiter>,
    /// Limite globale par IP (plus large que le couple IP+identifiant pour le NAT partagé).
    pub ip_login_limiter: Arc<RateLimiter>,
    /// Limite dédiée aux vérifications de mot de passe des comptes connectés (isolée du pool public).
    pub pwd_limiter: Arc<RateLimiter>,
    /// Limite le débit des commentaires et des messages, par compte.
    pub action_limiter: Arc<RateLimiter>,
    pub track_cache: Arc<TrackCache>,
    /// Tracé qui suit les chemins (Valhalla).
    pub matcher: Arc<matching::Matcher>,
    /// Sérialise les écritures des vidéos envoyées par morceaux.
    pub upload_lock: Arc<tokio::sync::Mutex<()>>,
    /// Limite le décodage simultané d'images pour éviter les pics de mémoire.
    pub photo_semaphore: Arc<tokio::sync::Semaphore>,
}

impl AppState {
    pub fn new(db: SqlitePool, config: Config) -> Self {
        let matcher = Arc::new(matching::Matcher::new(config.valhalla_url.clone()));
        AppState {
            matcher,
            db,
            config: Arc::new(config),
            // 10 échecs par quart d'heure par couple (IP, identifiant) ou lien d'invitation.
            login_limiter: Arc::new(RateLimiter::new(10, Duration::from_secs(15 * 60))),
            // 40 échecs par quart d'heure par IP (protège contre le spray sur plusieurs comptes).
            ip_login_limiter: Arc::new(RateLimiter::new(40, Duration::from_secs(15 * 60))),
            // 10 échecs par quart d'heure par compte connecté (changement/suppression de compte).
            pwd_limiter: Arc::new(RateLimiter::new(10, Duration::from_secs(15 * 60))),
            // 20 commentaires ou messages par quart d'heure et par compte.
            action_limiter: Arc::new(RateLimiter::new(20, Duration::from_secs(15 * 60))),
            track_cache: Arc::new(TrackCache::default()),
            upload_lock: Arc::new(tokio::sync::Mutex::new(())),
            photo_semaphore: Arc::new(tokio::sync::Semaphore::new(2)),
        }
    }
}

pub fn router(state: AppState) -> Router {
    let compress = CompressionLayer::new()
        .compress_when(DefaultPredicate::new().and(NotForContentType::new("video/")));
    Router::new()
        .nest(
            "/api/v1",
            api::router()
                .merge(posts::api_router())
                .merge(accounts::api_router())
                .merge(comments::api_router())
                .merge(messages::api_router())
                .merge(contacts::api_router()),
        )
        .merge(web::router())
        .merge(posts::public_router())
        .merge(comments::public_router())
        .layer(SetResponseHeaderLayer::overriding(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            REFERRER_POLICY,
            HeaderValue::from_static("strict-origin-when-cross-origin"),
        ))
        .layer(compress)
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
