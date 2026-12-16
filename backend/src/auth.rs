//! Comptes, mots de passe (Argon2id) et jetons d'appareil.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::anyhow;
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;

use crate::AppState;
use crate::db::now_ms;
use crate::error::AppError;

pub const MIN_PASSWORD_LEN: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Author,
    Visitor,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Author => "author",
            Role::Visitor => "visitor",
        }
    }

    fn parse(s: &str) -> Self {
        if s == "author" {
            Role::Author
        } else {
            Role::Visitor
        }
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub role: String,
}

// ---------------------------------------------------------------------------
// Mots de passe

/// Hache un mot de passe avec Argon2id (sel aléatoire). Coûteux en CPU :
/// à appeler via `spawn_blocking` depuis du code asynchrone.
pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let hash = Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| anyhow!("password hashing failed: {e}"))?;
    Ok(hash.to_string())
}

pub fn verify_password(password: &str, stored_hash: &str) -> bool {
    match PasswordHash::new(stored_hash) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// Empreinte factice, utilisée quand l'utilisateur n'existe pas : la
/// vérification prend alors le même temps, ce qui empêche de deviner
/// les identifiants existants en mesurant le temps de réponse.
fn dummy_hash() -> &'static str {
    static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    DUMMY.get_or_init(|| hash_password("dummy password for timing").unwrap())
}

pub fn validate_password(password: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(format!(
            "le mot de passe doit faire au moins {MIN_PASSWORD_LEN} caractères"
        ));
    }
    Ok(())
}

pub fn validate_username(username: &str) -> Result<(), String> {
    let ok = (2..=32).contains(&username.chars().count())
        && username
            .chars()
            .all(|c| c.is_alphanumeric() || c == '_' || c == '-' || c == '.');
    if ok {
        Ok(())
    } else {
        Err("identifiant : 2 à 32 caractères, lettres, chiffres, . _ -".into())
    }
}

pub async fn create_user(
    db: &SqlitePool,
    username: &str,
    display_name: &str,
    password: &str,
    role: Role,
) -> anyhow::Result<i64> {
    validate_username(username).map_err(|e| anyhow!(e))?;
    validate_password(password).map_err(|e| anyhow!(e))?;
    let password = password.to_owned();
    let hash = tokio::task::spawn_blocking(move || hash_password(&password)).await??;
    let id = sqlx::query_scalar(
        "INSERT INTO users (username, display_name, password_hash, role, created_at)
         VALUES (?, ?, ?, ?, ?) RETURNING id",
    )
    .bind(username)
    .bind(display_name)
    .bind(hash)
    .bind(role.as_str())
    .bind(now_ms())
    .fetch_one(db)
    .await?;
    Ok(id)
}

pub async fn set_password(db: &SqlitePool, username: &str, password: &str) -> anyhow::Result<()> {
    validate_password(password).map_err(|e| anyhow!(e))?;
    let password = password.to_owned();
    let hash = tokio::task::spawn_blocking(move || hash_password(&password)).await??;
    let mut tx = db.begin().await?;
    let user_id: Option<i64> =
        sqlx::query_scalar("UPDATE users SET password_hash = ? WHERE username = ? RETURNING id")
            .bind(hash)
            .bind(username)
            .fetch_optional(&mut *tx)
            .await?;
    let Some(user_id) = user_id else {
        return Err(anyhow!("unknown user {username}"));
    };
    // Changer le mot de passe déconnecte tous les appareils.
    sqlx::query("UPDATE devices SET revoked_at = ? WHERE user_id = ? AND revoked_at IS NULL")
        .bind(now_ms())
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Vérifie identifiant + mot de passe. Renvoie `None` si l'un des deux est faux.
pub async fn check_credentials(
    db: &SqlitePool,
    username: &str,
    password: &str,
) -> Result<Option<User>, AppError> {
    let row: Option<(i64, String, String, String, String)> = sqlx::query_as(
        "SELECT id, username, display_name, role, password_hash FROM users WHERE username = ?",
    )
    .bind(username)
    .fetch_optional(db)
    .await?;

    let stored_hash = row
        .as_ref()
        .map(|r| r.4.clone())
        .unwrap_or_else(|| dummy_hash().to_owned());
    let password = password.to_owned();
    let valid =
        tokio::task::spawn_blocking(move || verify_password(&password, &stored_hash)).await?;

    Ok(match row {
        Some((id, username, display_name, role, _)) if valid => Some(User {
            id,
            username,
            display_name,
            role,
        }),
        _ => None,
    })
}

// ---------------------------------------------------------------------------
// Jetons d'appareil

/// Génère un jeton aléatoire (256 bits) et son empreinte à stocker.
pub fn new_token() -> (String, String) {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("system random generator unavailable");
    let token = format!("vv_{}", hex::encode(bytes));
    let hash = token_hash(&token);
    (token, hash)
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// Crée un appareil pour l'utilisateur et renvoie (id, jeton en clair).
pub async fn create_device(
    db: &SqlitePool,
    user_id: i64,
    name: &str,
) -> Result<(i64, String), AppError> {
    let (token, hash) = new_token();
    let id = sqlx::query_scalar(
        "INSERT INTO devices (user_id, name, token_hash, created_at) VALUES (?, ?, ?, ?)
         RETURNING id",
    )
    .bind(user_id)
    .bind(name)
    .bind(hash)
    .bind(now_ms())
    .fetch_one(db)
    .await?;
    Ok((id, token))
}

/// Utilisateur authentifié par un jeton `Authorization: Bearer vv_...`.
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: User,
    pub device_id: i64,
}

impl AuthUser {
    pub fn role(&self) -> Role {
        Role::parse(&self.user.role)
    }

    pub fn require_author(&self) -> Result<(), AppError> {
        if self.role() == Role::Author {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim)
            .ok_or(AppError::Unauthorized)?;

        let row: Option<(i64, i64, String, String, String)> = sqlx::query_as(
            "SELECT d.id, u.id, u.username, u.display_name, u.role
             FROM devices d JOIN users u ON u.id = d.user_id
             WHERE d.token_hash = ? AND d.revoked_at IS NULL",
        )
        .bind(token_hash(token))
        .fetch_optional(&state.db)
        .await?;
        let (device_id, id, username, display_name, role) = row.ok_or(AppError::Unauthorized)?;

        sqlx::query("UPDATE devices SET last_used_at = ? WHERE id = ?")
            .bind(now_ms())
            .bind(device_id)
            .execute(&state.db)
            .await?;

        Ok(AuthUser {
            user: User {
                id,
                username,
                display_name,
                role,
            },
            device_id,
        })
    }
}

// ---------------------------------------------------------------------------
// Adresse IP du client et limitation des tentatives

/// Adresse IP du client. Derrière Nginx ou Caddy, on lit `X-Forwarded-For` si
/// `trust_proxy` est activé.
#[derive(Debug, Clone)]
pub struct ClientIp(pub Option<IpAddr>);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        if state.config.trust_proxy {
            let forwarded = forwarded_client_ip(
                parts
                    .headers
                    .get_all("x-forwarded-for")
                    .iter()
                    .filter_map(|v| v.to_str().ok()),
            );
            if forwarded.is_some() {
                return Ok(ClientIp(forwarded));
            }
        }
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|ci| ci.0.ip());
        Ok(ClientIp(peer))
    }
}

/// Adresse du client d'après `X-Forwarded-For`. On prend la **dernière**
/// adresse : c'est celle ajoutée par notre propre proxy (Nginx, Caddy),
/// alors que les précédentes viennent du visiteur et peuvent être inventées.
pub fn forwarded_client_ip<'a>(values: impl Iterator<Item = &'a str>) -> Option<IpAddr> {
    values
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .last()
        .and_then(|v| v.parse().ok())
}

/// Limite le nombre d'échecs de connexion par clé (IP, identifiant)
/// sur une fenêtre glissante, contre les attaques par force brute.
pub struct RateLimiter {
    max_failures: usize,
    window: Duration,
    failures: Mutex<HashMap<String, Vec<Instant>>>,
}

impl RateLimiter {
    pub fn new(max_failures: usize, window: Duration) -> Self {
        RateLimiter {
            max_failures,
            window,
            failures: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_blocked(&self, key: &str) -> bool {
        let mut map = self.failures.lock().unwrap();
        let now = Instant::now();
        match map.get_mut(key) {
            Some(list) => {
                list.retain(|t| now.duration_since(*t) < self.window);
                list.len() >= self.max_failures
            }
            None => false,
        }
    }

    pub fn record_failure(&self, key: &str) {
        let mut map = self.failures.lock().unwrap();
        let now = Instant::now();
        // Ménage de temps en temps pour ne pas grossir indéfiniment.
        if map.len() > 10_000 {
            map.retain(|_, list| list.iter().any(|t| now.duration_since(*t) < self.window));
        }
        map.entry(key.to_owned()).or_default().push(now);
    }

    pub fn reset(&self, key: &str) {
        self.failures.lock().unwrap().remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_roundtrip() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse battery", &hash));
        assert!(!verify_password("wrong", &hash));
        assert!(!verify_password("whatever", "not a hash"));
    }

    #[test]
    fn tokens_are_unique_and_hashed() {
        let (t1, h1) = new_token();
        let (t2, _) = new_token();
        assert_ne!(t1, t2);
        assert!(t1.starts_with("vv_"));
        assert_eq!(t1.len(), 3 + 64);
        assert_eq!(token_hash(&t1), h1);
        assert_ne!(t1, h1);
    }

    #[test]
    fn rate_limiter_blocks_after_max_failures() {
        let rl = RateLimiter::new(3, Duration::from_secs(60));
        for _ in 0..3 {
            assert!(!rl.is_blocked("k"));
            rl.record_failure("k");
        }
        assert!(rl.is_blocked("k"));
        assert!(!rl.is_blocked("other"));
        rl.reset("k");
        assert!(!rl.is_blocked("k"));
    }

    #[test]
    fn forwarded_ip_takes_the_proxy_entry() {
        let ip = |headers: &[&str]| forwarded_client_ip(headers.iter().copied());
        assert_eq!(ip(&["203.0.113.7"]), Some("203.0.113.7".parse().unwrap()));
        // Le visiteur a inventé « 6.6.6.6 », le proxy a ajouté sa vraie adresse.
        assert_eq!(
            ip(&["6.6.6.6, 203.0.113.7"]),
            Some("203.0.113.7".parse().unwrap())
        );
        assert_eq!(
            ip(&["6.6.6.6", "2001:db8::1"]),
            Some("2001:db8::1".parse().unwrap())
        );
        assert_eq!(ip(&["garbage"]), None);
        assert_eq!(ip(&[]), None);
    }

    #[test]
    fn username_validation() {
        assert!(validate_username("johan").is_ok());
        assert!(validate_username("a").is_err());
        assert!(validate_username("with space").is_err());
        assert!(validate_password("short").is_err());
        assert!(validate_password("long enough pw").is_ok());
    }
}
