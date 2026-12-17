use std::net::SocketAddr;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use voyage::auth::{self, Role};
use voyage::config::Config;
use voyage::{AppState, backup, db};

#[derive(Parser)]
#[command(name = "voyage", about = "Serveur du carnet de voyage", version)]
struct Cli {
    #[command(flatten)]
    config: Config,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Lance le serveur web.
    Serve,
    /// Gère les comptes.
    #[command(subcommand)]
    User(UserCommand),
    /// Gère les zones floues (lieux jamais publiés sur la carte).
    #[command(subcommand)]
    Zone(ZoneCommand),
    /// Fait une sauvegarde immédiate de la base.
    Backup,
}

#[derive(Subcommand)]
enum UserCommand {
    /// Crée un compte auteur (le mot de passe est demandé au clavier).
    Add {
        username: String,
        /// Nom affiché sur le site (par défaut : l'identifiant).
        #[arg(long)]
        display_name: Option<String>,
        /// Lit le mot de passe sur l'entrée standard (scripts, tests
        /// automatiques) au lieu de le demander au clavier.
        #[arg(long)]
        password_stdin: bool,
    },
    /// Change le mot de passe d'un compte et déconnecte tous ses appareils.
    Passwd { username: String },
    /// Liste les comptes.
    List,
}

#[derive(Subcommand)]
enum ZoneCommand {
    /// Ajoute une zone : aucun point situé dans ce cercle n'est publié.
    Add {
        /// Nom pour s'y retrouver (ex. « Chez Mamie »).
        label: String,
        #[arg(long, allow_negative_numbers = true)]
        lat: f64,
        #[arg(long, allow_negative_numbers = true)]
        lon: f64,
        /// Rayon en mètres.
        #[arg(long, default_value_t = 500.0)]
        radius: f64,
    },
    /// Liste les zones.
    List,
    /// Supprime une zone.
    Remove { id: i64 },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("voyage=info,tower_http=info")),
        )
        .init();

    let cli = Cli::parse();
    let config = cli.config;
    let pool = db::connect(&config.db_path()).await?;

    match cli.command {
        Command::Serve => serve(pool, config).await,
        Command::User(cmd) => user_command(&pool, cmd).await,
        Command::Zone(cmd) => zone_command(&pool, cmd).await,
        Command::Backup => {
            let path = backup::run_backup(&pool, &config.backup_dir(), config.backup_keep).await?;
            println!("Sauvegarde écrite : {}", path.display());
            Ok(())
        }
    }
}

async fn serve(pool: sqlx::SqlitePool, config: Config) -> anyhow::Result<()> {
    backup::spawn_daily(
        pool.clone(),
        config.backup_dir(),
        config.media_dir(),
        config.upload_dir(),
        config.backup_hour_utc,
        config.backup_keep,
    );
    let bind = config.bind;
    let state = AppState::new(pool, config);
    // Tracé qui suit les chemins : résultats déjà calculés, puis la suite en
    // arrière-plan.
    state.matcher.load(&state.db).await?;
    let cache = state.track_cache.clone();
    voyage::matching::spawn(state.matcher.clone(), state.db.clone(), move || {
        cache.clear()
    });
    // Dénivelé, de même.
    state.climbs.load(&state.db).await?;
    let cache = state.track_cache.clone();
    voyage::elevation::spawn(state.climbs.clone(), state.db.clone(), move || {
        cache.clear()
    });
    let app = voyage::router(state);
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .with_context(|| format!("cannot listen on {bind}"))?;
    tracing::info!("listening on http://{bind}");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c().await.ok();
    };
    let terminate = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("shutting down");
}

fn ask_new_password() -> anyhow::Result<String> {
    let password = rpassword::prompt_password("Mot de passe : ")?;
    if let Err(msg) = auth::validate_password(&password) {
        bail!(msg);
    }
    let confirm = rpassword::prompt_password("Confirmation : ")?;
    if password != confirm {
        bail!("les deux mots de passe ne correspondent pas");
    }
    Ok(password)
}

fn read_password_stdin() -> anyhow::Result<String> {
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let password = line.trim_end_matches(['\r', '\n']).to_owned();
    if let Err(msg) = auth::validate_password(&password) {
        bail!(msg);
    }
    Ok(password)
}

async fn user_command(pool: &sqlx::SqlitePool, cmd: UserCommand) -> anyhow::Result<()> {
    match cmd {
        UserCommand::Add {
            username,
            display_name,
            password_stdin,
        } => {
            auth::validate_username(&username).map_err(anyhow::Error::msg)?;
            let password = if password_stdin {
                read_password_stdin()?
            } else {
                ask_new_password()?
            };
            let display_name = display_name.unwrap_or_else(|| username.clone());
            auth::create_user(pool, &username, &display_name, &password, Role::Author).await?;
            println!("Compte « {username} » créé.");
        }
        UserCommand::Passwd { username } => {
            let password = ask_new_password()?;
            auth::set_password(pool, &username, &password).await?;
            println!("Mot de passe changé, tous les appareils de « {username} » sont déconnectés.");
        }
        UserCommand::List => {
            let users: Vec<(i64, String, String, String)> =
                sqlx::query_as("SELECT id, username, display_name, role FROM users ORDER BY id")
                    .fetch_all(pool)
                    .await?;
            for (id, username, display_name, role) in users {
                println!("{id:>4}  {username:<20} {display_name:<20} {role}");
            }
        }
    }
    Ok(())
}

async fn zone_command(pool: &sqlx::SqlitePool, cmd: ZoneCommand) -> anyhow::Result<()> {
    match cmd {
        ZoneCommand::Add {
            label,
            lat,
            lon,
            radius,
        } => {
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) || radius <= 0.0 {
                bail!("coordonnées ou rayon invalides");
            }
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO privacy_zones (label, lat, lon, radius_m) VALUES (?, ?, ?, ?)
                 RETURNING id",
            )
            .bind(&label)
            .bind(lat)
            .bind(lon)
            .bind(radius)
            .fetch_one(pool)
            .await?;
            println!("Zone {id} « {label} » ajoutée ({radius} m).");
        }
        ZoneCommand::List => {
            let zones: Vec<(i64, String, f64, f64, f64)> = sqlx::query_as(
                "SELECT id, label, lat, lon, radius_m FROM privacy_zones ORDER BY id",
            )
            .fetch_all(pool)
            .await?;
            for (id, label, lat, lon, r) in zones {
                println!("{id:>4}  {label:<30} {lat:.5}, {lon:.5}  {r} m");
            }
        }
        ZoneCommand::Remove { id } => {
            let n = sqlx::query("DELETE FROM privacy_zones WHERE id = ?")
                .bind(id)
                .execute(pool)
                .await?
                .rows_affected();
            if n == 0 {
                bail!("aucune zone {id}");
            }
            println!("Zone {id} supprimée.");
        }
    }
    Ok(())
}
