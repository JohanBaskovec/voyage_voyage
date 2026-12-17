//! Site public : page carte (FR/EN), tracé en GeoJSON, fichiers statiques.

use std::time::{Duration, Instant};

use askama::Template;
use axum::extract::{Path, RawQuery, State};
use axum::http::header::{ACCEPT_LANGUAGE, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::{Json, Router};
use rust_embed::Embed;
use serde::Serialize;
use serde_json::Value;

use crate::AppState;
use crate::db::now_ms;
use crate::error::{AppError, AppResult};
use crate::posts::{self, PublicPost};
use crate::settings;
use crate::track::{self, RawPoint, Zone};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(root))
        .route("/{lang}/", get(map_page))
        .route("/{lang}", get(lang_redirect))
        .route("/{lang}/p/{id}", get(post_page))
        .merge(crate::pages::router())
        .route("/api/public/track", get(public_track))
        .route("/static/{*path}", get(static_file))
        .route("/healthz", get(|| async { "ok" }))
}

// ---------------------------------------------------------------------------
// Langues

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Fr,
    En,
}

impl Lang {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "fr" => Some(Lang::Fr),
            "en" => Some(Lang::En),
            _ => None,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Lang::Fr => "fr",
            Lang::En => "en",
        }
    }

    /// Choisit la langue d'après l'en-tête Accept-Language (français par défaut).
    pub fn from_accept_language(header: Option<&str>) -> Self {
        let Some(header) = header else {
            return Lang::Fr;
        };
        for part in header.split(',') {
            let tag = part
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if tag.starts_with("fr") {
                return Lang::Fr;
            }
            if tag.starts_with("en") {
                return Lang::En;
            }
        }
        Lang::Fr
    }
}

/// Textes du site.
struct Texts {
    tagline: &'static str,
    km: &'static str,
    days: &'static str,
    since: &'static str,
    delay_notice: &'static str,
    other_lang_label: &'static str,
    untitled: &'static str,
    js: JsTexts,
}

/// Textes utilisés par le JavaScript de la carte.
#[derive(Serialize)]
struct JsTexts {
    locale: &'static str,
    last_position: &'static str,
    empty: &'static str,
    error: &'static str,
    close: &'static str,
    by: &'static str,
    photos: &'static str,
    post_error: &'static str,
    play_video: &'static str,
    comments: &'static str,
    no_comments: &'static str,
    comment_placeholder: &'static str,
    publish: &'static str,
    comments_invite_only: &'static str,
    login: &'static str,
    delete: &'static str,
    delete_confirm: &'static str,
    public_note: &'static str,
    hello: &'static str,
    write_to_us: &'static str,
    account: &'static str,
    traveller: &'static str,
    errors: crate::pages::JsErrors,
}

fn texts(lang: Lang) -> Texts {
    match lang {
        Lang::Fr => Texts {
            tagline: "Notre voyage à travers la France",
            km: "km parcourus",
            days: "jours de route",
            since: "Départ le",
            delay_notice: "Par prudence, notre position est publiée avec {h} heures de décalage.",
            other_lang_label: "English",
            untitled: "Un moment du voyage",
            js: JsTexts {
                locale: "fr-FR",
                last_position: "Nous étions ici",
                empty: "Le voyage commence bientôt !",
                error: "Impossible de charger le trajet pour le moment.",
                close: "Fermer",
                by: "par",
                photos: "photos",
                post_error: "Impossible d'afficher ce post pour le moment.",
                play_video: "Lire la vidéo",
                comments: "Commentaires",
                no_comments: "Pas encore de commentaire.",
                comment_placeholder: "Écrire un commentaire…",
                publish: "Publier",
                comments_invite_only: "Les commentaires sont réservés à nos proches, sur invitation.",
                login: "Se connecter",
                delete: "Supprimer",
                delete_confirm: "Supprimer ce commentaire\u{202f}?",
                public_note: "Visible par tous les visiteurs du site.",
                hello: "Bonjour",
                write_to_us: "Nous écrire",
                account: "Mon compte",
                traveller: "en route",
                errors: crate::pages::errors(lang),
            },
        },
        Lang::En => Texts {
            tagline: "Our journey across France",
            km: "km travelled",
            days: "days on the road",
            since: "Set off on",
            delay_notice: "For our safety, our position is published with a {h}-hour delay.",
            other_lang_label: "Français",
            untitled: "A moment of the journey",
            js: JsTexts {
                locale: "en-GB",
                last_position: "We were here",
                empty: "The journey starts soon!",
                error: "The route cannot be loaded right now.",
                close: "Close",
                by: "by",
                photos: "photos",
                post_error: "This post cannot be shown right now.",
                play_video: "Play the video",
                comments: "Comments",
                no_comments: "No comments yet.",
                comment_placeholder: "Write a comment…",
                publish: "Post",
                comments_invite_only: "Comments are open to our friends and family, by invitation.",
                login: "Sign in",
                delete: "Delete",
                delete_confirm: "Delete this comment?",
                public_note: "Visible to every visitor of the site.",
                hello: "Hello",
                write_to_us: "Write to us",
                account: "My account",
                traveller: "on the road",
                errors: crate::pages::errors(lang),
            },
        },
    }
}

// ---------------------------------------------------------------------------
// Pages

#[derive(Template)]
#[template(path = "map.html")]
struct MapPage {
    lang: &'static str,
    page_title: String,
    description: String,
    page_url: String,
    og_image: Option<String>,
    /// Post à ouvrir au chargement (page /{lang}/p/{id}).
    open_post: Option<i64>,
    other_lang: &'static str,
    site_title: String,
    base_url: String,
    tagline: &'static str,
    km: &'static str,
    days: &'static str,
    since: &'static str,
    delay_notice: String,
    other_lang_label: &'static str,
    js_texts: String,
    css_url: String,
    js_url: String,
    maplibre_css_url: String,
    maplibre_js_url: String,
}

/// Politique de sécurité du contenu : seuls nos scripts s'exécutent ;
/// les tuiles de carte viennent d'OpenFreeMap.
pub(crate) const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
    img-src 'self' data: blob: https://tiles.openfreemap.org https://i.ytimg.com; \
    connect-src 'self' https://tiles.openfreemap.org; worker-src blob:; child-src blob:; \
    frame-src https://www.youtube-nocookie.com; \
    font-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

async fn root(headers: HeaderMap) -> Redirect {
    let lang =
        Lang::from_accept_language(headers.get(ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()));
    Redirect::temporary(&format!("/{}/", lang.code()))
}

async fn lang_redirect(Path(lang): Path<String>) -> AppResult<Redirect> {
    let lang = Lang::parse(&lang).ok_or(AppError::NotFound)?;
    Ok(Redirect::permanent(&format!("/{}/", lang.code())))
}

async fn map_page(State(state): State<AppState>, Path(lang): Path<String>) -> AppResult<Response> {
    let lang = Lang::parse(&lang).ok_or(AppError::NotFound)?;
    render_map(&state, lang, None).await
}

async fn post_page(
    State(state): State<AppState>,
    Path((lang, id)): Path<(String, i64)>,
) -> AppResult<Response> {
    let lang = Lang::parse(&lang).ok_or(AppError::NotFound)?;
    let post = posts::load_public_post(&state, id)
        .await?
        .ok_or(AppError::NotFound)?;
    render_map(&state, lang, Some(post)).await
}

async fn render_map(state: &AppState, lang: Lang, post: Option<PublicPost>) -> AppResult<Response> {
    let t = texts(lang);
    let base_url = state.config.base_url.trim_end_matches('/').to_owned();
    let site_title = state.config.site_title.clone();
    let (page_title, description, page_url, og_image, open_post) = match &post {
        Some(p) => (
            format!(
                "{} · {site_title}",
                if p.title.is_empty() {
                    t.untitled
                } else {
                    &p.title
                }
            ),
            if p.excerpt.is_empty() {
                t.tagline.to_owned()
            } else {
                p.excerpt.clone()
            },
            format!("{base_url}/{}/p/{}", lang.code(), p.id),
            p.photos.first().map(|ph| format!("{base_url}{}", ph.url)),
            Some(p.id),
        ),
        None => (
            format!("{site_title} · {}", t.tagline),
            t.tagline.to_owned(),
            format!("{base_url}/{}/", lang.code()),
            None,
            None,
        ),
    };
    let page = MapPage {
        lang: lang.code(),
        page_title,
        description,
        page_url,
        og_image,
        open_post,
        other_lang: if lang == Lang::Fr { "en" } else { "fr" },
        site_title,
        base_url,
        tagline: t.tagline,
        km: t.km,
        days: t.days,
        since: t.since,
        delay_notice: match settings::public_delay_hours(state).await? {
            0 => String::new(),
            h => t.delay_notice.replace("{h}", &h.to_string()),
        },
        other_lang_label: t.other_lang_label,
        // Échappe « < » pour qu'aucun texte ne puisse fermer la balise <script>.
        js_texts: serde_json::to_string(&t.js)
            .map_err(anyhow::Error::from)?
            .replace('<', "\\u003c"),
        css_url: asset_url("style.css"),
        js_url: asset_url("map.js"),
        maplibre_css_url: asset_url("vendor/maplibre-gl.css"),
        maplibre_js_url: asset_url("vendor/maplibre-gl.js"),
    };
    let html = page.render().map_err(anyhow::Error::from)?;
    Ok((
        [
            (CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=300"),
            ),
        ],
        Html(html),
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// Tracé public

/// Durée pendant laquelle le tracé calculé est gardé en mémoire.
const TRACK_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct TrackCache(std::sync::Mutex<Option<(Instant, Value)>>);

impl TrackCache {
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

async fn public_track(State(state): State<AppState>) -> AppResult<Response> {
    let cached = state
        .track_cache
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(at, _)| at.elapsed() < TRACK_CACHE_TTL)
        .map(|(_, v)| v.clone());

    let geojson = match cached {
        Some(v) => v,
        None => {
            let v = compute_public_track(&state).await?;
            *state.track_cache.0.lock().unwrap() = Some((Instant::now(), v.clone()));
            v
        }
    };
    Ok((
        [(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        )],
        Json(geojson),
    )
        .into_response())
}

pub async fn compute_public_track(state: &AppState) -> anyhow::Result<Value> {
    let cutoff = now_ms() - settings::public_delay_hours(state).await? * 3_600_000;
    let rows: Vec<(i64, f64, f64, Option<f64>)> = sqlx::query_as(
        "SELECT recorded_at, lat, lon, accuracy FROM points
         WHERE recorded_at <= ? ORDER BY recorded_at",
    )
    .bind(cutoff)
    .fetch_all(&state.db)
    .await?;
    let points: Vec<RawPoint> = rows
        .into_iter()
        .map(|(recorded_at, lat, lon, accuracy)| RawPoint {
            recorded_at,
            lat,
            lon,
            accuracy,
        })
        .collect();

    let zones: Vec<(f64, f64, f64)> =
        sqlx::query_as("SELECT lat, lon, radius_m FROM privacy_zones")
            .fetch_all(&state.db)
            .await?;
    let zones: Vec<Zone> = zones
        .into_iter()
        .map(|(lat, lon, radius_m)| Zone { lat, lon, radius_m })
        .collect();

    let track = track::build(&points, &zones, state.config.timezone);
    Ok(track::to_geojson(&track))
}

// ---------------------------------------------------------------------------
// Fichiers statiques (intégrés au binaire)

#[derive(Embed)]
#[folder = "static/"]
struct Assets;

/// URL d'un fichier statique avec une empreinte de version, pour que les
/// navigateurs puissent le garder en cache indéfiniment.
pub(crate) fn asset_url(path: &str) -> String {
    match Assets::get(path) {
        Some(file) => format!(
            "/static/{path}?v={}",
            &hex::encode(file.metadata.sha256_hash())[..10]
        ),
        None => format!("/static/{path}"),
    }
}

async fn static_file(Path(path): Path<String>, RawQuery(query): RawQuery) -> Response {
    let Some(file) = Assets::get(&path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mime = mime_guess::from_path(&path).first_or_octet_stream();
    let cache = if query.is_some_and(|q| q.starts_with("v=")) {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    };
    (
        [
            (CONTENT_TYPE, mime.as_ref().to_owned()),
            (CACHE_CONTROL, cache.to_owned()),
        ],
        file.data,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accept_language() {
        assert_eq!(Lang::from_accept_language(None), Lang::Fr);
        assert_eq!(
            Lang::from_accept_language(Some("en-US,en;q=0.9,fr;q=0.8")),
            Lang::En
        );
        assert_eq!(
            Lang::from_accept_language(Some("fr-FR,fr;q=0.9,en;q=0.8")),
            Lang::Fr
        );
        assert_eq!(Lang::from_accept_language(Some("de-DE,en;q=0.5")), Lang::En);
        assert_eq!(Lang::from_accept_language(Some("de-DE")), Lang::Fr);
    }
}
