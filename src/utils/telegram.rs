//! Reads the public preview page of a Telegram link (`https://t.me/…`), the
//! same page a browser shows before opening the app: the name, the description,
//! the member count and what kind of account it is. No API key, no bot.
//!
//! The page answers 200 even for a username that does not exist, so only its
//! content tells. It is not a documented API: anything unexpected reads as
//! [`TelegramPage::Unknown`] and the submitter types the details themselves.

use crate::error::AppError;
use serde_json::json;
use std::{future::Future, pin::Pin, time::Duration};

/// What the preview page says the link leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramPage {
    Community(TelegramCommunity),
    /// No such username.
    NotFound,
    /// A person's account: it must not be listed.
    PersonalAccount,
    /// An invite link without details, or a page this code cannot read.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelegramCommunityKind {
    Channel,
    Group,
    Bot,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TelegramCommunity {
    pub kind: TelegramCommunityKind,
    pub name: String,
    pub description: Option<String>,
    /// Subscribers, members or monthly users.
    pub members: Option<i64>,
}

pub type TelegramFuture<'a> =
    Pin<Box<dyn Future<Output = Result<TelegramPage, AppError>> + Send + 'a>>;

/// Object-safe so usecases can hold `Arc<dyn TelegramLookup>` and tests a stub.
pub trait TelegramLookup: Send + Sync + 'static {
    /// `url` must be a canonical `https://t.me/…` URL built by
    /// `community_link::urls::parse_link`.
    fn lookup<'a>(&'a self, url: &'a str) -> TelegramFuture<'a>;
}

const HOST_PREFIX: &str = "https://t.me/";
const TIMEOUT: Duration = Duration::from_secs(5);
/// The page is about 12 KB; anything far larger is not it.
const MAX_PAGE_BYTES: usize = 256 * 1024;

#[derive(Clone)]
pub struct TelegramClient {
    http: reqwest::Client,
}

impl TelegramClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            // The page never redirects; do not follow one anywhere else.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest client with a timeout");
        Self { http }
    }
}

impl Default for TelegramClient {
    fn default() -> Self {
        Self::new()
    }
}

fn unavailable() -> AppError {
    AppError::ServiceUnavailable(json!({ "error": "Telegram is unavailable" }))
}

impl TelegramLookup for TelegramClient {
    fn lookup<'a>(&'a self, url: &'a str) -> TelegramFuture<'a> {
        Box::pin(async move {
            if !url.starts_with(HOST_PREFIX) {
                return Ok(TelegramPage::Unknown);
            }
            let mut response = self.http.get(url).send().await.map_err(|e| {
                log::warn!("t.me request failed: {e}");
                unavailable()
            })?;
            if !response.status().is_success() {
                log::warn!("t.me answered {}", response.status());
                return Err(unavailable());
            }

            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
                body.extend_from_slice(&chunk);
                if body.len() > MAX_PAGE_BYTES {
                    return Ok(TelegramPage::Unknown);
                }
            }

            Ok(parse_preview_page(&String::from_utf8_lossy(&body)))
        })
    }
}

/// The text between `start` and `end`, after the first occurrence of `start`.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let rest = &text[text.find(start)? + start.len()..];
    Some(&rest[..rest.find(end)?])
}

/// The entities the page uses: the named basics and numeric ones.
fn decode_entities(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        decoded.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name
                    .strip_prefix("#x")
                    .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                    .or_else(|| name.strip_prefix('#').and_then(|n| n.parse().ok()))
                    .and_then(char::from_u32),
            };
            c.map(|c| (c, end))
        });
        match entity {
            Some((c, end)) => {
                decoded.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

fn meta(page: &str, property: &str) -> Option<String> {
    let start = format!("<meta property=\"{property}\" content=\"");
    let value = decode_entities(between(page, &start, "\"")?);
    // Line breaks arrive as runs of tabs; one line of text is what is wanted.
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty()).then_some(value)
}

/// `"8 905 159 subscribers"` → `8905159` when the line ends in one of `units`.
fn count_of(line: &str, units: &[&str]) -> Option<i64> {
    let line = line.split(',').next()?.trim();
    let number = units.iter().find_map(|unit| line.strip_suffix(unit))?;
    let digits: String = number.chars().filter(|c| !c.is_whitespace()).collect();
    digits.parse().ok()
}

pub fn parse_preview_page(page: &str) -> TelegramPage {
    let Some(name) = meta(page, "og:title") else {
        return TelegramPage::Unknown;
    };
    if name.starts_with("Telegram: Contact @") {
        return TelegramPage::NotFound;
    }

    // Each "extra" line under the title: a count or the @username.
    let extras: Vec<String> = page
        .split("<div class=\"tgme_page_extra\">")
        .skip(1)
        .filter_map(|rest| rest.split("</div>").next())
        .map(|line| decode_entities(line).trim().to_string())
        .collect();
    let count = |units: &[&str]| extras.iter().find_map(|line| count_of(line, units));
    let button = between(page, "class=\"tgme_action_button_new", "</a>")
        .and_then(|a| a.split_once('>'))
        .map(|(_, text)| text.trim());

    let (kind, members) = if let Some(n) = count(&["subscribers", "subscriber"]) {
        (TelegramCommunityKind::Channel, Some(n))
    } else if let Some(n) = count(&["members", "member"]) {
        (TelegramCommunityKind::Group, Some(n))
    } else if button == Some("Start Bot") {
        (
            TelegramCommunityKind::Bot,
            count(&["monthly users", "monthly user"]),
        )
    } else if button == Some("Send Message") {
        return TelegramPage::PersonalAccount;
    } else {
        return TelegramPage::Unknown;
    };

    TelegramPage::Community(TelegramCommunity {
        kind,
        name,
        description: meta(page, "og:description"),
        members,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(title: &str, extras: &[&str], button: &str) -> String {
        let extras: String = extras
            .iter()
            .map(|e| format!("<div class=\"tgme_page_extra\">{e}</div>\n"))
            .collect();
        format!(
            "<meta property=\"og:title\" content=\"{title}\">\n\
             <meta property=\"og:description\" content=\"Ask &amp; answer &#33;\">\n\
             {extras}<div class=\"tgme_page_action\">\n  \
             <a class=\"tgme_action_button_new shine\" href=\"tg://resolve?domain=x\">{button}</a>\n</div>"
        )
    }

    fn community(page: &str) -> TelegramCommunity {
        match parse_preview_page(page) {
            TelegramPage::Community(c) => c,
            other => panic!("expected a community, got {other:?}"),
        }
    }

    #[test]
    fn test_channels_groups_and_bots() {
        let channel = community(&page(
            "News &gt; more",
            &["8 905 159 subscribers"],
            "View in Telegram",
        ));
        assert_eq!(channel.kind, TelegramCommunityKind::Channel);
        assert_eq!(channel.members, Some(8_905_159));
        assert_eq!(channel.name, "News > more");
        assert_eq!(channel.description.as_deref(), Some("Ask & answer !"));

        let group = community(&page(
            "Chat",
            &["9 753 members, 991 online"],
            "View in Telegram",
        ));
        assert_eq!(
            (group.kind, group.members),
            (TelegramCommunityKind::Group, Some(9_753))
        );
        let tiny = community(&page("Chat", &["1 member"], "View in Telegram"));
        assert_eq!(tiny.members, Some(1));

        let bot = community(&page(
            "Bot",
            &["\n  @some_bot\n", "7 793 343 monthly users"],
            "Start Bot",
        ));
        assert_eq!(
            (bot.kind, bot.members),
            (TelegramCommunityKind::Bot, Some(7_793_343))
        );
        assert_eq!(
            community(&page("Bot", &["@new_bot"], "Start Bot")).members,
            None
        );
    }

    #[test]
    fn test_people_missing_names_and_unreadable_pages() {
        assert_eq!(
            parse_preview_page(&page("Telegram: Contact @nobody_here", &[], "Send Message")),
            TelegramPage::NotFound
        );
        assert_eq!(
            parse_preview_page(&page("Ivan", &["@ivan"], "Send Message")),
            TelegramPage::PersonalAccount
        );
        assert_eq!(
            parse_preview_page(
                "<meta property=\"og:title\" content=\"Join group chat on Telegram\">"
            ),
            TelegramPage::Unknown
        );
        assert_eq!(parse_preview_page("<html></html>"), TelegramPage::Unknown);
    }

    #[test]
    fn test_unknown_entities_are_left_alone() {
        assert_eq!(decode_entities("A &copy; & B &#x41;"), "A &copy; & B A");
    }
}
