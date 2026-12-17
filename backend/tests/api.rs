//! Tests de bout en bout de l'API et du site public.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

use voyage::auth::{self, Role};
use voyage::config::Config;
use voyage::db::{self, now_ms};
use voyage::{AppState, router};

const H: i64 = 3_600_000;

async fn setup() -> (AppState, Router) {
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
    let state = AppState::new(pool, Config::for_tests());
    let app = router(state.clone());
    (state, app)
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, body)
}

fn post(uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
    if let Some(t) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    b.body(Body::from(body.to_string())).unwrap()
}

fn get(uri: &str, token: Option<&str>) -> Request<Body> {
    let mut b = Request::get(uri);
    if let Some(t) = token {
        b = b.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    b.body(Body::empty()).unwrap()
}

async fn login(app: &Router) -> String {
    let (status, body) = send(
        app,
        post(
            "/api/v1/login",
            None,
            json!({"username": "Johan", "password": "un mot de passe solide", "device_name": "Pixel"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["user"]["username"], "johan");
    body["token"].as_str().unwrap().to_owned()
}

fn point(id: &str, recorded_at: i64, lat: f64, lon: f64) -> Value {
    json!({"client_id": id, "recorded_at": recorded_at, "lat": lat, "lon": lon, "accuracy": 8.0})
}

#[tokio::test]
async fn login_and_me() {
    let (_, app) = setup().await;
    let token = login(&app).await;

    let (status, body) = send(&app, get("/api/v1/me", Some(&token))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["user"]["display_name"], "Johan");

    let (status, _) = send(&app, get("/api/v1/me", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = send(&app, get("/api/v1/me", Some("vv_nope"))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_password_is_rejected_and_rate_limited() {
    let (_, app) = setup().await;
    let bad = json!({"username": "johan", "password": "mauvais mot de passe", "device_name": "x"});
    for _ in 0..10 {
        let (status, _) = send(&app, post("/api/v1/login", None, bad.clone())).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = send(&app, post("/api/v1/login", None, bad)).await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);

    // Un identifiant inconnu donne la même réponse qu'un mauvais mot de passe.
    let (state, app) = setup().await;
    drop(state);
    let (status, _) = send(
        &app,
        post(
            "/api/v1/login",
            None,
            json!({"username": "inconnu", "password": "un mot de passe solide", "device_name": "x"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_and_revoke_devices() {
    let (_, app) = setup().await;
    let phone = login(&app).await;
    let laptop = login(&app).await;

    let (status, body) = send(&app, get("/api/v1/devices", Some(&phone))).await;
    assert_eq!(status, StatusCode::OK);
    let devices = body["devices"].as_array().unwrap();
    assert_eq!(devices.len(), 2);
    let laptop_id = devices.iter().find(|d| d["current"] == false).unwrap()["id"]
        .as_i64()
        .unwrap();

    // Le téléphone déconnecte l'ordinateur.
    let (status, _) = send(
        &app,
        post(
            &format!("/api/v1/devices/{laptop_id}/revoke"),
            Some(&phone),
            json!({}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, get("/api/v1/me", Some(&laptop))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Déconnexion du téléphone lui-même.
    let (status, _) = send(&app, post("/api/v1/logout", Some(&phone), json!({}))).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, get("/api/v1/me", Some(&phone))).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn upload_points_is_idempotent_and_validated() {
    let (state, app) = setup().await;
    let token = login(&app).await;
    let now = now_ms();
    let batch = json!({"points": [
        point("a", now - 72 * H, 45.0, 3.0),
        point("b", now - 71 * H, 45.1, 3.0),
    ]});

    let (status, body) = send(&app, post("/api/v1/points", Some(&token), batch.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, json!({"received": 2, "inserted": 2}));

    // Renvoyer le même lot ne crée pas de doublon.
    let (status, body) = send(&app, post("/api/v1/points", Some(&token), batch)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, json!({"received": 2, "inserted": 0}));

    let (status, _) = send(
        &app,
        post(
            "/api/v1/points",
            Some(&token),
            json!({"points": [point("c", now, 95.0, 3.0)]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // L'activité détectée par le téléphone est enregistrée ; une valeur
    // inconnue (future version de l'appli) est ignorée, pas refusée.
    let mut still = point("e", now - 70 * H, 45.2, 3.0);
    still["activity"] = json!("still");
    let mut unknown = point("f", now - 69 * H, 45.3, 3.0);
    unknown["activity"] = json!("teleporting");
    let (status, body) = send(
        &app,
        post(
            "/api/v1/points",
            Some(&token),
            json!({"points": [still, unknown]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let activities: Vec<(String, Option<String>)> =
        sqlx::query_as("SELECT client_id, activity FROM points ORDER BY client_id")
            .fetch_all(&state.db)
            .await
            .unwrap();
    assert_eq!(
        activities,
        [
            ("a".into(), None),
            ("b".into(), None),
            ("e".into(), Some("still".into())),
            ("f".into(), None),
        ]
    );

    let (status, _) = send(
        &app,
        post(
            "/api/v1/points",
            None,
            json!({"points": [point("d", now, 45.0, 3.0)]}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn public_track_respects_delay_and_privacy_zones() {
    let (state, app) = setup().await;
    let token = login(&app).await;
    let now = now_ms();
    let batch = json!({"points": [
        point("1", now - 100 * H, 45.00, 3.0),
        point("2", now - 99 * H, 45.05, 3.0),
        point("3", now - 98 * H, 45.10, 3.0),  // dans la zone floue
        point("4", now - 97 * H, 45.15, 3.0),
        point("5", now - 96 * H, 45.20, 3.0),
        point("6", now - 2 * H, 46.00, 3.0),   // trop récent : pas encore public
    ]});
    let (status, _) = send(&app, post("/api/v1/points", Some(&token), batch)).await;
    assert_eq!(status, StatusCode::OK);
    sqlx::query(
        "INSERT INTO privacy_zones (label, lat, lon, radius_m) VALUES ('ami', 45.10, 3.0, 1000)",
    )
    .execute(&state.db)
    .await
    .unwrap();

    let (status, body) = send(&app, get("/api/public/track", None)).await;
    assert_eq!(status, StatusCode::OK);
    let features = body["features"].as_array().unwrap();
    let last = features
        .iter()
        .find(|f| f["properties"]["kind"] == "last")
        .unwrap();
    assert_eq!(last["geometry"]["coordinates"], json!([3.0, 45.2]));

    let all_coords: Vec<f64> = features
        .iter()
        .filter(|f| f["properties"]["kind"] == "day")
        .flat_map(|f| f["geometry"]["coordinates"].as_array().unwrap().clone())
        .flat_map(|line| line.as_array().unwrap().clone())
        .map(|c| c[1].as_f64().unwrap())
        .collect();
    assert!(!all_coords.is_empty());
    assert!(
        all_coords.iter().all(|lat| (*lat - 45.10).abs() > 0.001),
        "{all_coords:?}"
    );
    assert!(all_coords.iter().all(|lat| *lat < 46.0), "{all_coords:?}");
    assert!(body["stats"]["distance_km"].as_f64().unwrap() > 20.0);
}

#[tokio::test]
async fn public_site_pages() {
    let (_, app) = setup().await;

    let res = app
        .clone()
        .oneshot(
            Request::get("/")
                .header(header::ACCEPT_LANGUAGE, "en-GB,en;q=0.9")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(res.status().is_redirection());
    assert_eq!(res.headers()[header::LOCATION], "/en/");

    for (path, needle) in [("/fr/", "Notre voyage"), ("/en/", "Our journey")] {
        let res = app.clone().oneshot(get(path, None)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.headers().contains_key(header::CONTENT_SECURITY_POLICY));
        let html = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec())
            .unwrap();
        assert!(html.contains(needle));
        assert!(html.contains("48"));
        assert!(html.contains("/static/vendor/maplibre-gl.js?v="));
    }

    let (status, _) = send(&app, get("/de/", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let res = app
        .clone()
        .oneshot(get("/static/map.js?v=abc", None))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("immutable")
    );
    let (status, _) = send(&app, get("/static/nope.js", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn public_delay_can_be_changed_by_authors() {
    let (_, app) = setup().await;
    let token = login(&app).await;
    let now = now_ms();
    let batch = json!({"points": [
        point("a", now - 2 * H, 45.00, 3.0),
        point("b", now - H, 45.10, 3.0),
    ]});
    send(&app, post("/api/v1/points", Some(&token), batch)).await;

    let (status, _) = send(&app, get("/api/v1/settings", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, body) = send(&app, get("/api/v1/settings", Some(&token))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["public_delay_hours"], 48);
    assert_eq!(body["default_public_delay_hours"], 48);

    // Avec 48 h de délai, rien n'est encore public (et le tracé est mis en cache).
    let (_, body) = send(&app, get("/api/public/track", None)).await;
    assert!(body["stats"]["distance_km"].as_f64().unwrap_or(0.0) < 1.0);

    let (status, _) = send(
        &app,
        post(
            "/api/v1/settings",
            Some(&token),
            json!({"public_delay_hours": 200}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, body) = send(
        &app,
        post(
            "/api/v1/settings",
            Some(&token),
            json!({"public_delay_hours": 0}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["public_delay_hours"], 0);

    // Le changement s'applique tout de suite, malgré le cache.
    let (_, body) = send(&app, get("/api/public/track", None)).await;
    assert!(
        body["stats"]["distance_km"].as_f64().unwrap() > 10.0,
        "{body}"
    );

    let res = app.clone().oneshot(get("/fr/", None)).await.unwrap();
    let html = res.into_body().collect().await.unwrap().to_bytes();
    let html = String::from_utf8_lossy(&html);
    assert!(!html.contains("heures de décalage"));
}

#[tokio::test]
async fn public_stats_and_trip_start() {
    let (_, app) = setup().await;
    let token = login(&app).await;
    let set = |body: Value| post("/api/v1/settings", Some(&token), body);
    send(&app, set(json!({"public_delay_hours": 0}))).await;

    // Il y a trois jours, des essais à Paris ; puis, avant-hier et hier,
    // Pau → Bayonne. Un point par heure suffit ici.
    let day = 24 * H;
    let base = now_ms() - 3 * day;
    let mut pts = vec![point("essai", base, 48.8566, 2.3522)];
    for k in 0..=10 {
        let f = k as f64 / 10.0;
        let (lat, lon) = (
            43.2951 + (43.4929 - 43.2951) * f,
            -0.3708 + (-1.4748 + 0.3708) * f,
        );
        pts.push(point(&format!("p{k}"), base + day + k * H, lat, lon));
    }
    pts.push(point("fin", base + 2 * day, 43.4929, -1.4748));
    send(
        &app,
        post("/api/v1/points", Some(&token), json!({ "points": pts })),
    )
    .await;

    let (status, s) = send(&app, get("/api/public/stats", None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["departements"]["total"], 96);
    let codes: Vec<&str> = s["departements"]["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["64", "75"]);
    assert!(s["distance_km"].as_f64().unwrap() > 600.0, "{s}");
    assert_eq!(s["posts"], 0);
    assert!(s["records"]["north"]["departement"] == "Paris");

    // Date de départ : les essais disparaissent du tracé et des statistiques.
    let start = chrono::DateTime::from_timestamp_millis(base + day)
        .unwrap()
        .with_timezone(&chrono_tz::Europe::Paris)
        .date_naive()
        .to_string();
    let (status, body) = send(&app, set(json!({"trip_start": "demain"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, body) = send(&app, set(json!({"trip_start": start}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["trip_start"], start.as_str());

    let (_, s) = send(&app, get("/api/public/stats", None)).await;
    assert_eq!(s["departements"]["crossed"], 1);
    assert_eq!(s["departements"]["list"][0]["name"], "Pyrénées-Atlantiques");
    assert!(s["distance_km"].as_f64().unwrap() < 150.0, "{s}");
    assert_eq!(s["first_date"], start.as_str());
    let (_, track) = send(&app, get("/api/public/track", None)).await;
    assert_eq!(track["stats"]["first_date"], start.as_str());
    assert_eq!(track["stats"]["days"], s["days"]);

    // Effacer la date remet tout.
    let (_, body) = send(&app, set(json!({"trip_start": ""}))).await;
    assert_eq!(body["trip_start"], Value::Null);
    let (_, s) = send(&app, get("/api/public/stats", None)).await;
    assert_eq!(s["departements"]["crossed"], 2);
}
