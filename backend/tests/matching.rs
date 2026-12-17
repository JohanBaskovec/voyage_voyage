//! Tracé qui suit les chemins, et dénivelé, contre un vrai Valhalla.
//!
//! Lancé seulement si `VOYAGE_TEST_VALHALLA` donne son adresse, avec les
//! tuiles du Liechtenstein et leur altitude (voir tests/valhalla.sh) :
//!   VOYAGE_TEST_VALHALLA=http://127.0.0.1:8002 cargo test --test matching

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use voyage::auth::{self, Role};
use voyage::config::Config;
use voyage::db::{self, now_ms};
use voyage::matching::decode_polyline;
use voyage::track::haversine_m;
use voyage::{AppState, router};

fn valhalla() -> Option<String> {
    let url = std::env::var("VOYAGE_TEST_VALHALLA").ok()?;
    Some(url).filter(|u| !u.is_empty())
}

async fn setup(url: &str) -> (AppState, Router, String) {
    let pool = db::connect_memory().await.unwrap();
    auth::create_user(
        &pool,
        "johan",
        "Johan",
        "un mot de passe solide",
        Role::Author,
    )
    .await
    .unwrap();
    let mut config = Config::for_tests();
    config.valhalla_url = Some(url.to_owned());
    let state = AppState::new(pool, config);
    state.matcher.load(&state.db).await.unwrap();
    state.climbs.load(&state.db).await.unwrap();
    let app = router(state.clone());
    let (_, body) = send(
        &app,
        Request::post("/api/v1/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                json!({"username": "johan", "password": "un mot de passe solide", "device_name": "t"})
                    .to_string(),
            ))
            .unwrap(),
    )
    .await;
    let token = body["token"].as_str().unwrap().to_owned();
    (state, app, token)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn public_track(app: &Router) -> Value {
    let (status, body) = send(
        app,
        Request::get("/api/public/track")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    body
}

/// Toutes les coordonnées (lat, lon) dessinées.
fn drawn(track: &Value) -> Vec<(f64, f64)> {
    track["features"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["properties"]["kind"] == "day")
        .flat_map(|f| f["geometry"]["coordinates"].as_array().unwrap().clone())
        .map(|c| (c[1].as_f64().unwrap(), c[0].as_f64().unwrap()))
        .collect()
}

/// Distance d'un point à une ligne brisée (mètres, projection locale).
fn distance_to_line(p: (f64, f64), line: &[(f64, f64)]) -> f64 {
    let k = 111_195.0;
    let c = p.0.to_radians().cos();
    let xy = |q: (f64, f64)| (q.1 * k * c, q.0 * k);
    let (px, py) = xy(p);
    line.windows(2)
        .map(|w| {
            let ((ax, ay), (bx, by)) = (xy(w[0]), xy(w[1]));
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 {
                (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            ((px - ax - t * dx).powi(2) + (py - ay - t * dy).powi(2)).sqrt()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Le vrai chemin à pied de Vaduz à Schaan, d'après Valhalla lui-même.
async fn ground_truth(url: &str) -> Vec<(f64, f64)> {
    route(url, (47.1650, 9.5096), "pedestrian").await
}

/// Un chemin depuis Vaduz, d'après Valhalla.
async fn route(url: &str, to: (f64, f64), costing: &str) -> Vec<(f64, f64)> {
    let body = json!({
        "locations": [{"lat": 47.1410, "lon": 9.5209}, {"lat": to.0, "lon": to.1}],
        "costing": costing,
    });
    let resp: Value = reqwest::Client::new()
        .post(format!("{url}/route"))
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    decode_polyline(resp["trip"]["legs"][0]["shape"].as_str().unwrap()).unwrap()
}

/// Une position tous les 100 m le long du chemin, à 1,4 m/s, avec un bruit
/// GPS de ±15 m (reproductible).
fn sample(route: &[(f64, f64)]) -> Vec<(f64, f64, f64)> {
    sample_at(route, 1.4)
}

fn sample_at(route: &[(f64, f64)], speed: f64) -> Vec<(f64, f64, f64)> {
    let mut seed = 7u64;
    let mut noise = || {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 11) as f64 / (1u64 << 53) as f64 - 0.5) * 30.0
    };
    let mut out = Vec::new();
    let (mut along, mut next) = (0.0, 0.0);
    for w in route.windows(2) {
        let d = haversine_m(w[0].0, w[0].1, w[1].0, w[1].1);
        while next <= along + d && d > 0.0 {
            let f = (next - along) / d;
            let lat = w[0].0 + (w[1].0 - w[0].0) * f + noise() / 111_195.0;
            let lon = w[0].1 + (w[1].1 - w[0].1) * f + noise() / 75_800.0;
            out.push((lat, lon, next / speed));
            next += 100.0;
        }
        along += d;
    }
    out
}

#[tokio::test]
async fn the_track_follows_the_streets() {
    let Some(url) = valhalla() else {
        eprintln!("VOYAGE_TEST_VALHALLA absent : test sauté");
        return;
    };
    let route = ground_truth(&url).await;
    let route_m: f64 = route
        .windows(2)
        .map(|w| haversine_m(w[0].0, w[0].1, w[1].0, w[1].1))
        .sum();
    let mut samples = sample(&route);
    // Un détour à pied au milieu : 400 m vers l'est et retour, une position
    // tous les 100 m. Le tracé doit y aller (ligne droite si aucun chemin, ou
    // le chemin tout proche s'il y en a un).
    let mid = samples.len() / 2;
    let (lat0, lon0, t0) = samples[mid];
    let excursion: Vec<(f64, f64, f64)> = [1, 2, 3, 4, 3, 2, 1]
        .iter()
        .enumerate()
        .map(|(i, &k)| {
            (
                lat0,
                lon0 + k as f64 * 100.0 / 75_800.0,
                t0 + (i + 1) as f64 * 72.0,
            )
        })
        .collect();
    let off = excursion[3];
    for s in &mut samples[mid + 1..] {
        s.2 += 8.0 * 72.0;
    }
    samples.splice(mid + 1..mid + 1, excursion);
    let (state, app, token) = setup(&url).await;
    let start = now_ms() - 72 * 3_600_000;
    let points: Vec<Value> = samples
        .iter()
        .enumerate()
        .map(|(i, &(lat, lon, t))| {
            json!({"client_id": format!("p{i}"), "recorded_at": start + (t * 1000.0) as i64,
                   "lat": lat, "lon": lon, "accuracy": 12.0, "speed": 1.4, "activity": "walking"})
        })
        .collect();
    let (status, _) = send(
        &app,
        Request::post("/api/v1/points")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({ "points": points }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Avant le recalage : des lignes droites entre les positions.
    let before = drawn(&public_track(&app).await);
    let straight_km = public_track(&app).await["stats"]["distance_km"]
        .as_f64()
        .unwrap();

    // La tâche de fond fait ce travail ; ici on l'appelle directement.
    let client = reqwest::Client::new();
    let done = state.matcher.process(&state.db, &client).await.unwrap();
    assert!(done >= samples.len() / 2, "{done}");
    state.track_cache.clear();

    let track = public_track(&app).await;
    let after = drawn(&track);
    assert_ne!(after, before);

    // Hors du détour, le tracé colle au vrai chemin (à quelques mètres près),
    // alors que les positions GPS en étaient jusqu'à 20 m.
    let near_off = |p: (f64, f64)| haversine_m(p.0, p.1, off.0, off.1) < 450.0;
    let far: Vec<f64> = after
        .iter()
        .filter(|&&p| !near_off(p))
        .map(|&p| distance_to_line(p, &route))
        .collect();
    let worst = far.iter().copied().fold(0.0, f64::max);
    assert!(worst < 8.0, "jusqu'à {worst:.1} m du vrai chemin");
    let gps_worst = samples
        .iter()
        .filter(|s| !near_off((s.0, s.1)))
        .map(|s| distance_to_line((s.0, s.1), &route))
        .fold(0.0, f64::max);
    assert!(
        gps_worst > 10.0,
        "le bruit simulé doit se voir : {gps_worst:.1} m"
    );

    // Le détour hors chemin reste dessiné : le tracé passe tout près.
    let closest = after
        .iter()
        .map(|&p| haversine_m(p.0, p.1, off.0, off.1))
        .fold(f64::INFINITY, f64::min);
    assert!(closest < 60.0, "le détour a disparu ({closest:.0} m)");

    // Les kilomètres suivent les chemins : plus que les lignes droites, et
    // proches du vrai trajet (+ l'aller-retour de 800 m).
    let km = track["stats"]["distance_km"].as_f64().unwrap();
    assert!(km >= straight_km, "{km} < {straight_km}");
    let expected = (route_m + 800.0) / 1000.0;
    assert!(
        (km - expected).abs() < 0.25 * expected,
        "{km} km, attendu ≈ {expected:.1}"
    );

    // Les résultats sont gardés : après un redémarrage, même tracé, sans
    // rien redemander.
    let restarted = AppState::new(state.db.clone(), {
        let mut c = Config::for_tests();
        c.valhalla_url = Some(url.clone());
        c
    });
    restarted.matcher.load(&restarted.db).await.unwrap();
    let app2 = router(restarted.clone());
    assert_eq!(drawn(&public_track(&app2).await), after);
    assert_eq!(
        restarted
            .matcher
            .process(&restarted.db, &client)
            .await
            .unwrap(),
        0
    );
}

async fn post_points(app: &Router, token: &str, points: Vec<Value>) {
    let (status, _) = send(
        app,
        Request::post("/api/v1/points")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({ "points": points }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

async fn public_stats(app: &Router) -> Value {
    let (status, body) = send(
        app,
        Request::get("/api/public/stats")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    body
}

#[tokio::test]
async fn the_climb_by_bike_comes_from_the_terrain() {
    let Some(url) = valhalla() else {
        eprintln!("VOYAGE_TEST_VALHALLA absent : test sauté");
        return;
    };
    // À vélo de Vaduz (≈ 455 m) à Triesenberg (≈ 890 m), ≈ 10 km.
    let route = route(&url, (47.1180, 9.5440), "bicycle").await;
    let (state, app, token) = setup(&url).await;
    let start = now_ms() - 72 * 3_600_000;
    let points: Vec<Value> = sample_at(&route, 4.0)
        .iter()
        .enumerate()
        .map(|(i, &(lat, lon, t))| {
            json!({"client_id": format!("b{i}"), "recorded_at": start + (t * 1000.0) as i64,
                   "lat": lat, "lon": lon, "accuracy": 12.0, "speed": 4.0, "activity": "cycling"})
        })
        .collect();
    post_points(&app, &token, points).await;

    // D'abord le recalage, puis l'altitude des morceaux recalés.
    let client = reqwest::Client::new();
    assert_eq!(public_stats(&app).await["climb_m"], 0.0);
    state.matcher.process(&state.db, &client).await.unwrap();
    state.track_cache.clear();
    assert_eq!(public_stats(&app).await["climb_m"], 0.0);
    let measured = state.climbs.process(&state.db, &client).await.unwrap();
    assert!(measured >= 1, "{measured}");
    state.track_cache.clear();

    let stats = public_stats(&app).await;
    let climb = stats["climb_m"].as_f64().unwrap();
    assert!((380.0..=560.0).contains(&climb), "{climb} m montés");
    let day = stats["daily"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["climb_m"].as_f64().is_some())
        .unwrap();
    assert_eq!(day["climb_m"].as_f64().unwrap(), climb);
    assert_eq!(stats["records"]["biggest_climb"]["date"], day["date"]);

    // Gardé : après un redémarrage, rien à redemander.
    let restarted = AppState::new(state.db.clone(), {
        let mut c = Config::for_tests();
        c.valhalla_url = Some(url.clone());
        c
    });
    restarted.matcher.load(&restarted.db).await.unwrap();
    restarted.climbs.load(&restarted.db).await.unwrap();
    let app2 = router(restarted.clone());
    assert_eq!(public_stats(&app2).await["climb_m"], climb);
    assert_eq!(
        restarted
            .climbs
            .process(&restarted.db, &client)
            .await
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn without_terrain_heights_nothing_is_kept() {
    let Some(url) = valhalla() else {
        eprintln!("VOYAGE_TEST_VALHALLA absent : test sauté");
        return;
    };
    // Une balade à Paris : Valhalla de test n'y a ni rues ni altitudes.
    let (state, app, token) = setup(&url).await;
    let start = now_ms() - 72 * 3_600_000;
    let points: Vec<Value> = (0..20)
        .map(|i| {
            json!({"client_id": format!("w{i}"), "recorded_at": start + i * 72_000,
                   "lat": 48.85 + i as f64 * 0.001, "lon": 2.35, "accuracy": 10.0,
                   "speed": 1.4, "activity": "walking"})
        })
        .collect();
    post_points(&app, &token, points).await;
    let client = reqwest::Client::new();
    public_stats(&app).await;
    state.matcher.process(&state.db, &client).await.unwrap();
    state.track_cache.clear();
    public_stats(&app).await;
    // Valhalla ne sait rien de l'altitude ici : on réessaiera plus tard.
    assert!(state.climbs.process(&state.db, &client).await.is_err());
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM piece_climbs")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(public_stats(&app).await["climb_m"], 0.0);
}

#[tokio::test]
async fn without_valhalla_lines_stay_straight() {
    // Adresse injoignable : le site marche, en lignes droites.
    let (state, app, token) = setup("http://127.0.0.1:9").await;
    let start = now_ms() - 72 * 3_600_000;
    let points: Vec<Value> = (0..5)
        .map(|i| {
            json!({"client_id": format!("q{i}"), "recorded_at": start + i * 60_000,
                   "lat": 47.14 + i as f64 * 0.001, "lon": 9.52, "accuracy": 10.0})
        })
        .collect();
    send(
        &app,
        Request::post("/api/v1/points")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(json!({ "points": points }).to_string()))
            .unwrap(),
    )
    .await;
    assert_eq!(drawn(&public_track(&app).await).len(), 2);
    let client = reqwest::Client::new();
    assert!(state.matcher.process(&state.db, &client).await.is_err());
    // Rien n'est enregistré : on réessaiera.
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM matched_legs")
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert_eq!(drawn(&public_track(&app).await).len(), 2);
}
