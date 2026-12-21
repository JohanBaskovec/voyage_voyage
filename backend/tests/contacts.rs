//! Tests de bout en bout des fiches contacts privées : CRUD, photo privée,
//! lien d'invitation lié, partage, clic (/join/check), création de compte,
//! commentaires et messages associés, confidentialité.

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
const ORIGIN: &str = "http://localhost";

struct Res {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
    body: Value,
}

async fn call_raw(
    app: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    origin: bool,
    content_type: Option<&str>,
    raw_body: Option<Vec<u8>>,
) -> Res {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        b = match a.strip_prefix("cookie:") {
            Some(c) => b.header(header::COOKIE, format!("vv_session={c}")),
            None => b.header(header::AUTHORIZATION, format!("Bearer {a}")),
        };
    }
    if origin {
        b = b.header(header::ORIGIN, ORIGIN);
    }
    if let Some(ct) = content_type {
        b = b.header(header::CONTENT_TYPE, ct);
    }
    let req = match raw_body {
        Some(v) => b.body(Body::from(v)),
        None => b.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Res {
        status,
        headers,
        bytes,
        body,
    }
}

async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    origin: bool,
    body: Option<Value>,
) -> Res {
    match body {
        Some(v) => {
            call_raw(
                app,
                method,
                uri,
                auth,
                origin,
                Some("application/json"),
                Some(v.to_string().into_bytes()),
            )
            .await
        }
        None => call_raw(app, method, uri, auth, origin, None, None).await,
    }
}

fn session(headers: &axum::http::HeaderMap) -> String {
    let c = headers.get(header::SET_COOKIE).unwrap().to_str().unwrap();
    let value = c
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("vv_session=")
        .unwrap();
    format!("cookie:{value}")
}

fn sample_jpeg() -> Vec<u8> {
    let img = DynamicImage::ImageRgb8(ImageBuffer::from_fn(900, 600, |x, y| {
        Rgb([(x % 256) as u8, (y % 256) as u8, 120])
    }));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
        .encode_image(&img.to_rgb8())
        .unwrap();
    out
}

async fn setup() -> (AppState, Router, String, i64) {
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
    let r = call(
        &app,
        "POST",
        "/api/v1/login",
        None,
        false,
        Some(json!({
            "username": "johan",
            "password": "un mot de passe solide",
            "device_name": "tel"
        })),
    )
    .await;
    let token = r.body["token"].as_str().unwrap().to_owned();
    let now = now_ms();
    let post_id: i64 = sqlx::query_scalar(
        "INSERT INTO posts (client_id, user_id, title, body, lat, lon, happened_at, publish_now, created_at, updated_at)
         VALUES ('p1', 1, 'Lyon', 'Bonjour Lyon', 45.76, 4.83, ?, 1, ?, ?) RETURNING id",
    )
    .bind(now - H)
    .bind(now)
    .bind(now)
    .fetch_one(&state.db)
    .await
    .unwrap();
    (state, app, token, post_id)
}

#[tokio::test]
async fn contacts_full_workflow_and_privacy() {
    let (state, app, author, post_id) = setup().await;

    // 1. Inaccessible sans authentification.
    assert_eq!(
        call(&app, "GET", "/api/v1/contacts", None, false, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/v1/contacts",
            None,
            false,
            Some(json!({"name": "Anon"}))
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );

    // 2. Nom obligatoire, les autres champs facultatifs.
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/v1/contacts",
            Some(&author),
            false,
            Some(json!({"name": "   ", "phone": "0600000000"}))
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    let created = call(
        &app,
        "POST",
        "/api/v1/contacts",
        Some(&author),
        false,
        Some(json!({
            "name": "Mamie Claire",
            "phone": "06 11 22 33 44",
            "email": "claire@exemple.fr",
            "address": "10 rue des Lilas\n69001 Lyon",
            "description": "Grand-mère côté maternel\nAdore les cartes postales"
        })),
    )
    .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let cid = created.body["id"].as_i64().unwrap();
    assert_eq!(created.body["name"], "Mamie Claire");
    assert_eq!(created.body["phone"], "06 11 22 33 44");
    assert_eq!(created.body["email"], "claire@exemple.fr");
    assert_eq!(created.body["address"], "10 rue des Lilas\n69001 Lyon");
    assert_eq!(
        created.body["description"],
        "Grand-mère côté maternel\nAdore les cartes postales"
    );
    assert_eq!(created.body["invite_status"], "pending");
    assert!(created.body["shared_at"].is_null());
    assert!(created.body["clicked_at"].is_null());
    assert!(created.body["user_id"].is_null());
    assert_eq!(created.body["comments"].as_array().unwrap().len(), 0);
    let invite_url = created.body["invite_url"].as_str().unwrap().to_owned();
    let token = invite_url.split('#').nth(1).unwrap().to_owned();
    assert!(!token.is_empty());

    // 3. Création minimale (nom seul).
    let minimal = call(
        &app,
        "POST",
        "/api/v1/contacts",
        Some(&author),
        false,
        Some(json!({"name": "Oncle Marc"})),
    )
    .await;
    assert_eq!(minimal.status, StatusCode::CREATED);
    assert_eq!(minimal.body["phone"], "");
    assert_eq!(minimal.body["email"], "");
    assert_eq!(minimal.body["address"], "");
    assert_eq!(minimal.body["description"], "");
    let minimal_id = minimal.body["id"].as_i64().unwrap();

    // 4. Mise à jour de la fiche.
    let updated = call(
        &app,
        "PUT",
        &format!("/api/v1/contacts/{minimal_id}"),
        Some(&author),
        false,
        Some(json!({"name": "Marc", "phone": "07 00 00 00 00", "description": "Rencontré à Lyon"})),
    )
    .await;
    assert_eq!(updated.status, StatusCode::OK);
    assert_eq!(updated.body["name"], "Marc");
    assert_eq!(updated.body["phone"], "07 00 00 00 00");
    assert_eq!(updated.body["description"], "Rencontré à Lyon");

    // 5. Photo privée : upload, lecture auteur-only, en-têtes private/no-store, introuvable sur /media/.
    let photo_res = call_raw(
        &app,
        "PUT",
        &format!("/api/v1/contacts/{cid}/photo"),
        Some(&author),
        false,
        Some("image/jpeg"),
        Some(sample_jpeg()),
    )
    .await;
    assert_eq!(photo_res.status, StatusCode::OK);
    assert_eq!(photo_res.body["has_photo"], true);
    let photo_url = photo_res.body["photo_url"].as_str().unwrap().to_owned();
    assert!(photo_url.starts_with(&format!("/api/v1/contacts/{cid}/photo")));

    let anon_photo = call(&app, "GET", &photo_url, None, false, None).await;
    assert_eq!(anon_photo.status, StatusCode::UNAUTHORIZED);

    let auth_photo = call(&app, "GET", &photo_url, Some(&author), false, None).await;
    assert_eq!(auth_photo.status, StatusCode::OK);
    assert_eq!(
        auth_photo.headers.get(header::CONTENT_TYPE).unwrap(),
        "image/jpeg"
    );
    assert_eq!(
        auth_photo.headers.get(header::CACHE_CONTROL).unwrap(),
        "private, no-store"
    );
    assert!(!auth_photo.bytes.is_empty());

    let stored_file: String = sqlx::query_scalar("SELECT photo_file FROM contacts WHERE id = ?")
        .bind(cid)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "GET",
            &format!("/media/{stored_file}.jpg"),
            None,
            false,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // 6. Case « partagé » cochée puis décochée puis recochée.
    let s1 = call(
        &app,
        "POST",
        &format!("/api/v1/contacts/{cid}/shared"),
        Some(&author),
        false,
        Some(json!({"shared": true})),
    )
    .await;
    assert_eq!(s1.status, StatusCode::OK);
    assert_eq!(s1.body["invite_status"], "shared");
    assert!(s1.body["shared_at"].as_i64().is_some());

    let s2 = call(
        &app,
        "POST",
        &format!("/api/v1/contacts/{cid}/shared"),
        Some(&author),
        false,
        Some(json!({"shared": false})),
    )
    .await;
    assert_eq!(s2.status, StatusCode::OK);
    assert_eq!(s2.body["invite_status"], "pending");
    assert!(s2.body["shared_at"].is_null());

    call(
        &app,
        "POST",
        &format!("/api/v1/contacts/{cid}/shared"),
        Some(&author),
        false,
        Some(json!({"shared": true})),
    )
    .await;

    // 7. La personne ouvre le lien (/api/v1/join/check) → clicked_at renseigné.
    let check = call(
        &app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({"token": token})),
    )
    .await;
    assert_eq!(check.status, StatusCode::OK);
    let after_click = call(
        &app,
        "GET",
        &format!("/api/v1/contacts/{cid}"),
        Some(&author),
        false,
        None,
    )
    .await;
    assert_eq!(after_click.body["invite_status"], "clicked");
    assert!(after_click.body["shared_at"].as_i64().is_some());
    assert!(after_click.body["clicked_at"].as_i64().is_some());

    // 8. La personne crée son compte → relié au contact, jeton en clair effacé.
    let joined = call(
        &app,
        "POST",
        "/api/v1/join",
        None,
        true,
        Some(json!({
            "token": token,
            "username": "claire",
            "display_name": "Claire",
            "password": "un tres bon mot de passe"
        })),
    )
    .await;
    assert_eq!(joined.status, StatusCode::OK);
    let visitor_cookie = session(&joined.headers);
    let visitor_id = joined.body["user"]["id"].as_i64().unwrap();

    // Un invité ne peut absolument pas accéder aux fiches contacts ni à leurs photos.
    assert_eq!(
        call(
            &app,
            "GET",
            "/api/v1/contacts",
            Some(&visitor_cookie),
            false,
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            "GET",
            &format!("/api/v1/contacts/{cid}"),
            Some(&visitor_cookie),
            false,
            None
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&app, "GET", &photo_url, Some(&visitor_cookie), false, None)
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // 9. L'invité poste un commentaire et envoie un message privé.
    let comment = call(
        &app,
        "POST",
        &format!("/api/v1/posts/{post_id}/comments"),
        Some(&visitor_cookie),
        true,
        Some(json!({"body": "Superbe photo de Lyon !"})),
    )
    .await;
    assert_eq!(comment.status, StatusCode::CREATED);

    let msg = call(
        &app,
        "POST",
        "/api/v1/messages",
        Some(&visitor_cookie),
        true,
        Some(json!({"body": "Bon voyage les amoureux !"})),
    )
    .await;
    assert_eq!(msg.status, StatusCode::CREATED);

    // 10. La fiche contact montre le compte, les commentaires et les messages non lus, sans invite_url.
    let detail = call(
        &app,
        "GET",
        &format!("/api/v1/contacts/{cid}"),
        Some(&author),
        false,
        None,
    )
    .await;
    assert_eq!(detail.status, StatusCode::OK);
    assert_eq!(detail.body["invite_status"], "joined");
    assert!(detail.body["invite_url"].is_null());
    assert_eq!(detail.body["user_id"], visitor_id);
    assert_eq!(detail.body["visitor_username"], "claire");
    assert_eq!(detail.body["visitor_display_name"], "Claire");
    assert_eq!(detail.body["comment_count"], 1);
    assert_eq!(detail.body["message_count"], 1);
    assert_eq!(detail.body["unread_messages"], 1);
    let comments = detail.body["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(comments[0]["body"], "Superbe photo de Lyon !");
    assert_eq!(comments[0]["post_title"], "Lyon");

    let db_token: Option<String> =
        sqlx::query_scalar("SELECT invite_token FROM contacts WHERE id = ?")
            .bind(cid)
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert!(db_token.is_none());

    // 11. Régénérer un lien sur un contact déjà inscrit est refusé.
    assert_eq!(
        call(
            &app,
            "POST",
            &format!("/api/v1/contacts/{cid}/invitation"),
            Some(&author),
            false,
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );

    // 12. Révocation depuis /api/v1/invitations/{id} efface le jeton du contact ; régénération crée un nouveau lien.
    let min_inv_id: i64 = sqlx::query_scalar("SELECT invitation_id FROM contacts WHERE id = ?")
        .bind(minimal_id)
        .fetch_one(&state.db)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            "DELETE",
            &format!("/api/v1/invitations/{min_inv_id}"),
            Some(&author),
            false,
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let revoked_view = call(
        &app,
        "GET",
        &format!("/api/v1/contacts/{minimal_id}"),
        Some(&author),
        false,
        None,
    )
    .await;
    assert_eq!(revoked_view.body["invite_status"], "revoked");
    assert!(revoked_view.body["invite_url"].is_null());

    let regen = call(
        &app,
        "POST",
        &format!("/api/v1/contacts/{minimal_id}/invitation"),
        Some(&author),
        false,
        None,
    )
    .await;
    assert_eq!(regen.status, StatusCode::OK);
    assert_eq!(regen.body["invite_status"], "pending");
    assert!(regen.body["invite_url"].as_str().is_some());

    // 13. Suppression de la photo et de la fiche : la photo est effacée, le compte invité est conservé.
    assert_eq!(
        call(
            &app,
            "DELETE",
            &format!("/api/v1/contacts/{cid}/photo"),
            Some(&author),
            false,
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(
            &app,
            "GET",
            &format!("/api/v1/contacts/{cid}/photo"),
            Some(&author),
            false,
            None
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            "DELETE",
            &format!("/api/v1/contacts/{cid}"),
            Some(&author),
            false,
            None
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let user_still_exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = ?)")
            .bind(visitor_id)
            .fetch_one(&state.db)
            .await
            .unwrap();
    assert!(user_still_exists);
}
