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
    let events = Parser::new_ext(markdown, options()).map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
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
        other => other,
    });
    let mut out = String::with_capacity(markdown.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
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
        Some(i) if i > max_chars / 2 => &cut[..i],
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
    }
}
