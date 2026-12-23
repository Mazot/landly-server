use crate::data::schema::{community_links, link_topics};
use crate::error::AppError;
use chrono::NaiveDateTime;
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

fn unknown(what: &str, value: &str) -> AppError {
    AppError::UnprocessableEntity(json!({ "error": format!("Unknown {what}: {value}") }))
}

/// Where a community lives (TEXT + CHECK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkPlatform {
    Telegram,
    Whatsapp,
    Facebook,
    Viber,
}

impl LinkPlatform {
    pub fn as_str(&self) -> &'static str {
        match self {
            LinkPlatform::Telegram => "telegram",
            LinkPlatform::Whatsapp => "whatsapp",
            LinkPlatform::Facebook => "facebook",
            LinkPlatform::Viber => "viber",
        }
    }
}

impl TryFrom<&str> for LinkPlatform {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "telegram" => Ok(LinkPlatform::Telegram),
            "whatsapp" => Ok(LinkPlatform::Whatsapp),
            "facebook" => Ok(LinkPlatform::Facebook),
            "viber" => Ok(LinkPlatform::Viber),
            other => Err(unknown("link platform", other)),
        }
    }
}

/// What the link leads to (TEXT + CHECK).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LinkKind {
    Channel,
    Chat,
    Group,
    Bot,
}

impl LinkKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            LinkKind::Channel => "channel",
            LinkKind::Chat => "chat",
            LinkKind::Group => "group",
            LinkKind::Bot => "bot",
        }
    }
}

impl TryFrom<&str> for LinkKind {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "channel" => Ok(LinkKind::Channel),
            "chat" => Ok(LinkKind::Chat),
            "group" => Ok(LinkKind::Group),
            "bot" => Ok(LinkKind::Bot),
            other => Err(unknown("link kind", other)),
        }
    }
}

/// Moderation status (TEXT + CHECK). The catalogue shows only `live` links.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkStatus {
    Pending,
    Live,
    Rejected,
}

impl LinkStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            LinkStatus::Pending => "pending",
            LinkStatus::Live => "live",
            LinkStatus::Rejected => "rejected",
        }
    }
}

/// Ceilings on the submissions of one user who is not a moderator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubmissionQuota {
    /// Links waiting for moderation.
    pub max_pending: i64,
    /// Submissions in a rolling 24 hours, deleted ones included.
    pub max_per_day: i64,
}

impl SubmissionQuota {
    /// Whether one more submission fits.
    pub fn check(&self, pending: i64, today: i64) -> Result<(), AppError> {
        if pending >= self.max_pending {
            return Err(AppError::TooManyRequests(json!({
                "error": format!(
                    "You already have {pending} links waiting for moderation; \
                     please wait until they are reviewed"
                )
            })));
        }
        if today >= self.max_per_day {
            return Err(AppError::TooManyRequests(json!({
                "error": format!(
                    "You can submit at most {} links per day; please try again tomorrow",
                    self.max_per_day
                )
            })));
        }

        Ok(())
    }
}

/// What is known about a link before it is submitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkPreview {
    pub platform: LinkPlatform,
    /// Canonical https URL.
    pub url: String,
    pub handle: Option<String>,
    /// Kinds this link can be.
    pub kinds: Vec<LinkKind>,
    /// `None` when the platform does not tell (only Telegram does).
    pub name: Option<String>,
    pub description: Option<String>,
    pub members_count: Option<i64>,
}

/// Order of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LinkSort {
    /// Verified first, then by members, then newest.
    #[default]
    Recommended,
    Newest,
}

impl TryFrom<&str> for LinkSort {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "recommended" => Ok(LinkSort::Recommended),
            "newest" => Ok(LinkSort::Newest),
            other => Err(unknown("sort", other)),
        }
    }
}

/// A community link. Column order must match `schema.rs` (`Queryable`).
#[derive(Debug, Serialize, Deserialize, Queryable, Selectable, Clone)]
#[diesel(table_name = community_links)]
pub struct CommunityLink {
    pub id: Uuid,
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    pub platform: String,
    pub kind: String,
    /// Canonical https URL.
    pub url: String,
    /// What makes two links the same community; unique per corridor.
    pub url_key: String,
    /// `@name` or a phone number; `None` for invite links.
    pub handle: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub topic: String,
    /// `None`: the whole destination country.
    pub city: Option<String>,
    pub languages: Vec<Option<String>>,
    pub members_count: Option<i64>,
    pub metadata_refreshed_at: Option<NaiveDateTime>,
    /// Set by a moderator who confirmed the owner.
    pub verified: bool,
    /// The submitter says they run it — a hint for the moderator, never shown.
    pub submitter_is_owner: bool,
    pub status: String,
    pub moderation_note: Option<String>,
    pub created_by: Option<Uuid>,
    /// First approval.
    pub published_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
    pub updated_at: NaiveDateTime,
}

#[derive(Debug, Insertable, Clone)]
#[diesel(table_name = community_links)]
pub struct NewCommunityLink {
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    pub platform: String,
    pub kind: String,
    pub url: String,
    pub url_key: String,
    pub handle: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub topic: String,
    pub city: Option<String>,
    pub languages: Vec<String>,
    pub members_count: Option<i64>,
    pub metadata_refreshed_at: Option<NaiveDateTime>,
    pub submitter_is_owner: bool,
    pub status: String,
    pub created_by: Uuid,
}

/// Changes of an edit; `None` leaves a column as it is, `Some(None)` clears it.
#[derive(Debug, Default, AsChangeset, Clone)]
#[diesel(table_name = community_links)]
pub struct UpdateCommunityLink {
    pub platform: Option<String>,
    pub kind: Option<String>,
    pub url: Option<String>,
    pub url_key: Option<String>,
    pub handle: Option<Option<String>>,
    pub name: Option<String>,
    pub description: Option<Option<String>>,
    pub topic: Option<String>,
    pub city: Option<Option<String>>,
    pub languages: Option<Vec<String>>,
    pub members_count: Option<Option<i64>>,
    pub metadata_refreshed_at: Option<Option<NaiveDateTime>>,
    pub verified: Option<bool>,
    pub status: Option<String>,
    pub moderation_note: Option<Option<String>>,
    pub updated_at: Option<NaiveDateTime>,
}

#[derive(Debug, Serialize, Deserialize, Queryable, Selectable, Clone)]
#[diesel(table_name = link_topics)]
pub struct LinkTopic {
    pub slug: String,
    pub title: String,
    pub sort_order: i32,
}

/// What the catalogue is narrowed by; one corridor is always given.
#[derive(Debug, Clone, Hash)]
pub struct LinkFilters {
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    /// Substring of the name, description or handle.
    pub q: Option<String>,
    pub topic: Option<String>,
    /// Links of this city and the country-wide ones.
    pub city: Option<String>,
    pub platforms: Vec<LinkPlatform>,
    pub kinds: Vec<LinkKind>,
    pub sort: LinkSort,
    pub limit: i64,
    pub offset: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct TopicCount {
    pub slug: String,
    pub title: String,
    pub count: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct CityCount {
    pub city: String,
    pub count: i64,
}

/// Counters of one corridor's published links.
#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct LinkFacets {
    pub total: i64,
    /// Every topic, in reference order, zeros included.
    pub topics: Vec<TopicCount>,
    /// Cities with links, busiest first.
    pub cities: Vec<CityCount>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values are pinned by CHECK constraints in the migration.
    #[test]
    fn test_enum_values_round_trip() {
        for value in ["telegram", "whatsapp", "facebook", "viber"] {
            assert_eq!(LinkPlatform::try_from(value).unwrap().as_str(), value);
        }
        for value in ["channel", "chat", "group", "bot"] {
            assert_eq!(LinkKind::try_from(value).unwrap().as_str(), value);
        }
        assert_eq!(LinkStatus::Pending.as_str(), "pending");
        assert_eq!(LinkStatus::Live.as_str(), "live");
        assert_eq!(LinkStatus::Rejected.as_str(), "rejected");
        assert_eq!(LinkSort::try_from("newest").unwrap(), LinkSort::Newest);
        assert_eq!(
            LinkSort::try_from("recommended").unwrap(),
            LinkSort::default()
        );
    }

    #[test]
    fn test_unknown_values_are_rejected() {
        assert!(LinkPlatform::try_from("signal").is_err());
        assert!(LinkKind::try_from("Chat").is_err());
        assert!(LinkSort::try_from("").is_err());
    }
}
