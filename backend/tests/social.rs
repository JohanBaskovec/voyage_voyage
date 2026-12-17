//! Tests de bout en bout : invitations, connexion sur le site, commentaires
//! et messages.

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
const ORIGIN: &str = "http://localhost";

struct Res {
    status: StatusCode,
    body: Value,
    cookie: Option<String>,
}

/// Requête : `auth` est soit un jeton d'appli (« vv_... » → Bearer), soit
/// un cookie de session (« cookie:vv_... »).
async fn call(
    app: &Router,
    method: &str,
    uri: &str,
    auth: Option<&str>,
    origin: bool,
    body: Option<Value>,
) -> Res {
    let mut b = Request::builder().method(method).uri(uri);
    if let Some(a) = auth {
        b = match a.strip_prefix("cookie:") {
            Some(c) => b.header(header::COOKIE, format!("theme=x; vv_session={c}")),
            None => b.header(header::AUTHORIZATION, format!("Bearer {a}")),
        };
    }
    if origin {
        b = b.header(header::ORIGIN, ORIGIN);
    }
    let req = match body {
        Some(v) => b
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(v.to_string())),
        None => b.body(Body::empty()),
    }
    .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let cookie = res
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Res {
        status,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        cookie,
    }
}

/// « vv_session=vv_abc; Path=/; ... » → « cookie:vv_abc ».
fn session(set_cookie: &Option<String>) -> String {
    let c = set_cookie.as_deref().expect("Set-Cookie");
    assert!(c.contains("HttpOnly") && c.contains("SameSite=Lax"), "{c}");
    let value = c
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("vv_session=")
        .unwrap();
    assert!(value.starts_with("vv_"));
    format!("cookie:{value}")
}

struct World {
    state: AppState,
    app: Router,
    author: String,
    public_post: i64,
    private_post: i64,
}

async fn setup() -> World {
    setup_with(Config::for_tests()).await
}

async fn setup_with(config: Config) -> World {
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
    let state = AppState::new(pool, config);
    let app = router(state.clone());
    let r = call(
        &app,
        "POST",
        "/api/v1/login",
        None,
        false,
        Some(
            json!({"username": "johan", "password": "un mot de passe solide", "device_name": "t"}),
        ),
    )
    .await;
    let author = r.body["token"].as_str().unwrap().to_owned();

    let now = now_ms();
    let mut ids = vec![];
    for (cid, at) in [
        ("11111111-1111-4111-8111-111111111111", now - 72 * H),
        ("22222222-2222-4222-8222-222222222222", now - H),
    ] {
        let r = call(
            &app,
            "POST",
            "/api/v1/posts",
            Some(&author),
            false,
            Some(json!({
                "client_id": cid, "title": "Étape", "body": "Texte",
                "lat": 47.0, "lon": 2.0, "happened_at": at, "photos": []
            })),
        )
        .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        ids.push(r.body["id"].as_i64().unwrap());
    }
    World {
        state,
        app,
        author,
        public_post: ids[0],
        private_post: ids[1],
    }
}

async fn invite(w: &World, note: &str) -> String {
    let r = call(
        &w.app,
        "POST",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        Some(json!({ "note": note })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let url = r.body["url"].as_str().unwrap();
    assert!(url.starts_with("http://localhost/join#vv_"), "{url}");
    url.split('#').nth(1).unwrap().to_owned()
}

async fn join(w: &World, token: &str, username: &str) -> Res {
    call(
        &w.app,
        "POST",
        "/api/v1/join",
        None,
        true,
        Some(json!({
            "token": token, "username": username,
            "display_name": "  Mamie   Jo ", "password": "les crêpes de mamie"
        })),
    )
    .await
}

async fn web_login(w: &World, username: &str, password: &str) -> Res {
    call(
        &w.app,
        "POST",
        "/api/v1/web/login",
        None,
        true,
        Some(json!({ "username": username, "password": password })),
    )
    .await
}

#[tokio::test]
async fn invitation_creates_a_visitor_account() {
    let w = setup().await;

    // Seuls les auteurs invitent.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/invitations",
        None,
        false,
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    let token = invite(&w, "Mamie").await;
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["kind"], "invite");
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": "vv_faux" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Sans en-tête Origin (requête venue d'un autre site) : refusé.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join",
        None,
        false,
        Some(json!({"token": token, "username": "mamie", "display_name": "M", "password": "les crêpes de mamie"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Mot de passe trop court, identifiant invalide.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join",
        None,
        true,
        Some(
            json!({"token": token, "username": "mamie", "display_name": "M", "password": "court"}),
        ),
    )
    .await;
    assert_eq!(r.body["error"], "weak_password");
    let r = join(&w, &token, "ma mie").await;
    assert_eq!(r.body["error"], "invalid_username");

    let r = join(&w, &token, "mamie").await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["user"]["display_name"], "Mamie Jo");
    assert_eq!(r.body["user"]["role"], "visitor");
    let mamie = session(&r.cookie);
    assert!(
        !r.cookie.unwrap().contains("Secure"),
        "pas de Secure en http"
    );

    // Lien à usage unique.
    let r = join(&w, &token, "autre").await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Identifiant déjà pris (sans tenir compte de la casse).
    let token2 = invite(&w, "Tonton").await;
    let r = join(&w, &token2, "MAMIE").await;
    assert_eq!(r.body["error"], "username_taken");

    let r = call(
        &w.app,
        "GET",
        "/api/v1/web/session",
        Some(&mamie),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["user"]["username"], "mamie");
    assert_eq!(r.body["is_author"], false);
    assert_eq!(r.body["unread_messages"], 0);
    let r = call(&w.app, "GET", "/api/v1/web/session", None, false, None).await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body["user"], Value::Null);

    // Un invité ne peut pas utiliser l'API des auteurs.
    let r = call(&w.app, "GET", "/api/v1/posts", Some(&mamie), false, None).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &w.app,
        "POST",
        "/api/v1/invitations",
        Some(&mamie),
        true,
        Some(json!({})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Liste des invitations : une utilisée, une en attente, puis révoquée.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        None,
    )
    .await;
    let list = r.body["invitations"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["note"], "Tonton");
    assert_eq!(list[0]["status"], "pending");
    assert_eq!(list[1]["status"], "used");
    assert_eq!(list[1]["used_by"], "Mamie Jo");
    let id = list[0]["id"].as_i64().unwrap();
    let r = call(
        &w.app,
        "DELETE",
        &format!("/api/v1/invitations/{id}"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": token2 })),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Connexion et déconnexion sur le site.
    let r = web_login(&w, "mamie", "mauvais mot de passe").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = web_login(&w, "Mamie", "les crêpes de mamie").await;
    assert_eq!(r.status, StatusCode::OK);
    let second = session(&r.cookie);
    let r = call(
        &w.app,
        "POST",
        "/api/v1/web/logout",
        Some(&second),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN, "déconnexion sans Origin");
    let r = call(
        &w.app,
        "POST",
        "/api/v1/web/logout",
        Some(&second),
        true,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(r.cookie.unwrap().contains("Max-Age=0"));
    let r = call(&w.app, "GET", "/api/v1/account", Some(&second), false, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // L'autre session reste ouverte.
    let r = call(&w.app, "GET", "/api/v1/account", Some(&mamie), false, None).await;
    assert_eq!(r.status, StatusCode::OK);

    // Les invités apparaissent dans la liste, avec le nom de l'invitation.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/visitors",
        Some(&w.author),
        false,
        None,
    )
    .await;
    let v = &r.body["visitors"][0];
    assert_eq!(v["username"], "mamie");
    assert_eq!(v["invited_as"], "Mamie");
    assert!(v["last_seen_at"].as_i64().is_some());
}

#[tokio::test]
async fn comments_and_messages() {
    let w = setup().await;
    let token = invite(&w, "").await;
    let mamie = session(&join(&w, &token, "mamie").await.cookie);
    let pub_url = format!("/api/v1/posts/{}/comments", w.public_post);

    // Commentaire : cookie + Origin obligatoires.
    let body = Some(json!({ "body": "  Quelle belle étape !\n\n\n\nBisous  " }));
    let r = call(&w.app, "POST", &pub_url, Some(&mamie), false, body.clone()).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(&w.app, "POST", &pub_url, None, true, body.clone()).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(&w.app, "POST", &pub_url, Some(&mamie), true, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["body"], "Quelle belle étape !\n\nBisous");
    assert_eq!(r.body["author"], "Mamie Jo");
    assert_eq!(r.body["is_author"], false);
    let mamie_comment = r.body["id"].as_i64().unwrap();

    let r = call(
        &w.app,
        "POST",
        &pub_url,
        Some(&mamie),
        true,
        Some(json!({"body": "  "})),
    )
    .await;
    assert_eq!(r.body["error"], "empty");

    // Post pas encore publié : invisible pour les invités, pas pour vous.
    let priv_url = format!("/api/v1/posts/{}/comments", w.private_post);
    let r = call(
        &w.app,
        "POST",
        &priv_url,
        Some(&mamie),
        true,
        Some(json!({"body": "Coucou"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = call(
        &w.app,
        "GET",
        &format!("/api/public/posts/{}/comments", w.private_post),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Réponse de l'auteur depuis l'appli.
    let r = call(
        &w.app,
        "POST",
        &pub_url,
        Some(&w.author),
        false,
        Some(json!({"body": "Merci Mamie !"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let author_comment = r.body["id"].as_i64().unwrap();

    let r = call(
        &w.app,
        "GET",
        &format!("/api/public/posts/{}/comments", w.public_post),
        None,
        false,
        None,
    )
    .await;
    let list = r.body["comments"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["is_author"], true);

    // Un invité ne supprime pas les commentaires des autres.
    let r = call(
        &w.app,
        "DELETE",
        &format!("/api/v1/comments/{author_comment}"),
        Some(&mamie),
        true,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    // Messages privés.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/messages",
        Some(&mamie),
        true,
        Some(json!({"body": "Vous nous manquez"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["messages"][0]["from_visitor"], true);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/messages/threads",
        Some(&mamie),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/messages",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let r = call(
        &w.app,
        "GET",
        "/api/v1/inbox?comments_after=0",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["unread_messages"], 1);
    assert_eq!(
        r.body["new_comments"], 1,
        "ses propres commentaires ne comptent pas"
    );
    assert_eq!(r.body["latest_comment_id"], author_comment);
    let r = call(
        &w.app,
        "GET",
        &format!("/api/v1/inbox?comments_after={author_comment}"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["new_comments"], 0);

    let r = call(
        &w.app,
        "GET",
        "/api/v1/messages/threads",
        Some(&w.author),
        false,
        None,
    )
    .await;
    let t = &r.body["threads"][0];
    assert_eq!(t["display_name"], "Mamie Jo");
    assert_eq!(t["unread"], 1);
    let vid = t["visitor_id"].as_i64().unwrap();
    let thread_url = format!("/api/v1/messages/threads/{vid}");
    let r = call(&w.app, "GET", &thread_url, Some(&w.author), false, None).await;
    assert_eq!(r.body["messages"].as_array().unwrap().len(), 1);
    let r = call(&w.app, "GET", "/api/v1/inbox", Some(&w.author), false, None).await;
    assert_eq!(r.body["unread_messages"], 0);

    let r = call(
        &w.app,
        "POST",
        &thread_url,
        Some(&w.author),
        false,
        Some(json!({"body": "Toi aussi !"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/web/session",
        Some(&mamie),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["unread_messages"], 1);
    let r = call(&w.app, "GET", "/api/v1/messages", Some(&mamie), false, None).await;
    let msgs = r.body["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[1]["sender"], "Johan");
    assert_eq!(msgs[1]["from_visitor"], false);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/web/session",
        Some(&mamie),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["unread_messages"], 0);

    // Commentaires récents pour l'appli.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/comments",
        Some(&w.author),
        false,
        None,
    )
    .await;
    let recent = r.body["comments"].as_array().unwrap();
    assert_eq!(recent[0]["id"], author_comment);
    assert_eq!(recent[1]["post_title"], "Étape");

    // Bloquer : déconnectée, ne peut plus se connecter, commentaires masqués.
    let r = call(
        &w.app,
        "POST",
        &format!("/api/v1/visitors/{vid}/block"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(&w.app, "GET", "/api/v1/account", Some(&mamie), false, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = web_login(&w, "mamie", "les crêpes de mamie").await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    let r = call(
        &w.app,
        "GET",
        &format!("/api/public/posts/{}/comments", w.public_post),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(r.body["comments"].as_array().unwrap().len(), 1);
    let r = call(
        &w.app,
        "POST",
        &format!("/api/v1/visitors/{vid}/reset-link"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    let reset = r.body["url"]
        .as_str()
        .unwrap()
        .split('#')
        .nth(1)
        .unwrap()
        .to_owned();
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": reset })),
    )
    .await;
    assert_eq!(
        r.status,
        StatusCode::NOT_FOUND,
        "pas de lien pour un compte bloqué"
    );

    let r = call(
        &w.app,
        "POST",
        &format!("/api/v1/visitors/{vid}/unblock"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = web_login(&w, "mamie", "les crêpes de mamie").await;
    assert_eq!(r.status, StatusCode::OK);

    // L'auteur modère.
    let r = call(
        &w.app,
        "DELETE",
        &format!("/api/v1/comments/{mamie_comment}"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn password_links_and_account_page() {
    let w = setup().await;
    let token = invite(&w, "").await;
    let mamie = session(&join(&w, &token, "mamie").await.cookie);

    // Mot de passe oublié : lien créé depuis l'appli.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/visitors",
        Some(&w.author),
        false,
        None,
    )
    .await;
    let vid = r.body["visitors"][0]["id"].as_i64().unwrap();
    let r = call(
        &w.app,
        "POST",
        &format!("/api/v1/visitors/{vid}/reset-link"),
        Some(&w.author),
        false,
        None,
    )
    .await;
    let reset = r.body["url"]
        .as_str()
        .unwrap()
        .split('#')
        .nth(1)
        .unwrap()
        .to_owned();
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": reset })),
    )
    .await;
    assert_eq!(r.body["kind"], "reset");
    assert_eq!(r.body["username"], "mamie");
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join",
        None,
        true,
        Some(json!({ "token": reset, "password": "un tout nouveau mot de passe" })),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    let fresh = session(&r.cookie);
    // L'ancienne session est fermée, l'ancien mot de passe ne marche plus.
    let r = call(&w.app, "GET", "/api/v1/account", Some(&mamie), false, None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        web_login(&w, "mamie", "les crêpes de mamie").await.status,
        StatusCode::UNAUTHORIZED
    );
    // Les liens de mot de passe ne sont pas des invitations.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["invitations"].as_array().unwrap().len(), 1);

    // Nom affiché.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/account/profile",
        Some(&fresh),
        true,
        Some(json!({"display_name": "Mamie"})),
    )
    .await;
    assert_eq!(r.body["display_name"], "Mamie");
    let r = call(
        &w.app,
        "POST",
        "/api/v1/account/profile",
        Some(&fresh),
        true,
        Some(json!({"display_name": " "})),
    )
    .await;
    assert_eq!(r.body["error"], "invalid_display_name");

    // Changer de mot de passe : nouvelle session pour ce navigateur.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/account/password",
        Some(&fresh),
        true,
        Some(json!({"current": "faux", "new": "encore un autre mot de passe"})),
    )
    .await;
    assert_eq!(r.body["error"], "wrong_password");
    let r = call(
        &w.app,
        "POST",
        "/api/v1/account/password",
        Some(&fresh),
        true,
        Some(json!({"current": "un tout nouveau mot de passe", "new": "encore un autre mot de passe"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    let newest = session(&r.cookie);
    assert_eq!(
        call(&w.app, "GET", "/api/v1/account", Some(&fresh), false, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );

    // Supprimer son compte, avec ses commentaires.
    let r = call(
        &w.app,
        "POST",
        &format!("/api/v1/posts/{}/comments", w.public_post),
        Some(&newest),
        true,
        Some(json!({"body": "Coucou"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = call(
        &w.app,
        "DELETE",
        "/api/v1/account",
        Some(&newest),
        true,
        Some(json!({"password": "faux"})),
    )
    .await;
    assert_eq!(r.body["error"], "wrong_password");
    let r = call(
        &w.app,
        "DELETE",
        "/api/v1/account",
        Some(&newest),
        true,
        Some(json!({"password": "encore un autre mot de passe"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let r = call(
        &w.app,
        "GET",
        &format!("/api/public/posts/{}/comments", w.public_post),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(r.body["comments"].as_array().unwrap().len(), 0);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/visitors",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["visitors"].as_array().unwrap().len(), 0);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["invitations"][0]["status"], "used");

    // Les auteurs ne suppriment pas leur compte depuis le site.
    let r = call(
        &w.app,
        "DELETE",
        "/api/v1/account",
        Some(&w.author),
        false,
        Some(json!({"password": "un mot de passe solide"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn comments_and_messages_are_rate_limited() {
    let w = setup().await;
    let token = invite(&w, "").await;
    let mamie = session(&join(&w, &token, "mamie").await.cookie);
    let url = format!("/api/v1/posts/{}/comments", w.public_post);
    for i in 0..20 {
        let r = call(
            &w.app,
            "POST",
            &url,
            Some(&mamie),
            true,
            Some(json!({ "body": format!("n°{i}") })),
        )
        .await;
        assert_eq!(r.status, StatusCode::CREATED, "commentaire {i}");
    }
    let r = call(
        &w.app,
        "POST",
        &url,
        Some(&mamie),
        true,
        Some(json!({"body": "un de trop"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Quota séparé pour les messages, et pour chaque compte.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/messages",
        Some(&mamie),
        true,
        Some(json!({"body": "Coucou"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = call(
        &w.app,
        "POST",
        &url,
        Some(&w.author),
        false,
        Some(json!({"body": "Merci à tous"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED);
    // Un texte refusé (vide) ne consomme pas le quota.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/messages",
        Some(&mamie),
        true,
        Some(json!({"body": " "})),
    )
    .await;
    assert_eq!(r.body["error"], "empty");
}

#[tokio::test]
async fn expired_invitations_are_refused() {
    let w = setup().await;
    let token = invite(&w, "Tata").await;
    sqlx::query("UPDATE invitations SET expires_at = ?")
        .bind(now_ms() - 1)
        .execute(&w.state.db)
        .await
        .unwrap();
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(join(&w, &token, "tata").await.status, StatusCode::NOT_FOUND);
    let r = call(
        &w.app,
        "GET",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["invitations"][0]["status"], "expired");
    // Aucun compte n'a été créé.
    let r = call(
        &w.app,
        "GET",
        "/api/v1/visitors",
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.body["visitors"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn guessing_links_is_slowed_down() {
    let w = setup().await;
    let token = invite(&w, "").await;
    for _ in 0..10 {
        let r = call(
            &w.app,
            "POST",
            "/api/v1/join/check",
            None,
            false,
            Some(json!({ "token": "vv_devine" })),
        )
        .await;
        assert_eq!(r.status, StatusCode::NOT_FOUND);
    }
    // Après 10 essais ratés, même le bon lien attend un quart d'heure.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join/check",
        None,
        false,
        Some(json!({ "token": token })),
    )
    .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(
        join(&w, &token, "mamie").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn session_cookie_is_secure_over_https() {
    let mut config = Config::for_tests();
    config.base_url = "https://voyage.exemple.fr".into();
    let w = setup_with(config).await;
    let r = call(
        &w.app,
        "POST",
        "/api/v1/invitations",
        Some(&w.author),
        false,
        Some(json!({})),
    )
    .await;
    let url = r.body["url"].as_str().unwrap();
    assert!(
        url.starts_with("https://voyage.exemple.fr/join#vv_"),
        "{url}"
    );
    let token = url.split('#').nth(1).unwrap();
    let body = json!({"token": token, "username": "mamie", "display_name": "Mamie", "password": "les crêpes de mamie"});

    // L'origine http://localhost n'est plus celle du site.
    let r = call(
        &w.app,
        "POST",
        "/api/v1/join",
        None,
        true,
        Some(body.clone()),
    )
    .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);

    let req = Request::post("/api/v1/join")
        .header(header::ORIGIN, "https://voyage.exemple.fr")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let res = w.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let cookie = res.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("; Secure"), "{cookie}");
    assert!(cookie.contains("HttpOnly"), "{cookie}");
}

#[tokio::test]
async fn authors_comment_everywhere_and_deleting_a_post_removes_its_comments() {
    let w = setup().await;
    let url = format!("/api/v1/posts/{}/comments", w.private_post);
    let r = call(
        &w.app,
        "POST",
        &url,
        Some(&w.author),
        false,
        Some(json!({"body": "Note pour plus tard"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let r = call(
        &w.app,
        "GET",
        &format!("/api/public/posts/{}/comments", w.private_post),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    let r = call(
        &w.app,
        "DELETE",
        &format!("/api/v1/posts/{}", w.private_post),
        Some(&w.author),
        false,
        None,
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM comments")
        .fetch_one(&w.state.db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let r = call(
        &w.app,
        "POST",
        &url,
        Some(&w.author),
        false,
        Some(json!({"body": "Trop tard"})),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
