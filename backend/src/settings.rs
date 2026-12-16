//! Réglages du site modifiables depuis l'appli, stockés en base.
//! Sans valeur en base, la configuration du serveur s'applique.

use sqlx::SqlitePool;

use crate::AppState;

/// Délai maximal de publication accepté (une semaine).
pub const MAX_PUBLIC_DELAY_HOURS: i64 = 7 * 24;

const PUBLIC_DELAY_KEY: &str = "public_delay_hours";

/// Délai de publication en vigueur, en heures.
pub async fn public_delay_hours(state: &AppState) -> anyhow::Result<i64> {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(PUBLIC_DELAY_KEY)
        .fetch_optional(&state.db)
        .await?;
    Ok(stored
        .and_then(|v| v.parse().ok())
        .unwrap_or(state.config.public_delay_hours))
}

pub async fn set_public_delay_hours(db: &SqlitePool, hours: i64) -> anyhow::Result<()> {
    anyhow::ensure!(
        (0..=MAX_PUBLIC_DELAY_HOURS).contains(&hours),
        "le délai doit être compris entre 0 et {MAX_PUBLIC_DELAY_HOURS} heures"
    );
    sqlx::query(
        "INSERT INTO settings (key, value) VALUES (?, ?)
         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
    )
    .bind(PUBLIC_DELAY_KEY)
    .bind(hours.to_string())
    .execute(db)
    .await?;
    Ok(())
}
