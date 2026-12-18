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
use axum::http::HeaderMap;
use axum::http::header::{AUTHORIZATION, COOKIE, ORIGIN};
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

/// Nom affiché sous les commentaires : 1 à 40 caractères, sans caractère
/// de contrôle. Renvoie le nom nettoyé.
pub fn clean_display_name(name: &str) -> Option<String> {
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let ok = (1..=40).contains(&name.chars().count()) && !name.chars().any(char::is_control);
    ok.then_some(name)
}

/// Limite le nombre de hachages Argon2id simultanés (≈ 19 Mo chacun) contre les pics mémoire.
static AUTH_SEMAPHORE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub async fn hash_password_async(password: String) -> anyhow::Result<String> {
    let permit = AUTH_SEMAPHORE
        .acquire()
        .await
        .map_err(|e| anyhow!("auth semaphore closed: {e}"))?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        hash_password(&password)
    })
    .await?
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
    let hash = hash_password_async(password.to_owned()).await?;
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
    let hash = hash_password_async(password.to_owned()).await?;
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
        "SELECT id, username, display_name, role, password_hash FROM users
         WHERE username = ? AND disabled_at IS NULL",
    )
    .bind(username)
    .fetch_optional(db)
    .await?;

    let stored_hash = row
        .as_ref()
        .map(|r| r.4.clone())
        .unwrap_or_else(|| dummy_hash().to_owned());
    let password = password.to_owned();
    let valid = {
        let permit = AUTH_SEMAPHORE
            .acquire()
            .await
            .map_err(|e| anyhow!("auth semaphore closed: {e}"))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            verify_password(&password, &stored_hash)
        })
        .await?
    };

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

/// Nom du cookie de session du site (même jeton qu'un appareil de l'appli).
pub const SESSION_COOKIE: &str = "vv_session";

/// Utilisateur authentifié, par l'appli (`Authorization: Bearer vv_...`)
/// ou par le site (cookie `vv_session`).
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: User,
    pub device_id: i64,
}

impl AuthUser {
    pub fn role(&self) -> Role {
        Role::parse(&self.user.role)
    }

    pub fn is_author(&self) -> bool {
        self.role() == Role::Author
    }

    pub fn require_author(&self) -> Result<(), AppError> {
        if self.is_author() {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }

    pub fn require_visitor(&self) -> Result<(), AppError> {
        if self.is_author() {
            Err(AppError::Forbidden)
        } else {
            Ok(())
        }
    }
}

/// Valeur d'un cookie dans l'en-tête `Cookie`.
pub fn cookie_value<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|kv| kv.trim().split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.trim())
}

/// Protection CSRF des requêtes du site : une requête qui modifie quelque
/// chose doit venir de nos propres pages. Les navigateurs envoient `Origin`
/// sur ces requêtes ; sinon on se rabat sur `Sec-Fetch-Site`.
pub fn same_origin(headers: &HeaderMap, base_url: &str) -> bool {
    if let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) {
        return origin == site_origin(base_url);
    }
    headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == "same-origin")
}

/// « https://exemple.fr/chemin/ » → « https://exemple.fr ».
fn site_origin(base_url: &str) -> &str {
    let after_scheme = base_url.find("://").map(|i| i + 3).unwrap_or(0);
    match base_url[after_scheme..].find('/') {
        Some(i) => &base_url[..after_scheme + i],
        None => base_url,
    }
}

/// Intervalle minimal entre deux mises à jour de `devices.last_used_at`
/// (évite d'écrire dans SQLite à chaque requête GET authentifiée).
const LAST_USED_THROTTLE_MS: i64 = 5 * 60_000;

/// Session du site, si le cookie est présent et valide.
pub async fn user_from_token(db: &SqlitePool, token: &str) -> Result<Option<AuthUser>, AppError> {
    let row: Option<(i64, Option<i64>, i64, String, String, String)> = sqlx::query_as(
        "SELECT d.id, d.last_used_at, u.id, u.username, u.display_name, u.role
         FROM devices d JOIN users u ON u.id = d.user_id
         WHERE d.token_hash = ? AND d.revoked_at IS NULL AND u.disabled_at IS NULL",
    )
    .bind(token_hash(token))
    .fetch_optional(db)
    .await?;
    let Some((device_id, last_used_at, id, username, display_name, role)) = row else {
        return Ok(None);
    };
    let now = now_ms();
    if last_used_at.is_none_or(|t| now.saturating_sub(t) >= LAST_USED_THROTTLE_MS) {
        sqlx::query("UPDATE devices SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(device_id)
            .execute(db)
            .await?;
    }
    Ok(Some(AuthUser {
        user: User {
            id,
            username,
            display_name,
            role,
        },
        device_id,
    }))
}

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let bearer = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        let token = match bearer {
            Some(t) => t,
            None => {
                let t =
                    cookie_value(&parts.headers, SESSION_COOKIE).ok_or(AppError::Unauthorized)?;
                // Le navigateur joint le cookie tout seul : on vérifie que
                // la requête vient bien du site.
                if !parts.method.is_safe() && !same_origin(&parts.headers, &state.config.base_url) {
                    return Err(AppError::Forbidden);
                }
                t
            }
        };
        user_from_token(&state.db, token)
            .await?
            .ok_or(AppError::Unauthorized)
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
            let has_xff = parts.headers.contains_key("x-forwarded-for");
            if has_xff {
                let forwarded = forwarded_client_ip(
                    parts
                        .headers
                        .get_all("x-forwarded-for")
                        .iter()
                        .filter_map(|v| v.to_str().ok()),
                );
                // Si X-Forwarded-For est présent mais illisible, on ne retombe pas sur
                // l'IP locale du proxy (127.0.0.1) pour ne pas bloquer tous les visiteurs.
                return Ok(ClientIp(forwarded));
            }
            if let Some(real_ip) = parts
                .headers
                .get("x-real-ip")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok())
            {
                return Ok(ClientIp(Some(real_ip)));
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
    const MAX_KEYS: usize = 10_000;

    pub fn new(max_failures: usize, window: Duration) -> Self {
        RateLimiter {
            max_failures,
            window,
            failures: Mutex::new(HashMap::new()),
        }
    }

    fn prune_locked(&self, map: &mut HashMap<String, Vec<Instant>>, now: Instant) {
        if map.len() < Self::MAX_KEYS {
            return;
        }
        map.retain(|_, list| {
            list.retain(|t| now.duration_since(*t) < self.window);
            !list.is_empty()
        });
        // Si plus de MAX_KEYS entrées restent actives (ex. flood de clés), on évince
        // la moitié la plus ancienne pour borner la mémoire et le coût CPU.
        if map.len() >= Self::MAX_KEYS {
            let mut ages: Vec<(Instant, String)> = map
                .iter()
                .filter_map(|(k, v)| v.last().copied().map(|t| (t, k.clone())))
                .collect();
            ages.sort_unstable_by_key(|(t, _)| *t);
            let drop_count = ages.len() / 2;
            for (_, k) in ages.into_iter().take(drop_count) {
                map.remove(&k);
            }
        }
    }

    pub fn is_blocked(&self, key: &str) -> bool {
        let mut map = self.failures.lock().unwrap();
        let now = Instant::now();
        match map.get_mut(key) {
            Some(list) => {
                list.retain(|t| now.duration_since(*t) < self.window);
                let blocked = list.len() >= self.max_failures;
                if list.is_empty() {
                    map.remove(key);
                }
                blocked
            }
            None => false,
        }
    }

    pub fn record_failure(&self, key: &str) {
        let mut map = self.failures.lock().unwrap();
        let now = Instant::now();
        self.prune_locked(&mut map, now);
        let list = map.entry(key.to_owned()).or_default();
        list.retain(|t| now.duration_since(*t) < self.window);
        list.push(now);
    }

    /// Pour limiter un débit d'actions (commentaires, messages) : renvoie
    /// `false` si le quota est atteint, sinon compte l'action de manière atomique.
    pub fn try_acquire(&self, key: &str) -> bool {
        let mut map = self.failures.lock().unwrap();
        let now = Instant::now();
        self.prune_locked(&mut map, now);
        let list = map.entry(key.to_owned()).or_default();
        list.retain(|t| now.duration_since(*t) < self.window);
        if list.len() >= self.max_failures {
            return false;
        }
        list.push(now);
        true
    }

    pub fn unrecord_one(&self, key: &str) {
        let mut map = self.failures.lock().unwrap();
        if let Some(list) = map.get_mut(key) {
            list.pop();
            if list.is_empty() {
                map.remove(key);
            }
        }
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
    fn cookies_and_origin() {
        let mut h = HeaderMap::new();
        h.insert(COOKIE, "a=1; vv_session=vv_abc ; b=2".parse().unwrap());
        assert_eq!(cookie_value(&h, SESSION_COOKIE), Some("vv_abc"));
        assert_eq!(cookie_value(&h, "c"), None);

        let base = "https://voyage.exemple.fr/";
        assert!(!same_origin(&h, base));
        h.insert(ORIGIN, "https://voyage.exemple.fr".parse().unwrap());
        assert!(same_origin(&h, base));
        h.insert(ORIGIN, "https://evil.exemple".parse().unwrap());
        assert!(!same_origin(&h, base));
        let mut h = HeaderMap::new();
        h.insert("sec-fetch-site", "same-origin".parse().unwrap());
        assert!(same_origin(&h, base));
        h.insert("sec-fetch-site", "cross-site".parse().unwrap());
        assert!(!same_origin(&h, base));
        assert_eq!(
            site_origin("http://localhost:8080/x"),
            "http://localhost:8080"
        );
    }

    #[test]
    fn username_validation() {
        assert!(validate_username("johan").is_ok());
        assert!(validate_username("a").is_err());
        assert!(validate_username("with space").is_err());
        assert!(validate_password("short").is_err());
        assert!(validate_password("long enough pw").is_ok());
        assert_eq!(clean_display_name("  Mamie   Jo "), Some("Mamie Jo".into()));
        assert_eq!(clean_display_name("   "), None);
        assert_eq!(clean_display_name(&"x".repeat(41)), None);
    }
}
