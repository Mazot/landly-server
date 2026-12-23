//! Reads what a user pasted into "Link or @username". Only https links to the
//! known hosts of the four platforms are accepted, rebuilt from their checked
//! parts, so a stored URL can never point anywhere else.

use super::entities::{LinkKind, LinkPlatform};
use crate::error::AppError;
use reqwest::Url;
use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedLink {
    pub platform: LinkPlatform,
    /// Canonical https URL.
    pub url: String,
    /// What makes two links the same community.
    pub url_key: String,
    /// `@name` or a phone number; `None` for invite links.
    pub handle: Option<String>,
    /// Kinds such a link can be.
    pub kinds: &'static [LinkKind],
}

const TELEGRAM_BOT: &[LinkKind] = &[LinkKind::Bot];
const TELEGRAM_PUBLIC: &[LinkKind] = &[LinkKind::Channel, LinkKind::Chat, LinkKind::Group];
const TELEGRAM_INVITE: &[LinkKind] = &[LinkKind::Channel, LinkKind::Chat, LinkKind::Group];
const WHATSAPP_INVITE: &[LinkKind] = &[LinkKind::Chat, LinkKind::Group];
const WHATSAPP_CHANNEL: &[LinkKind] = &[LinkKind::Channel];
const WHATSAPP_NUMBER: &[LinkKind] = &[LinkKind::Bot];
const FACEBOOK_GROUP: &[LinkKind] = &[LinkKind::Group, LinkKind::Chat];
const FACEBOOK_PAGE: &[LinkKind] = &[LinkKind::Channel];
const VIBER_INVITE: &[LinkKind] = &[LinkKind::Chat, LinkKind::Group, LinkKind::Channel];

/// First path segments of t.me that are not usernames.
const TELEGRAM_RESERVED: [&str; 13] = [
    "addemoji",
    "addlist",
    "addstickers",
    "boost",
    "c",
    "confirmphone",
    "iv",
    "joinchat",
    "login",
    "proxy",
    "setlanguage",
    "share",
    "socks",
];

/// First path segments of facebook.com that are not pages.
const FACEBOOK_RESERVED: [&str; 13] = [
    "events",
    "groups",
    "login",
    "marketplace",
    "messages",
    "people",
    "photo",
    "profile.php",
    "reel",
    "share",
    "sharer",
    "sharer.php",
    "watch",
];

fn unsupported() -> AppError {
    AppError::UnprocessableEntity(json!({
        "error": "url must be a Telegram, WhatsApp, Facebook or Viber link to a chat, channel, group or bot"
    }))
}

/// `text` consists of ASCII letters, digits and `extra` only.
fn token(text: &str, min: usize, max: usize, extra: &str) -> bool {
    (min..=max).contains(&text.len())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
}

pub fn parse_link(input: &str) -> Result<ParsedLink, AppError> {
    let input = input.trim();
    if let Some(name) = input.strip_prefix('@') {
        return telegram_username(name);
    }

    let with_scheme = if input.contains("://") {
        input.to_string()
    } else {
        format!("https://{input}")
    };
    let url = Url::parse(&with_scheme).map_err(|_| unsupported())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
    {
        return Err(unsupported());
    }

    let host = url.host_str().ok_or_else(unsupported)?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let segments: Vec<&str> = url
        .path_segments()
        .map(|parts| parts.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    match host {
        "t.me" | "telegram.me" => telegram(&segments),
        "chat.whatsapp.com" => whatsapp_invite(&segments),
        "whatsapp.com" => whatsapp_channel(&segments),
        "wa.me" => whatsapp_number(&segments),
        "facebook.com" | "m.facebook.com" | "fb.com" => facebook(&segments),
        "invite.viber.com" => viber(&url, &segments),
        _ => Err(unsupported()),
    }
}

fn telegram(segments: &[&str]) -> Result<ParsedLink, AppError> {
    match segments {
        ["joinchat", hash] => telegram_invite(hash),
        // `/s/name` is the web preview of a public channel.
        ["s", name] => telegram_username(name),
        [single] => match single.strip_prefix('+') {
            Some(hash) => telegram_invite(hash),
            None => telegram_username(single),
        },
        _ => Err(unsupported()),
    }
}

fn telegram_invite(hash: &str) -> Result<ParsedLink, AppError> {
    if !token(hash, 8, 64, "_-") {
        return Err(unsupported());
    }
    Ok(ParsedLink {
        platform: LinkPlatform::Telegram,
        url: format!("https://t.me/+{hash}"),
        // Invite hashes are case-sensitive.
        url_key: format!("telegram:+{hash}"),
        handle: None,
        kinds: TELEGRAM_INVITE,
    })
}

fn telegram_username(name: &str) -> Result<ParsedLink, AppError> {
    let lower = name.to_ascii_lowercase();
    if !token(name, 4, 32, "_")
        || !name.starts_with(|c: char| c.is_ascii_alphabetic())
        || TELEGRAM_RESERVED.contains(&lower.as_str())
    {
        return Err(unsupported());
    }
    Ok(ParsedLink {
        platform: LinkPlatform::Telegram,
        url: format!("https://t.me/{name}"),
        url_key: format!("telegram:{lower}"),
        handle: Some(format!("@{name}")),
        // Telegram reserves the "bot" ending for bots.
        kinds: if lower.ends_with("bot") {
            TELEGRAM_BOT
        } else {
            TELEGRAM_PUBLIC
        },
    })
}

fn whatsapp_invite(segments: &[&str]) -> Result<ParsedLink, AppError> {
    match segments {
        [code] if token(code, 8, 64, "_-") => Ok(ParsedLink {
            platform: LinkPlatform::Whatsapp,
            url: format!("https://chat.whatsapp.com/{code}"),
            url_key: format!("whatsapp:{code}"),
            handle: None,
            kinds: WHATSAPP_INVITE,
        }),
        _ => Err(unsupported()),
    }
}

fn whatsapp_channel(segments: &[&str]) -> Result<ParsedLink, AppError> {
    match segments {
        ["channel", id] if token(id, 8, 64, "_-") => Ok(ParsedLink {
            platform: LinkPlatform::Whatsapp,
            url: format!("https://whatsapp.com/channel/{id}"),
            url_key: format!("whatsapp:channel/{id}"),
            handle: None,
            kinds: WHATSAPP_CHANNEL,
        }),
        _ => Err(unsupported()),
    }
}

fn whatsapp_number(segments: &[&str]) -> Result<ParsedLink, AppError> {
    match segments {
        [number]
            if (7..=15).contains(&number.len()) && number.chars().all(|c| c.is_ascii_digit()) =>
        {
            Ok(ParsedLink {
                platform: LinkPlatform::Whatsapp,
                url: format!("https://wa.me/{number}"),
                url_key: format!("whatsapp:+{number}"),
                handle: Some(format!("+{number}")),
                kinds: WHATSAPP_NUMBER,
            })
        }
        _ => Err(unsupported()),
    }
}

fn facebook(segments: &[&str]) -> Result<ParsedLink, AppError> {
    let (path, kinds) = match segments {
        ["groups", group] if token(group, 1, 100, "._-") => {
            (format!("groups/{group}"), FACEBOOK_GROUP)
        }
        [page]
            if token(page, 1, 100, "._-")
                && !FACEBOOK_RESERVED.contains(&page.to_ascii_lowercase().as_str()) =>
        {
            (page.to_string(), FACEBOOK_PAGE)
        }
        _ => return Err(unsupported()),
    };
    Ok(ParsedLink {
        platform: LinkPlatform::Facebook,
        url: format!("https://www.facebook.com/{path}"),
        url_key: format!("facebook:{}", path.to_ascii_lowercase()),
        handle: Some(format!("facebook.com/{path}")),
        kinds,
    })
}

fn viber(url: &Url, segments: &[&str]) -> Result<ParsedLink, AppError> {
    if !segments.is_empty() {
        return Err(unsupported());
    }
    let (key, value) = url
        .query_pairs()
        .find(|(key, _)| key == "g2" || key == "g")
        .ok_or_else(unsupported)?;
    // Base64-like; a `+` pasted unescaped arrives as a space.
    let value = value.replace(' ', "+");
    if !token(&value, 8, 200, "+/=_-") {
        return Err(unsupported());
    }

    let mut canonical = Url::parse("https://invite.viber.com/").map_err(|_| unsupported())?;
    canonical.query_pairs_mut().append_pair(&key, &value);
    Ok(ParsedLink {
        platform: LinkPlatform::Viber,
        url: canonical.to_string(),
        url_key: format!("viber:{value}"),
        handle: None,
        kinds: VIBER_INVITE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(input: &str) -> ParsedLink {
        // Nothing of the input in the message (CodeQL reads "username" as secret).
        let Ok(link) = parse_link(input) else {
            panic!("a supported link should parse")
        };
        link
    }

    #[test]
    fn test_telegram_usernames_share_one_key_whatever_the_spelling() {
        for input in [
            "@Berlin_RU_chat",
            "t.me/berlin_ru_chat",
            "http://t.me/berlin_ru_chat/",
            "https://telegram.me/BERLIN_RU_CHAT?start=abc",
            " https://t.me/s/berlin_ru_chat ",
        ] {
            let link = parsed(input);
            assert_eq!(link.url_key, "telegram:berlin_ru_chat", "{input}");
            assert_eq!(link.platform, LinkPlatform::Telegram);
            assert!(link.url.starts_with("https://t.me/"));
            assert!(!link.kinds.contains(&LinkKind::Bot));
        }
        assert_eq!(parsed("@Termin_Watch_Bot").kinds, TELEGRAM_BOT);
        assert_eq!(parsed("@jobs_de").handle.as_deref(), Some("@jobs_de"));
    }

    #[test]
    fn test_invite_links_keep_their_case_and_have_no_handle() {
        let invite = parsed("https://t.me/+AbCdEf123456");
        assert_eq!(invite.url_key, "telegram:+AbCdEf123456");
        assert_eq!(invite.handle, None);
        assert_eq!(
            parsed("t.me/joinchat/AbCdEf123456").url,
            "https://t.me/+AbCdEf123456"
        );
    }

    #[test]
    fn test_whatsapp_facebook_and_viber_links() {
        let group = parsed("https://chat.whatsapp.com/AbC123def456");
        assert_eq!(group.platform, LinkPlatform::Whatsapp);
        assert_eq!(group.kinds, WHATSAPP_INVITE);
        assert_eq!(
            parsed("whatsapp.com/channel/0029VaAbCdEf").kinds,
            WHATSAPP_CHANNEL
        );
        let bot = parsed("https://wa.me/493000001122");
        assert_eq!(bot.handle.as_deref(), Some("+493000001122"));
        assert_eq!(bot.kinds, WHATSAPP_NUMBER);

        let facebook = parsed("m.facebook.com/groups/Russians.Hamburg/");
        assert_eq!(
            facebook.url,
            "https://www.facebook.com/groups/Russians.Hamburg"
        );
        assert_eq!(facebook.url_key, "facebook:groups/russians.hamburg");
        assert_eq!(parsed("fb.com/landly").kinds, FACEBOOK_PAGE);

        let viber = parsed("https://invite.viber.com/?g2=AQBx%2Babc%2F123%3D&lang=en");
        assert_eq!(viber.url_key, "viber:AQBx+abc/123=");
        assert_eq!(
            viber.url,
            "https://invite.viber.com/?g2=AQBx%2Babc%2F123%3D"
        );
        assert_eq!(parsed(&viber.url), viber, "the canonical URL parses back");
    }

    #[test]
    fn test_everything_else_is_refused() {
        for input in [
            "",
            "@abc",
            "@1name",
            "@two words",
            "javascript:alert(1)",
            "tg://resolve?domain=name",
            "https://evil.example/t.me/berlin",
            "https://t.me.evil.example/berlin",
            "https://t.me@evil.example/berlin",
            "https://user:pass@t.me/berlin",
            "https://t.me:8443/berlin",
            "https://t.me/",
            "https://t.me/share",
            "https://t.me/c/123/45",
            "https://t.me/berlin/123",
            "https://t.me/+short",
            "https://wa.me/abc",
            "https://chat.whatsapp.com/",
            "https://facebook.com/profile.php?id=1",
            "https://facebook.com/groups",
            "https://facebook.com/%3Cscript%3E",
            "https://invite.viber.com/?x=1",
            "+49 30 0000 1122",
        ] {
            assert!(parse_link(input).is_err(), "{input:?} must be refused");
        }
    }
}
