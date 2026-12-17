//! Pages du site pour les invités : connexion, création de compte par lien,
//! messages, mon compte. Les pages sont identiques pour tout le monde (rien
//! de personnel dans le HTML) : le JavaScript remplit le reste via l'API.

use askama::Template;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::header::{ACCEPT_LANGUAGE, CACHE_CONTROL, CONTENT_SECURITY_POLICY};
use axum::http::{HeaderMap, HeaderValue};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Serialize;

use crate::AppState;
use crate::error::{AppError, AppResult};
use crate::web::{CSP, Lang, asset_url};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/join", get(join_redirect))
        .route(
            "/{lang}/join",
            get(|s: State<AppState>, p: Path<String>| page(s, p, Page::Join)),
        )
        .route(
            "/{lang}/login",
            get(|s: State<AppState>, p: Path<String>| page(s, p, Page::Login)),
        )
        .route(
            "/{lang}/messages",
            get(|s: State<AppState>, p: Path<String>| page(s, p, Page::Messages)),
        )
        .route(
            "/{lang}/account",
            get(|s: State<AppState>, p: Path<String>| page(s, p, Page::Account)),
        )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Join,
    Login,
    Messages,
    Account,
}

impl Page {
    fn slug(self) -> &'static str {
        match self {
            Page::Join => "join",
            Page::Login => "login",
            Page::Messages => "messages",
            Page::Account => "account",
        }
    }
}

/// Lien envoyé aux invités : `/join#jeton`. On choisit la langue d'après le
/// navigateur ; le fragment (#jeton) est conservé par la redirection.
async fn join_redirect(headers: HeaderMap) -> Redirect {
    let lang =
        Lang::from_accept_language(headers.get(ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok()));
    Redirect::temporary(&format!("/{}/join", lang.code()))
}

/// Textes des pages (rendus côté serveur).
struct PageTexts {
    back_to_map: &'static str,
    username: &'static str,
    password: &'static str,
    show_password: &'static str,
    confirm_password: &'static str,
    // Connexion
    login_title: &'static str,
    login_intro: &'static str,
    login_button: &'static str,
    login_help: &'static str,
    // Lien d'invitation
    checking: &'static str,
    invalid_link_title: &'static str,
    invalid_link: &'static str,
    join_title: &'static str,
    join_intro: &'static str,
    display_name: &'static str,
    display_name_help: &'static str,
    username_help: &'static str,
    password_help: &'static str,
    privacy_note: &'static str,
    join_button: &'static str,
    reset_title: &'static str,
    reset_intro: &'static str,
    reset_button: &'static str,
    // Messages
    messages_title: &'static str,
    messages_intro: &'static str,
    message_label: &'static str,
    send: &'static str,
    // Compte
    account_title: &'static str,
    save: &'static str,
    password_title: &'static str,
    current_password: &'static str,
    new_password: &'static str,
    password_note: &'static str,
    logout: &'static str,
    delete_title: &'static str,
    delete_intro: &'static str,
    delete_button: &'static str,
    other_lang_label: &'static str,
}

/// Textes utilisés par account.js.
#[derive(Serialize)]
struct JsTexts {
    locale: &'static str,
    saved: &'static str,
    no_messages: &'static str,
    authors_use_app: &'static str,
    you: &'static str,
    member_since: &'static str,
    delete_confirm: &'static str,
    errors: JsErrors,
}

#[derive(Serialize)]
pub(crate) struct JsErrors {
    pub unauthorized: &'static str,
    pub session_expired: &'static str,
    pub rate_limited: &'static str,
    pub username_taken: &'static str,
    pub invalid_username: &'static str,
    pub weak_password: &'static str,
    pub invalid_display_name: &'static str,
    pub wrong_password: &'static str,
    pub password_mismatch: &'static str,
    pub empty: &'static str,
    pub too_long: &'static str,
    pub network: &'static str,
    pub generic: &'static str,
}

pub(crate) fn errors(lang: Lang) -> JsErrors {
    match lang {
        Lang::Fr => JsErrors {
            unauthorized: "Identifiant ou mot de passe incorrect.",
            session_expired: "Votre session a expiré. Reconnectez-vous.",
            rate_limited: "Trop d'essais d'affilée. Réessayez dans un quart d'heure.",
            username_taken: "Cet identifiant est déjà pris. Choisissez-en un autre.",
            invalid_username: "Identifiant : 2 à 32 caractères, lettres, chiffres, point, tiret.",
            weak_password: "Le mot de passe doit faire au moins 10 caractères.",
            invalid_display_name: "Choisissez un nom de 1 à 40 caractères.",
            wrong_password: "Mot de passe actuel incorrect.",
            password_mismatch: "Les deux mots de passe ne sont pas identiques.",
            empty: "Le texte est vide.",
            too_long: "Le texte est trop long (2 000 caractères au plus).",
            network: "Pas de connexion. Réessayez dans un instant.",
            generic: "Une erreur est survenue. Réessayez.",
        },
        Lang::En => JsErrors {
            unauthorized: "Wrong username or password.",
            session_expired: "Your session has expired. Please sign in again.",
            rate_limited: "Too many attempts in a row. Try again in a quarter of an hour.",
            username_taken: "This username is already taken. Please choose another one.",
            invalid_username: "Username: 2 to 32 characters, letters, digits, dot, dash.",
            weak_password: "The password must be at least 10 characters long.",
            invalid_display_name: "Choose a name of 1 to 40 characters.",
            wrong_password: "Wrong current password.",
            password_mismatch: "The two passwords don't match.",
            empty: "The text is empty.",
            too_long: "The text is too long (2,000 characters at most).",
            network: "No connection. Try again in a moment.",
            generic: "Something went wrong. Please try again.",
        },
    }
}

fn texts(lang: Lang) -> (PageTexts, JsTexts) {
    match lang {
        Lang::Fr => (
            PageTexts {
                back_to_map: "Retour à la carte",
                username: "Identifiant",
                password: "Mot de passe",
                show_password: "Afficher le mot de passe",
                confirm_password: "Confirmez le mot de passe",
                login_title: "Connexion",
                login_intro: "Pour commenter nos posts et nous écrire.",
                login_button: "Se connecter",
                login_help: "Les comptes sont créés sur invitation. Mot de passe oublié\u{202f}? Demandez-nous un lien pour en choisir un nouveau.",
                checking: "Vérification du lien…",
                invalid_link_title: "Ce lien n'est plus valable",
                invalid_link: "Il a peut-être déjà servi, ou il a expiré. Demandez-nous un nouveau lien.",
                join_title: "Bienvenue\u{202f}!",
                join_intro: "Vous êtes invité·e à suivre notre voyage. Créez votre compte pour commenter nos posts et nous écrire.",
                display_name: "Votre nom",
                display_name_help: "Affiché sous vos commentaires, par exemple «\u{202f}Mamie Jo\u{202f}».",
                username_help: "Pour vous connecter\u{202f}: lettres, chiffres, point, tiret.",
                password_help: "Au moins 10 caractères. Une petite phrase fait un bon mot de passe.",
                privacy_note: "Vos commentaires et votre nom sont visibles par tous les visiteurs du site. Vos messages, eux, ne sont lus que par nous deux.",
                join_button: "Créer mon compte",
                reset_title: "Nouveau mot de passe",
                reset_intro: "Pour le compte",
                reset_button: "Enregistrer le mot de passe",
                messages_title: "Nous écrire",
                messages_intro: "Vos messages ne sont lus que par nous deux. On répond dès qu'on a du réseau\u{202f}!",
                message_label: "Votre message",
                send: "Envoyer",
                account_title: "Mon compte",
                save: "Enregistrer",
                password_title: "Changer de mot de passe",
                current_password: "Mot de passe actuel",
                new_password: "Nouveau mot de passe",
                password_note: "Vos autres appareils seront déconnectés.",
                logout: "Se déconnecter",
                delete_title: "Supprimer mon compte",
                delete_intro: "Vos commentaires et vos messages seront supprimés définitivement. Confirmez avec votre mot de passe.",
                delete_button: "Supprimer définitivement",
                other_lang_label: "English",
            },
            JsTexts {
                locale: "fr-FR",
                saved: "Enregistré.",
                no_messages: "Pas encore de message. Un petit mot fait toujours plaisir\u{202f}!",
                authors_use_app: "Vous êtes l'un des voyageurs\u{202f}: les messages se lisent et se répondent dans l'appli.",
                you: "Vous",
                member_since: "Compte créé le",
                delete_confirm: "Supprimer votre compte, vos commentaires et vos messages\u{202f}?",
                errors: errors(lang),
            },
        ),
        Lang::En => (
            PageTexts {
                back_to_map: "Back to the map",
                username: "Username",
                password: "Password",
                show_password: "Show password",
                confirm_password: "Confirm the password",
                login_title: "Sign in",
                login_intro: "To comment on our posts and write to us.",
                login_button: "Sign in",
                login_help: "Accounts are by invitation only. Forgot your password? Ask us for a link to choose a new one.",
                checking: "Checking the link…",
                invalid_link_title: "This link is no longer valid",
                invalid_link: "It may have been used already, or it has expired. Ask us for a new one.",
                join_title: "Welcome!",
                join_intro: "You're invited to follow our journey. Create your account to comment on our posts and write to us.",
                display_name: "Your name",
                display_name_help: "Shown under your comments, for example “Granny Jo”.",
                username_help: "To sign in: letters, digits, dot, dash.",
                password_help: "At least 10 characters. A short sentence makes a good password.",
                privacy_note: "Your comments and your name are visible to every visitor of the site. Your messages are read only by the two of us.",
                join_button: "Create my account",
                reset_title: "New password",
                reset_intro: "For the account",
                reset_button: "Save the password",
                messages_title: "Write to us",
                messages_intro: "Only the two of us read your messages. We reply as soon as we have signal!",
                message_label: "Your message",
                send: "Send",
                account_title: "My account",
                save: "Save",
                password_title: "Change password",
                current_password: "Current password",
                new_password: "New password",
                password_note: "Your other devices will be signed out.",
                logout: "Sign out",
                delete_title: "Delete my account",
                delete_intro: "Your comments and messages will be permanently deleted. Confirm with your password.",
                delete_button: "Delete permanently",
                other_lang_label: "Français",
            },
            JsTexts {
                locale: "en-GB",
                saved: "Saved.",
                no_messages: "No messages yet. A few words always make our day!",
                authors_use_app: "You're one of the travellers: read and answer messages in the app.",
                you: "You",
                member_since: "Account created on",
                delete_confirm: "Delete your account, your comments and your messages?",
                errors: errors(lang),
            },
        ),
    }
}

#[derive(Template)]
#[template(path = "account.html")]
struct AccountPage {
    lang: &'static str,
    page: &'static str,
    page_title: String,
    site_title: String,
    other_lang: &'static str,
    t: PageTexts,
    js_texts: String,
    css_url: String,
    js_url: String,
}

async fn page(
    State(state): State<AppState>,
    Path(lang): Path<String>,
    which: Page,
) -> AppResult<Response> {
    let lang = Lang::parse(&lang).ok_or(AppError::NotFound)?;
    let (t, js) = texts(lang);
    let title = match which {
        Page::Join => t.join_title,
        Page::Login => t.login_title,
        Page::Messages => t.messages_title,
        Page::Account => t.account_title,
    };
    let site_title = state.config.site_title.clone();
    let html = AccountPage {
        lang: lang.code(),
        page: which.slug(),
        page_title: format!(
            "{} · {site_title}",
            title.trim_end_matches(['!', '\u{202f}'])
        ),
        site_title,
        other_lang: if lang == Lang::Fr { "en" } else { "fr" },
        t,
        js_texts: serde_json::to_string(&js)
            .map_err(anyhow::Error::from)?
            .replace('<', "\\u003c"),
        css_url: asset_url("style.css"),
        js_url: asset_url("account.js"),
    }
    .render()
    .map_err(anyhow::Error::from)?;
    Ok((
        [
            (CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP)),
            (CACHE_CONTROL, HeaderValue::from_static("no-cache")),
        ],
        Html(html),
    )
        .into_response())
}
