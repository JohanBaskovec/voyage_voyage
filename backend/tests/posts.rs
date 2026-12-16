//! Tests de bout en bout des posts et des photos.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use image::{DynamicImage, ImageBuffer, Rgb};
use serde_json::{Value, json};
use tower::ServiceExt;

use voyage::auth::{self, Role};
use voyage::config::Config;
use voyage::db::{self, now_ms};
use voyage::{AppState, router};

const H: i64 = 3_600_000;

async fn setup() -> (AppState, Router, String) {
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
    let (status, body) = send(
        &app,
        json_req(
            "POST",
            "/api/v1/login",
            None,
            json!({"username": "johan", "password": "un mot de passe solide", "device_name": "t"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = body["token"].as_str().unwrap().to_owned();
    (state, app, token)
}

async fn raw(app: &Router, req: Request<Body>) -> (StatusCode, Vec<u8>) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, Value) {
    let (status, bytes) = raw(app, req).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn json_req(method: &str, uri: &str, token: Option<&str>, body: Value) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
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

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_fn(w, h, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 90])
    }));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

async fn upload(app: &Router, token: &str, client_id: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
    send(
        app,
        Request::post(format!("/api/v1/photos?client_id={client_id}"))
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(bytes))
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn photo_upload_is_resized_and_idempotent() {
    let (_, app, token) = setup().await;
    let (status, photo) = upload(&app, &token, "ph-1", jpeg(3000, 2000)).await;
    assert_eq!(status, StatusCode::OK, "{photo}");
    assert_eq!(photo["width"], 2048);
    assert_eq!(photo["height"], 1365);

    // Renvoi après coupure : même photo, pas de doublon.
    let (status, again) = upload(&app, &token, "ph-1", jpeg(3000, 2000)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(again["id"], photo["id"]);
    assert_eq!(again["url"], photo["url"]);

    let (status, bytes) = raw(&app, get(photo["thumb_url"].as_str().unwrap(), None)).await;
    assert_eq!(status, StatusCode::OK);
    let thumb = image::load_from_memory(&bytes).unwrap();
    assert_eq!(thumb.width(), 480);

    let (status, _) = upload(&app, &token, "ph-2", b"pas une image".to_vec()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &app,
        Request::post("/api/v1/photos?client_id=x")
            .body(Body::from(jpeg(10, 10)))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = raw(&app, get("/media/../voyage.sqlite", None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn posts_follow_the_publication_delay() {
    let (state, app, token) = setup().await;
    let (_, photo) = upload(&app, &token, "ph-a", jpeg(800, 600)).await;
    let now = now_ms();

    let old = json!({
        "client_id": "post-old", "title": "Le Mont-Saint-Michel",
        "body": "Une **marée** incroyable.\n\n<script>alert(1)</script>",
        "lat": 48.636, "lon": -1.511, "happened_at": now - 72 * H,
        "photos": [{"id": photo["id"], "caption": "Au loin"}]
    });
    let (status, saved) = send(&app, json_req("POST", "/api/v1/posts", Some(&token), old)).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["public"], true);
    assert_eq!(saved["author"]["display_name"], "Johan");
    assert_eq!(saved["photos"][0]["caption"], "Au loin");
    let old_id = saved["id"].as_i64().unwrap();

    let recent = json!({
        "client_id": "post-recent", "body": "Pas encore public",
        "lat": 47.0, "lon": 2.0, "happened_at": now - H
    });
    let (_, recent_saved) = send(
        &app,
        json_req("POST", "/api/v1/posts", Some(&token), recent),
    )
    .await;
    assert_eq!(recent_saved["public"], false);
    let recent_id = recent_saved["id"].as_i64().unwrap();

    let urgent = json!({
        "client_id": "post-now", "title": "Tout de suite", "lat": 46.0, "lon": 1.0,
        "happened_at": now - H, "publish_now": true
    });
    let (status, _) = send(
        &app,
        json_req("POST", "/api/v1/posts", Some(&token), urgent),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Carte publique : le post récent n'y est pas encore.
    let (_, map) = send(&app, get("/api/public/posts", None)).await;
    let titles: Vec<&str> = map["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["properties"]["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Le Mont-Saint-Michel", "Tout de suite"]);
    assert_eq!(map["features"][0]["properties"]["photo_count"], 1);
    assert!(
        map["features"][0]["properties"]["thumb"]
            .as_str()
            .unwrap()
            .ends_with("-s.jpg")
    );

    let (status, post) = send(&app, get(&format!("/api/public/posts/{old_id}"), None)).await;
    assert_eq!(status, StatusCode::OK);
    let html = post["html"].as_str().unwrap();
    assert!(html.contains("<strong>marée</strong>"));
    assert!(!html.contains("<script"));
    let (status, _) = send(&app, get(&format!("/api/public/posts/{recent_id}"), None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Page partageable, avec aperçu pour les messageries.
    let (status, page) = raw(&app, get(&format!("/fr/p/{old_id}"), None)).await;
    assert_eq!(status, StatusCode::OK);
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("<title>Le Mont-Saint-Michel"), "{page}");
    assert!(page.contains(r#"property="og:image" content="http://localhost/media/"#));
    let (status, _) = raw(&app, get(&format!("/fr/p/{recent_id}"), None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Les auteurs voient tout.
    let (_, list) = send(&app, get("/api/v1/posts", Some(&token))).await;
    assert_eq!(list["posts"].as_array().unwrap().len(), 3);
    let (status, _) = send(&app, get("/api/v1/posts", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Délai à zéro : tout devient public.
    voyage::settings::set_public_delay_hours(&state.db, 0)
        .await
        .unwrap();
    let (status, _) = send(&app, get(&format!("/api/public/posts/{recent_id}"), None)).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn editing_and_deleting_posts() {
    let (state, app, token) = setup().await;
    let (_, a) = upload(&app, &token, "ph-1", jpeg(100, 100)).await;
    let (_, b) = upload(&app, &token, "ph-2", jpeg(100, 100)).await;
    let now = now_ms();
    let mut post = json!({
        "client_id": "p1", "title": "Avant", "lat": 45.0, "lon": 3.0,
        "happened_at": now - 72 * H,
        "photos": [{"id": a["id"]}, {"id": b["id"]}]
    });
    let (_, first) = send(
        &app,
        json_req("POST", "/api/v1/posts", Some(&token), post.clone()),
    )
    .await;

    // Même client_id : mise à jour, photos réordonnées et une retirée.
    post["title"] = json!("Après");
    post["photos"] = json!([{"id": b["id"], "caption": "seule"}]);
    let (status, second) = send(
        &app,
        json_req("POST", "/api/v1/posts", Some(&token), post.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["title"], "Après");
    assert_eq!(second["photos"].as_array().unwrap().len(), 1);
    assert_eq!(second["photos"][0]["id"], b["id"]);

    post["photos"] = json!([{"id": 9999}]);
    let (status, _) = send(
        &app,
        json_req("POST", "/api/v1/posts", Some(&token), post.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &app,
        json_req(
            "POST",
            "/api/v1/posts",
            Some(&token),
            json!({
                "client_id": "vide", "lat": 45.0, "lon": 3.0, "happened_at": now
            }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let id = first["id"].as_i64().unwrap();
    let del = Request::delete(format!("/api/v1/posts/{id}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    assert_eq!(raw(&app, del).await.0, StatusCode::NO_CONTENT);
    let (status, _) = send(&app, get(&format!("/api/public/posts/{id}"), None)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Les photos détachées sont effacées après une semaine.
    sqlx::query("UPDATE photos SET created_at = ?")
        .bind(now - 8 * 24 * H)
        .execute(&state.db)
        .await
        .unwrap();
    let media = state.config.media_dir();
    let removed = voyage::posts::cleanup_orphan_photos(&state.db, &media)
        .await
        .unwrap();
    assert_eq!(removed, 2);
    assert_eq!(std::fs::read_dir(&media).unwrap().count(), 0);
}

fn put_chunk(token: &str, client_id: &str, offset: usize, bytes: &[u8]) -> Request<Body> {
    Request::put(format!("/api/v1/videos/{client_id}?offset={offset}"))
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .body(Body::from(bytes.to_vec()))
        .unwrap()
}

#[tokio::test]
async fn videos_are_uploaded_in_resumable_chunks() {
    let (_, app, token) = setup().await;
    // Faux MP4 : seule la boîte « ftyp » du début est vérifiée.
    let mut video = vec![0, 0, 0, 0x18];
    video.extend_from_slice(b"ftypisom");
    video.extend((0..3_000_000u32).map(|i| (i % 251) as u8));
    let chunks: Vec<&[u8]> = video.chunks(1_200_000).collect();
    assert_eq!(chunks.len(), 3);

    let (status, st) = send(&app, get("/api/v1/videos/vid-1", Some(&token))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st, json!({"complete": false, "received": 0}));

    let (status, st) = send(&app, put_chunk(&token, "vid-1", 0, chunks[0])).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(st["received"], 1_200_000);
    // Le même morceau renvoyé après une coupure : refusé, avec la position où reprendre.
    let (status, st) = send(&app, put_chunk(&token, "vid-1", 0, chunks[0])).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(st["received"], 1_200_000);
    send(&app, put_chunk(&token, "vid-1", 1_200_000, chunks[1])).await;
    let (_, st) = send(&app, put_chunk(&token, "vid-1", 2_400_000, chunks[2])).await;
    assert_eq!(st["received"], video.len());

    let finish = |poster: Vec<u8>| {
        Request::post("/api/v1/videos/vid-1/finish?duration_ms=42000")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "image/jpeg")
            .body(Body::from(poster))
            .unwrap()
    };
    let (status, v) = send(&app, finish(jpeg(720, 1280))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["kind"], "video");
    assert_eq!(v["duration_ms"], 42000);
    assert_eq!(
        (v["width"].as_i64(), v["height"].as_i64()),
        (Some(720), Some(1280))
    );
    // Idempotent.
    let (_, again) = send(&app, finish(jpeg(10, 10))).await;
    assert_eq!(again["id"], v["id"]);
    let (_, st) = send(&app, get("/api/v1/videos/vid-1", Some(&token))).await;
    assert_eq!(st["complete"], true);

    let post = json!({
        "client_id": "p-video", "title": "En vidéo", "lat": 45.0, "lon": 3.0,
        "happened_at": now_ms() - 72 * H, "photos": [{"id": v["id"], "caption": "Les vagues"}]
    });
    let (_, saved) = send(&app, json_req("POST", "/api/v1/posts", Some(&token), post)).await;
    let id = saved["id"].as_i64().unwrap();
    let (_, public) = send(&app, get(&format!("/api/public/posts/{id}"), None)).await;
    let video_url = public["photos"][0]["video_url"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(video_url.ends_with(".mp4"));

    // Lecture partielle, comme le fait un navigateur.
    let res = app
        .clone()
        .oneshot(
            Request::get(&video_url)
                .header(header::RANGE, "bytes=100-199")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "video/mp4");
    let part = res.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&part[..], &video[100..200]);
    let (status, full) = raw(&app, get(&video_url, None)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full.len(), video.len());
}

#[tokio::test]
async fn invalid_videos_are_rejected() {
    let (_, app, token) = setup().await;
    send(
        &app,
        put_chunk(&token, "vid-x", 0, b"definitely not a video"),
    )
    .await;
    let (status, _) = send(
        &app,
        Request::post("/api/v1/videos/vid-x/finish")
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .body(Body::from(jpeg(10, 10)))
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(&app, put_chunk(&token, "../../etc", 0, b"x")).await;
    assert_ne!(status, StatusCode::OK);
    let (status, _) = send(&app, get("/api/v1/videos/vid-x", None)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
