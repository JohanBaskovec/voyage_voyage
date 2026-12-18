//! API JSON utilisée par l'appli Android.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::AppState;
use crate::auth::{self, AuthUser, ClientIp, User};
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::settings;
use crate::track::Activity;

/// Nombre maximal de points par envoi.
pub const MAX_POINTS_PER_BATCH: usize = 1000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/login", post(login))
        .route("/logout", post(logout))
        .route("/me", get(me))
        .route("/devices", get(list_devices))
        .route("/devices/{id}/revoke", post(revoke_device))
        .route("/points", post(upload_points))
        .route("/settings", get(get_settings).post(update_settings))
}

// ---------------------------------------------------------------------------
// Connexion

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
    device_name: String,
}

#[derive(Serialize)]
struct LoginResponse {
    token: String,
    device_id: i64,
    user: User,
}

async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Json(req): Json<LoginRequest>,
) -> AppResult<Json<LoginResponse>> {
    let username = req.username.trim();
    let ip_str = ip.map(|i| i.to_string()).unwrap_or_default();
    let ip_key = format!("ip:{ip_str}");
    let pair_key = format!("ip_user:{ip_str}:{}", username.to_lowercase());
    // Réserve l'essai de façon atomique avant Argon2id (supprime la fenêtre TOCTOU).
    if !state.ip_login_limiter.try_acquire(&ip_key) {
        return Err(AppError::TooManyRequests);
    }
    if !state.login_limiter.try_acquire(&pair_key) {
        state.ip_login_limiter.unrecord_one(&ip_key);
        return Err(AppError::TooManyRequests);
    }

    let Some(user) = auth::check_credentials(&state.db, username, &req.password).await? else {
        tracing::warn!(?ip, username, "failed login");
        return Err(AppError::Unauthorized);
    };
    state.ip_login_limiter.unrecord_one(&ip_key);
    state.login_limiter.reset(&pair_key);

    let device_name: String = req.device_name.trim().chars().take(64).collect();
    let device_name = if device_name.is_empty() {
        "appareil".into()
    } else {
        device_name
    };
    let (device_id, token) = auth::create_device(&state.db, user.id, &device_name).await?;
    tracing::info!(username = user.username, device_name, "login");
    Ok(Json(LoginResponse {
        token,
        device_id,
        user,
    }))
}

async fn logout(State(state): State<AppState>, auth: AuthUser) -> AppResult<StatusCode> {
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(auth.device_id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn me(auth: AuthUser) -> Json<Value> {
    Json(json!({ "user": auth.user, "device_id": auth.device_id }))
}

// ---------------------------------------------------------------------------
// Appareils

#[derive(Serialize, sqlx::FromRow)]
struct Device {
    id: i64,
    name: String,
    created_at: i64,
    last_used_at: Option<i64>,
    revoked_at: Option<i64>,
    #[sqlx(skip)]
    current: bool,
}

async fn list_devices(State(state): State<AppState>, auth: AuthUser) -> AppResult<Json<Value>> {
    let mut devices: Vec<Device> = sqlx::query_as(
        "SELECT id, name, created_at, last_used_at, revoked_at FROM devices
         WHERE user_id = ? ORDER BY revoked_at IS NOT NULL, created_at DESC",
    )
    .bind(auth.user.id)
    .fetch_all(&state.db)
    .await?;
    for d in &mut devices {
        d.current = d.id == auth.device_id;
    }
    Ok(Json(json!({ "devices": devices })))
}

/// Révoque un appareil. Un auteur peut révoquer les appareils des deux
/// auteurs (si un téléphone est volé, l'autre peut le déconnecter).
async fn revoke_device(
    State(state): State<AppState>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> AppResult<StatusCode> {
    let owner_role: Option<String> = sqlx::query_scalar(
        "SELECT u.role FROM devices d JOIN users u ON u.id = d.user_id WHERE d.id = ?",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let Some(owner_role) = owner_role else {
        return Err(AppError::NotFound);
    };
    let own_device: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM devices WHERE id = ? AND user_id = ?)")
            .bind(id)
            .bind(auth.user.id)
            .fetch_one(&state.db)
            .await?;
    if !own_device && !(auth.require_author().is_ok() && owner_role == "author") {
        return Err(AppError::NotFound);
    }
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL")
        .bind(now_ms())
        .bind(id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Réglages du site

#[derive(Serialize)]
struct SettingsResponse {
    /// Délai avant qu'une position soit visible sur le site, en heures.
    public_delay_hours: i64,
    /// Délai prévu par la configuration du serveur.
    default_public_delay_hours: i64,
    max_public_delay_hours: i64,
    /// Date de départ (AAAA-MM-JJ) : les positions d'avant ne comptent pas.
    trip_start: Option<chrono::NaiveDate>,
}

async fn settings_response(state: &AppState) -> AppResult<Json<SettingsResponse>> {
    Ok(Json(SettingsResponse {
        public_delay_hours: settings::public_delay_hours(state).await?,
        default_public_delay_hours: state.config.public_delay_hours,
        max_public_delay_hours: settings::MAX_PUBLIC_DELAY_HOURS,
        trip_start: settings::trip_start(&state.db).await?,
    }))
}

async fn get_settings(
    State(state): State<AppState>,
    auth: AuthUser,
) -> AppResult<Json<SettingsResponse>> {
    auth.require_author()?;
    settings_response(&state).await
}

#[derive(Deserialize)]
struct SettingsRequest {
    public_delay_hours: Option<i64>,
    /// « AAAA-MM-JJ », ou une chaîne vide pour l'effacer.
    trip_start: Option<String>,
}

async fn update_settings(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<SettingsRequest>,
) -> AppResult<Json<SettingsResponse>> {
    auth.require_author()?;
    if let Some(hours) = req.public_delay_hours {
        if !(0..=settings::MAX_PUBLIC_DELAY_HOURS).contains(&hours) {
            return Err(AppError::BadRequest(format!(
                "public_delay_hours must be between 0 and {}",
                settings::MAX_PUBLIC_DELAY_HOURS
            )));
        }
        settings::set_public_delay_hours(&state.db, hours).await?;
        state.track_cache.clear();
        tracing::info!(user = auth.user.username, hours, "public delay changed");
    }
    if let Some(date) = req.trip_start {
        let date = match date.trim() {
            "" => None,
            d => Some(
                d.parse::<chrono::NaiveDate>()
                    .map_err(|_| AppError::BadRequest("trip_start must be YYYY-MM-DD".into()))?,
            ),
        };
        settings::set_trip_start(&state.db, date).await?;
        state.track_cache.clear();
        tracing::info!(user = auth.user.username, ?date, "trip start changed");
    }
    settings_response(&state).await
}

// ---------------------------------------------------------------------------
// Positions GPS

#[derive(Deserialize)]
struct PointIn {
    client_id: String,
    recorded_at: i64,
    lat: f64,
    lon: f64,
    accuracy: Option<f64>,
    altitude: Option<f64>,
    speed: Option<f64>,
    bearing: Option<f64>,
    /// Activité détectée par le téléphone ; une valeur inconnue est ignorée
    /// (pour qu'une future version de l'appli ne bloque pas l'envoi).
    #[serde(default)]
    activity: Option<String>,
}

#[derive(Deserialize)]
struct PointsRequest {
    points: Vec<PointIn>,
}

#[derive(Serialize)]
struct PointsResponse {
    /// Points reçus et enregistrés (y compris ceux déjà connus).
    received: usize,
    /// Points nouveaux.
    inserted: u64,
}

/// Plus ancienne date acceptée (1er janvier 2024).
const MIN_RECORDED_AT: i64 = 1_704_067_200_000;

fn validate_point(p: &PointIn, now: i64) -> Result<(), String> {
    if p.client_id.is_empty() || p.client_id.len() > 64 {
        return Err("invalid client_id".into());
    }
    if !(-90.0..=90.0).contains(&p.lat) || !(-180.0..=180.0).contains(&p.lon) {
        return Err(format!("invalid coordinates for {}", p.client_id));
    }
    if p.recorded_at < MIN_RECORDED_AT || p.recorded_at > now + 24 * 3600 * 1000 {
        return Err(format!("invalid recorded_at for {}", p.client_id));
    }
    Ok(())
}

async fn upload_points(
    State(state): State<AppState>,
    auth: AuthUser,
    Json(req): Json<PointsRequest>,
) -> AppResult<Json<PointsResponse>> {
    auth.require_author()?;
    if req.points.len() > MAX_POINTS_PER_BATCH {
        return Err(AppError::BadRequest(format!(
            "at most {MAX_POINTS_PER_BATCH} points per request"
        )));
    }
    let now = now_ms();
    for p in &req.points {
        validate_point(p, now).map_err(AppError::BadRequest)?;
    }

    let mut tx = state.db.begin().await?;
    let mut inserted = 0;
    for p in &req.points {
        let result = sqlx::query(
            "INSERT INTO points (client_id, user_id, device_id, recorded_at, lat, lon,
                                 accuracy, altitude, speed, bearing, activity, received_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (client_id) DO NOTHING",
        )
        .bind(&p.client_id)
        .bind(auth.user.id)
        .bind(auth.device_id)
        .bind(p.recorded_at)
        .bind(p.lat)
        .bind(p.lon)
        .bind(p.accuracy)
        .bind(p.altitude)
        .bind(p.speed)
        .bind(p.bearing)
        .bind(
            p.activity
                .as_deref()
                .and_then(Activity::parse)
                .map(Activity::as_str),
        )
        .bind(now)
        .execute(&mut *tx)
        .await?;
        inserted += result.rows_affected();
    }
    tx.commit().await?;

    if inserted > 0 {
        tracing::info!(user = auth.user.username, inserted, "points received");
    }
    Ok(Json(PointsResponse {
        received: req.points.len(),
        inserted,
    }))
}
