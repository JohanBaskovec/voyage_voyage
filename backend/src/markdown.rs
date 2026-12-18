//! Markdown des posts, rendu en HTML sûr : le HTML brut est affiché comme
//! du texte, les liens ne peuvent pas exécuter de JavaScript et les images
//! externes sont remplacées par des liens (les photos passent par les pièces
//! jointes).

use pulldown_cmark::{CowStr, Event, LinkType, Options, Parser, Tag, TagEnd, html};

fn options() -> Options {
    Options::ENABLE_STRIKETHROUGH | Options::ENABLE_SMART_PUNCTUATION
}

fn safe_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('/')
        || lower.starts_with('#')
}

pub fn to_html(markdown: &str) -> String {
    let mut in_code_block = false;
    let events: Vec<Event> = Parser::new_ext(markdown, options())
        .map(|event| match event {
            Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
            Event::Start(Tag::CodeBlock(_)) => {
                in_code_block = true;
                event
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                event
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Link {
                link_type,
                dest_url: if safe_url(&dest_url) {
                    dest_url
                } else {
                    CowStr::Borrowed("#")
                },
                title,
                id,
            }),
            Event::Start(Tag::Image {
                dest_url,
                title,
                id,
                ..
            }) => Event::Start(Tag::Link {
                link_type: LinkType::Inline,
                dest_url: if safe_url(&dest_url) {
                    dest_url
                } else {
                    CowStr::Borrowed("#")
                },
                title,
                id,
            }),
            Event::End(TagEnd::Image) => Event::End(TagEnd::Link),
            Event::Text(text) if !in_code_block => Event::Text(CowStr::from(french_spacing(&text))),
            other => other,
        })
        .collect();
    let events = embed_youtube(events);
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

/// Espace fine insécable devant « : ; ! ? » et à l'intérieur des guillemets,
/// pour que la ponctuation ne passe jamais seule à la ligne.
fn french_spacing(text: &str) -> String {
    const NNBSP: char = '\u{202F}';
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\u{A0}' if matches!(chars.peek(), Some(':' | ';' | '!' | '?' | '»')) => {
                out.push(NNBSP)
            }
            '«' if matches!(chars.peek(), Some(' ' | '\u{A0}')) => {
                chars.next();
                out.push('«');
                out.push(NNBSP);
            }
            _ => out.push(c),
        }
    }
    out
}

/// Un paragraphe qui ne contient qu'un lien YouTube devient un lecteur.
/// Le lecteur n'est chargé qu'au clic (voir map.js) : rien n'est demandé à
/// YouTube tant que le visiteur ne lance pas la vidéo.
fn embed_youtube(events: Vec<Event>) -> Vec<Event> {
    let mut out = Vec::with_capacity(events.len());
    let mut i = 0;
    while i < events.len() {
        if let Event::Start(Tag::Paragraph) = events[i]
            && let Some(end) = events[i..]
                .iter()
                .position(|e| matches!(e, Event::End(TagEnd::Paragraph)))
            && let Some(id) = lone_youtube_link(&events[i + 1..i + end])
        {
            out.push(Event::Html(CowStr::from(format!(
                r#"<div class="yt" data-id="{id}"><button type="button" class="yt-play"><img src="https://i.ytimg.com/vi/{id}/hqdefault.jpg" alt="" loading="lazy"></button></div>"#
            ))));
            out.push(Event::Html(CowStr::Borrowed("\n")));
            i += end + 1;
            continue;
        }
        out.push(events[i].clone());
        i += 1;
    }
    out
}

/// Identifiant de la vidéo si le contenu est un lien YouTube et rien d'autre.
fn lone_youtube_link(inner: &[Event]) -> Option<String> {
    let text: String = match inner {
        [Event::Text(t)] => t.trim().to_owned(),
        [
            Event::Start(Tag::Link { dest_url, .. }),
            middle @ ..,
            Event::End(TagEnd::Link),
        ] if !middle.iter().any(|e| matches!(e, Event::End(TagEnd::Link))) => dest_url.to_string(),
        _ => return None,
    };
    youtube_id(&text)
}

/// Reconnaît youtube.com/watch?v=, youtu.be/, /shorts/, /embed/ et /live/.
pub fn youtube_id(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let rest = rest.strip_prefix("www.").or(Some(rest))?;
    let rest = rest.strip_prefix("m.").unwrap_or(rest);
    let candidate = if let Some(r) = rest.strip_prefix("youtu.be/") {
        r.split(['?', '&', '#', '/']).next()?
    } else {
        let r = rest.strip_prefix("youtube.com/")?;
        if let Some(q) = r.strip_prefix("watch?") {
            q.split('&').find_map(|kv| kv.strip_prefix("v="))?
        } else {
            let r = ["shorts/", "embed/", "live/"]
                .iter()
                .find_map(|p| r.strip_prefix(p))?;
            r.split(['?', '&', '#', '/']).next()?
        }
    };
    let candidate = candidate.split('#').next()?;
    (candidate.len() == 11
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    .then(|| candidate.to_owned())
}

/// Début du texte, sans mise en forme, pour les aperçus.
pub fn excerpt(markdown: &str, max_chars: usize) -> String {
    let mut text = String::new();
    for event in Parser::new_ext(markdown, options()) {
        match event {
            Event::Text(t) | Event::Code(t) => text.push_str(&t),
            // Espace entre les blocs, mais pas après du gras ou un lien.
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(
                TagEnd::Paragraph
                | TagEnd::Heading(_)
                | TagEnd::Item
                | TagEnd::BlockQuote(_)
                | TagEnd::CodeBlock,
            ) if !text.ends_with(' ') => {
                text.push(' ');
            }
            _ => {}
        }
        if text.chars().count() > max_chars {
            break;
        }
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max_chars {
        return text;
    }
    let cut: String = text.chars().take(max_chars).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if cut[..i].chars().count() > max_chars / 2 => &cut[..i],
        _ => &cut,
    };
    format!("{}…", cut.trim_end_matches([',', ';', ':', '.', ' ']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_basic_markdown() {
        let html = to_html("# Titre\n\nUn **beau** jour, *vraiment*.\n\n- un\n- deux");
        assert!(html.contains("<h1>Titre</h1>"));
        assert!(html.contains("<strong>beau</strong>"));
        assert!(html.contains("<em>vraiment</em>"));
        assert!(html.contains("<li>deux</li>"));
    }

    #[test]
    fn neutralises_html_and_scripts() {
        let html = to_html(
            "<script>alert(1)</script>\n\nTexte <img src=x onerror=alert(1)> \
             [lien](javascript:alert(1)) ![img](https://evil.example/x.png)",
        );
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(
            html.contains(r#"<a href="https://evil.example/x.png">img</a>"#),
            "{html}"
        );
    }

    #[test]
    fn youtube_links_become_players() {
        for url in [
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ?si=abc",
            "https://m.youtube.com/watch?feature=share&v=dQw4w9WgXcQ",
            "https://youtube.com/shorts/dQw4w9WgXcQ",
            "<https://www.youtube.com/embed/dQw4w9WgXcQ>",
        ] {
            let html = to_html(&format!("Avant\n\n{url}\n\nAprès"));
            assert!(
                html.contains(r#"<div class="yt" data-id="dQw4w9WgXcQ">"#),
                "{url}: {html}"
            );
            assert!(
                html.contains("<p>Avant</p>") && html.contains("<p>Après</p>"),
                "{html}"
            );
        }
    }

    #[test]
    fn youtube_link_inside_text_stays_a_link() {
        let html = to_html("Regardez https://youtu.be/dQw4w9WgXcQ ce soir");
        assert!(!html.contains("class=\"yt\""), "{html}");
        assert_eq!(youtube_id("https://youtu.be/<script>"), None);
        assert_eq!(youtube_id("https://evil.example/watch?v=dQw4w9WgXcQ"), None);
        assert_eq!(
            youtube_id("https://youtube.com.evil.example/watch?v=dQw4w9WgXcQ"),
            None
        );
        // Paragraphe contenant un lien YouTube suivi de texte et d'un autre lien : ne rien avaler.
        let multi = to_html("[vidéo](https://youtu.be/dQw4w9WgXcQ) puis [OSM](https://osm.org)");
        assert!(!multi.contains("class=\"yt\""), "{multi}");
        assert!(multi.contains("puis") && multi.contains("OSM"), "{multi}");
    }

    #[test]
    fn french_punctuation_does_not_wrap_alone() {
        let html = to_html("Voici : « super » ! Vraiment ?");
        assert!(
            html.contains("Voici\u{202F}: «\u{202F}super\u{202F}»\u{202F}! Vraiment\u{202F}?"),
            "{html}"
        );
        // Une adresse ou une heure n'est pas touchée.
        assert!(to_html("https://a.fr à 14:30").contains("https://a.fr à 14:30"));
        // Les blocs de code ne reçoivent pas d'espace fine insécable.
        let code = to_html("```\nlet x : i32 = 1;\n```");
        assert!(code.contains("let x : i32 = 1;"), "{code}");
        assert!(!code.contains('\u{202F}'), "{code}");
    }

    #[test]
    fn keeps_safe_links() {
        let html = to_html("[OSM](https://www.openstreetmap.org)");
        assert!(html.contains(r#"<a href="https://www.openstreetmap.org">OSM</a>"#));
    }

    #[test]
    fn excerpt_is_plain_and_short() {
        assert_eq!(
            excerpt("# Salut\n\nUn **beau** jour.", 100),
            "Salut Un beau jour."
        );
        let long = "mot ".repeat(100);
        let e = excerpt(&long, 30);
        assert!(e.ends_with('…'));
        assert!(e.chars().count() <= 31);
        // Caractères accentués (multi-octets UTF-8) : le seuil porte sur les caractères, pas les octets.
        assert_eq!(excerpt("éééé éééééééééééééé", 12), "éééé ééééééé…");
        assert_eq!(excerpt("ééééééé éééééééééé", 12), "ééééééé…");
    }
}
