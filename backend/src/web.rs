//! Site public : page carte (FR/EN), tracé en GeoJSON, fichiers statiques.

use std::time::{Duration, Instant};

use chrono::{NaiveTime, TimeZone};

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
use crate::elevation;
use crate::error::{AppError, AppResult};
use crate::posts::{self, PublicPost};
use crate::settings;
use crate::stats;
use crate::track::{self, RawPoint, Zone};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(root))
        .route("/{lang}/", get(map_page))
        .route("/{lang}", get(lang_redirect))
        .route("/{lang}/p/{id}", get(post_page))
        .merge(crate::pages::router())
        .route("/api/public/track", get(public_track))
        .route("/api/public/stats", get(public_stats))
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
    stats: StatsTexts,
}

/// Textes des statistiques et de la carte des départements.
#[derive(Serialize)]
struct StatsTexts {
    view_label: &'static str,
    view_route: &'static str,
    view_departements: &'static str,
    open: &'static str,
    title: &'static str,
    crossed: &'static str,
    slept: &'static str,
    days: &'static str,
    km: &'static str,
    departements_crossed: &'static str,
    departements_slept: &'static str,
    posts: &'static str,
    photos: &'static str,
    videos: &'static str,
    chart_title: &'static str,
    chart_hint: &'static str,
    records: &'static str,
    longest_day: &'static str,
    biggest_climb: &'static str,
    climb: &'static str,
    highest: &'static str,
    north: &'static str,
    south: &'static str,
    east: &'static str,
    west: &'static str,
    longest_stay: &'static str,
    our_departements: &'static str,
    night_one: &'static str,
    night_other: &'static str,
    day_one: &'static str,
    day_other: &'static str,
    first_visit: &'static str,
    slept_nights: &'static str,
    abroad: &'static str,
    of_total: &'static str,
    whole_route: &'static str,
    footnote: &'static str,
    source: &'static str,
    mode_foot: &'static str,
    mode_bike: &'static str,
    mode_vehicle: &'static str,
    mode_train: &'static str,
    mode_gap: &'static str,
    night_place: &'static str,
    night_place_many: &'static str,
    previous_day: &'static str,
    next_day: &'static str,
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
                stats: StatsTexts {
                    view_label: "Affichage de la carte",
                    view_route: "Trajet",
                    view_departements: "Départements",
                    open: "Statistiques",
                    title: "Le voyage en chiffres",
                    crossed: "traversé",
                    slept: "nous y avons dormi",
                    days: "jours de route",
                    km: "km parcourus",
                    departements_crossed: "départements traversés",
                    departements_slept: "départements où nous avons dormi",
                    posts: "posts",
                    photos: "photos",
                    videos: "vidéos",
                    chart_title: "Kilomètres par jour",
                    chart_hint: "Touchez une barre pour voir le trajet de ce jour-là.",
                    records: "Records",
                    longest_day: "La plus longue journée",
                    biggest_climb: "La plus grosse montée",
                    climb: "m de montée, à pied et à vélo",
                    highest: "Le point le plus haut",
                    north: "Le plus au nord",
                    south: "Le plus au sud",
                    east: "Le plus à l\u{2019}est",
                    west: "Le plus à l\u{2019}ouest",
                    longest_stay: "Le plus long séjour",
                    our_departements: "Nos départements",
                    night_one: "{n} nuit",
                    night_other: "{n} nuits",
                    day_one: "{n} jour",
                    day_other: "{n} jours",
                    first_visit: "Premier passage le {date}",
                    slept_nights: "Nous y avons dormi {nights}",
                    abroad: "hors de France",
                    of_total: "{n} sur {total}",
                    whole_route: "Revenir au trajet complet",
                    footnote: "Calculé à partir des positions déjà publiées sur la carte. Les lieux que nous gardons privés ne comptent pas, et l\u{2019}altitude donnée par le GPS est approximative. Le dénivelé vient de l\u{2019}altitude du terrain, et ne compte que la marche et le vélo.",
                    source: "Départements\u{a0}: IGN Admin Express",
                    mode_foot: "à pied",
                    mode_bike: "à vélo",
                    mode_vehicle: "voiture, bus, train",
                    mode_train: "TGV",
                    mode_gap: "sans position",
                    night_place: "Nuit du {from} au {to}",
                    night_place_many: "{nights}, du {from} au {to}",
                    previous_day: "Jour précédent",
                    next_day: "Jour suivant",
                },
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
                stats: StatsTexts {
                    view_label: "Map view",
                    view_route: "Route",
                    view_departements: "Départements",
                    open: "Statistics",
                    title: "The trip in numbers",
                    crossed: "passed through",
                    slept: "we slept there",
                    days: "days on the road",
                    km: "km travelled",
                    departements_crossed: "départements passed through",
                    departements_slept: "départements we slept in",
                    posts: "posts",
                    photos: "photos",
                    videos: "videos",
                    chart_title: "Kilometres per day",
                    chart_hint: "Tap a bar to see that day\u{2019}s route.",
                    records: "Records",
                    longest_day: "The longest day",
                    biggest_climb: "The biggest climb",
                    climb: "m climbed on foot and by bike",
                    highest: "The highest point",
                    north: "Furthest north",
                    south: "Furthest south",
                    east: "Furthest east",
                    west: "Furthest west",
                    longest_stay: "The longest stay",
                    our_departements: "Our départements",
                    night_one: "{n} night",
                    night_other: "{n} nights",
                    day_one: "{n} day",
                    day_other: "{n} days",
                    first_visit: "First visit on {date}",
                    slept_nights: "We slept here {nights}",
                    abroad: "outside France",
                    of_total: "{n} of {total}",
                    whole_route: "Back to the whole route",
                    footnote: "Based on the positions already published on the map. The places we keep private are not counted, and the altitude given by GPS is approximate. The climb comes from the terrain\u{2019}s altitude, and only counts walking and cycling.",
                    source: "Départements: IGN Admin Express",
                    mode_foot: "on foot",
                    mode_bike: "by bike",
                    mode_vehicle: "car, bus, train",
                    mode_train: "high-speed train",
                    mode_gap: "no position",
                    night_place: "Night of {from} to {to}",
                    night_place_many: "{nights}, {from} to {to}",
                    previous_day: "Previous day",
                    next_day: "Next day",
                },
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
    departements_url: String,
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
        departements_url: asset_url("departements.geojson"),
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

/// Tracé et statistiques publics, calculés ensemble (mêmes positions).
#[derive(Clone)]
struct Public {
    track: Value,
    stats: Value,
}

#[derive(Default)]
pub struct TrackCache(std::sync::Mutex<Option<(Instant, Public)>>);

impl TrackCache {
    pub fn clear(&self) {
        *self.0.lock().unwrap() = None;
    }
}

async fn public_data(state: &AppState) -> anyhow::Result<Public> {
    let cached = state
        .track_cache
        .0
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(at, _)| at.elapsed() < TRACK_CACHE_TTL)
        .map(|(_, v)| v.clone());
    if let Some(v) = cached {
        return Ok(v);
    }
    let v = compute_public(state).await?;
    *state.track_cache.0.lock().unwrap() = Some((Instant::now(), v.clone()));
    Ok(v)
}

fn cached_json(v: Value) -> Response {
    (
        [(
            CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=300"),
        )],
        Json(v),
    )
        .into_response()
}

async fn public_track(State(state): State<AppState>) -> AppResult<Response> {
    Ok(cached_json(public_data(&state).await?.track))
}

async fn public_stats(State(state): State<AppState>) -> AppResult<Response> {
    Ok(cached_json(public_data(&state).await?.stats))
}

#[derive(sqlx::FromRow)]
struct PointRow {
    recorded_at: i64,
    lat: f64,
    lon: f64,
    accuracy: Option<f64>,
    altitude: Option<f64>,
    speed: Option<f64>,
    activity: Option<String>,
}

async fn compute_public(state: &AppState) -> anyhow::Result<Public> {
    let cutoff = now_ms() - settings::public_delay_hours(state).await? * 3_600_000;
    let trip_start = settings::trip_start(&state.db).await?;
    let tz = state.config.timezone;
    // Les positions d'avant le départ (essais) ne comptent pas.
    let from = trip_start
        .and_then(|d| {
            tz.from_local_datetime(&d.and_time(NaiveTime::MIN))
                .earliest()
        })
        .map_or(i64::MIN, |dt| dt.timestamp_millis());
    let rows: Vec<PointRow> = sqlx::query_as(
        "SELECT recorded_at, lat, lon, accuracy, altitude, speed, activity FROM points
         WHERE recorded_at <= ? AND recorded_at >= ? ORDER BY recorded_at",
    )
    .bind(cutoff)
    .bind(from)
    .fetch_all(&state.db)
    .await?;
    let points: Vec<RawPoint> = rows
        .into_iter()
        .map(|r| RawPoint {
            recorded_at: r.recorded_at,
            lat: r.lat,
            lon: r.lon,
            accuracy: r.accuracy,
            altitude: r.altitude,
            speed: r.speed,
            activity: r.activity.as_deref().and_then(track::Activity::parse),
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

    let (posts, photos, videos) = posts::public_counts(state).await?;
    let extra = stats::Extra {
        trip_start,
        posts,
        photos,
        videos,
    };
    let (track, mut stats) = {
        let paths = state.matcher.paths.read().unwrap();
        (
            track::build(&points, &zones, tz, &paths),
            stats::compute(&points, &zones, tz, extra, &paths),
        )
    };
    // Les morceaux pas encore recalés le seront en arrière-plan.
    state.matcher.request(track.pending.clone());
    // Le dénivelé, une fois le tracé recalé (sinon les morceaux changent
    // encore) ; les morceaux pas encore mesurés le seront en arrière-plan.
    let (climbs, wanted) = {
        let known = state.climbs.known.read().unwrap();
        elevation::per_day(&track, &known)
    };
    if track.pending.is_empty() {
        state.climbs.request(wanted);
    }
    stats::add_climbs(&mut stats, &climbs);
    let mut track = track::to_geojson(&track);
    // Le compteur de jours part de la date de départ, si elle est choisie.
    track["stats"]["days"] = stats.days.into();
    track["stats"]["first_date"] = serde_json::to_value(stats.first_date)?;
    Ok(Public {
        track,
        stats: serde_json::to_value(&stats)?,
    })
}

// ---------------------------------------------------------------------------
// Fichiers statiques (intégrés au binaire)

#[derive(Embed)]
#[folder = "static/"]
pub(crate) struct Assets;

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
