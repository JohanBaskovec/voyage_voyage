use std::net::SocketAddr;
use std::path::PathBuf;

use chrono_tz::Tz;
use clap::Args;

/// Réglages du serveur. Chaque option peut aussi être donnée par variable
/// d'environnement (sur le VPS : `etc/voyage/voyage.env` du dépôt
/// https://github.com/JohanBaskovec/server).
#[derive(Args, Debug, Clone)]
pub struct Config {
    /// Dossier des données : base SQLite, sauvegardes, plus tard les médias.
    #[arg(long, env = "VOYAGE_DATA_DIR", default_value = "./data", global = true)]
    pub data_dir: PathBuf,

    /// Adresse d'écoute (Caddy se place devant et gère le HTTPS).
    #[arg(
        long,
        env = "VOYAGE_BIND",
        default_value = "127.0.0.1:8080",
        global = true
    )]
    pub bind: SocketAddr,

    /// URL publique du site, utilisée pour les liens de partage.
    #[arg(
        long,
        env = "VOYAGE_BASE_URL",
        default_value = "https://voyage.johanbaskovec.fr",
        global = true
    )]
    pub base_url: String,

    /// Titre affiché sur le site.
    #[arg(
        long,
        env = "VOYAGE_SITE_TITLE",
        default_value = "Voyage Voyage",
        global = true
    )]
    pub site_title: String,

    /// Délai avant qu'une position soit visible publiquement, en heures.
    /// Valeur par défaut : les auteurs peuvent le changer depuis l'appli.
    #[arg(
        long,
        env = "VOYAGE_PUBLIC_DELAY_HOURS",
        default_value_t = 48,
        global = true
    )]
    pub public_delay_hours: i64,

    /// Fuseau horaire utilisé pour découper le trajet en journées.
    #[arg(
        long,
        env = "VOYAGE_TIMEZONE",
        default_value = "Europe/Paris",
        global = true
    )]
    pub timezone: Tz,

    /// Faire confiance à l'en-tête X-Forwarded-For (à activer derrière Caddy).
    #[arg(
        long,
        env = "VOYAGE_TRUST_PROXY",
        default_value_t = false,
        global = true
    )]
    pub trust_proxy: bool,

    /// Heure (UTC) de la sauvegarde quotidienne de la base.
    /// À placer un peu avant la sauvegarde de l'hébergeur.
    #[arg(
        long,
        env = "VOYAGE_BACKUP_HOUR_UTC",
        default_value_t = 2,
        global = true
    )]
    pub backup_hour_utc: u32,

    /// Nombre de sauvegardes quotidiennes conservées.
    #[arg(long, env = "VOYAGE_BACKUP_KEEP", default_value_t = 7, global = true)]
    pub backup_keep: usize,

    /// Adresse de Valhalla (ex. http://127.0.0.1:8002), pour que le tracé
    /// suive les chemins. Sans elle, le tracé relie les positions en ligne
    /// droite.
    #[arg(long, env = "VOYAGE_VALHALLA_URL", global = true)]
    pub valhalla_url: Option<String>,
}

impl Config {
    pub fn db_path(&self) -> PathBuf {
        self.data_dir.join("voyage.sqlite")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    /// Vidéos en cours d'envoi.
    pub fn upload_dir(&self) -> PathBuf {
        self.data_dir.join("uploads")
    }

    /// Photos redimensionnées.
    pub fn media_dir(&self) -> PathBuf {
        self.data_dir.join("media")
    }

    /// Photos privées des fiches contacts (jamais servies publiquement).
    pub fn contacts_dir(&self) -> PathBuf {
        self.data_dir.join("contacts")
    }

    /// Configuration pour les tests.
    pub fn for_tests() -> Self {
        Config {
            data_dir: std::env::temp_dir().join(format!("voyage-test-{}", uuid::Uuid::new_v4())),
            bind: "127.0.0.1:0".parse().unwrap(),
            base_url: "http://localhost".into(),
            site_title: "Voyage Voyage".into(),
            public_delay_hours: 48,
            timezone: chrono_tz::Europe::Paris,
            trust_proxy: false,
            backup_hour_utc: 2,
            backup_keep: 7,
            valhalla_url: None,
        }
    }
}
