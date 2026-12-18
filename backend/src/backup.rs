//! Instantané quotidien et cohérent de la base SQLite.
//!
//! Copier le fichier SQLite pendant une écriture peut donner une copie
//! corrompue. `VACUUM INTO` produit au contraire une copie propre, que la
//! sauvegarde de l'hébergeur récupère ensuite sans risque.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Context;
use chrono::{TimeDelta, Timelike, Utc};
use sqlx::SqlitePool;

pub async fn run_backup(db: &SqlitePool, dir: &Path, keep: usize) -> anyhow::Result<PathBuf> {
    tokio::fs::create_dir_all(dir)
        .await
        .with_context(|| format!("cannot create {}", dir.display()))?;
    let name = format!("voyage-{}.sqlite", Utc::now().format("%Y%m%d-%H%M%S"));
    let target = dir.join(&name);
    let tmp = dir.join(format!("{name}.{}.tmp", uuid::Uuid::new_v4()));

    let res = sqlx::query("VACUUM INTO ?")
        .bind(tmp.to_string_lossy().into_owned())
        .execute(db)
        .await
        .context("VACUUM INTO failed");
    if let Err(err) = res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(err);
    }
    if let Err(err) = tokio::fs::rename(&tmp, &target).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(err.into());
    }

    prune(dir, keep).await?;
    Ok(target)
}

/// Garde les `keep` sauvegardes les plus récentes.
async fn prune(dir: &Path, keep: usize) -> anyhow::Result<()> {
    let mut entries = tokio::fs::read_dir(dir).await?;
    let mut backups = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("voyage-") && name.ends_with(".sqlite") {
            backups.push(entry.path());
        }
    }
    backups.sort();
    let excess = backups.len().saturating_sub(keep.max(1));
    for old in &backups[..excess] {
        tokio::fs::remove_file(old).await?;
    }
    Ok(())
}

/// Lance une sauvegarde chaque jour à l'heure donnée (UTC).
/// Efface aussi les photos abandonnées (voir `posts::cleanup_orphan_photos`).
pub fn spawn_daily(
    db: SqlitePool,
    dir: PathBuf,
    media_dir: PathBuf,
    upload_dir: PathBuf,
    hour_utc: u32,
    keep: usize,
) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(until_next(hour_utc)).await;
            match run_backup(&db, &dir, keep).await {
                Ok(path) => tracing::info!("database backup written to {}", path.display()),
                Err(err) => tracing::error!("database backup failed: {err:#}"),
            }
            match crate::posts::cleanup_orphan_photos(&db, &media_dir).await {
                Ok(0) => {}
                Ok(n) => tracing::info!("{n} orphan photos removed"),
                Err(err) => tracing::error!("photo cleanup failed: {err:#}"),
            }
            let stale = {
                let dir = upload_dir.clone();
                tokio::task::spawn_blocking(move || crate::videos::cleanup_stale_uploads(&dir))
                    .await
                    .unwrap_or(0)
            };
            if stale > 0 {
                tracing::info!("{stale} abandoned video uploads removed");
            }
            // Évite de relancer deux fois dans la même minute.
            tokio::time::sleep(Duration::from_secs(90)).await;
        }
    });
}

fn until_next(hour_utc: u32) -> Duration {
    let now = Utc::now();
    let today = now
        .with_hour(hour_utc.min(23))
        .and_then(|t| t.with_minute(0))
        .and_then(|t| t.with_second(0))
        .unwrap_or(now);
    let next = if today > now {
        today
    } else {
        today + TimeDelta::days(1)
    };
    (next - now).to_std().unwrap_or(Duration::from_secs(3600))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn backup_and_prune() {
        let dir = std::env::temp_dir().join(format!("voyage-backup-test-{}", uuid::Uuid::new_v4()));
        let db = crate::db::connect(&dir.join("db.sqlite")).await.unwrap();
        let backups = dir.join("backups");
        for i in 0..3 {
            // Noms distincts : on crée de faux anciens fichiers.
            tokio::fs::create_dir_all(&backups).await.unwrap();
            tokio::fs::write(
                backups.join(format!("voyage-2000010{i}-000000.sqlite")),
                b"x",
            )
            .await
            .unwrap();
        }
        let path = run_backup(&db, &backups, 2).await.unwrap();
        assert!(path.exists());
        let mut names: Vec<_> = std::fs::read_dir(&backups)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], "voyage-20000102-000000.sqlite");
        // La copie est une base SQLite valide contenant les tables.
        let copy = crate::db::connect(&path).await.unwrap();
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
            .fetch_one(&copy)
            .await
            .unwrap();
        assert_eq!(n, 0);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn next_backup_is_within_a_day() {
        let d = until_next(2);
        assert!(d <= Duration::from_secs(24 * 3600));
    }
}
