use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize, ToSchema, IntoParams)]
pub struct ListLinksQueryRequest {
    /// Home country of the corridor.
    pub from_country_id: Uuid,
    /// Destination country of the corridor.
    pub to_country_id: Uuid,
    /// Substring of the name, description or handle.
    pub q: Option<String>,
    /// Topic slug (`GET /community-link/facets` lists them).
    pub topic: Option<String>,
    /// Links of this city plus the country-wide ones.
    pub city: Option<String>,
    /// Comma-separated: `telegram`, `whatsapp`, `facebook`, `viber`.
    pub platforms: Option<String>,
    /// Comma-separated: `channel`, `chat`, `group`, `bot`.
    pub kinds: Option<String>,
    /// `recommended` (default) or `newest`.
    pub sort: Option<String>,
    /// Default 20, max 100.
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema, IntoParams)]
pub struct LinkFacetsQueryRequest {
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
}

#[derive(Debug, Deserialize, Serialize, ToSchema, IntoParams)]
pub struct MyLinksQueryRequest {
    /// Default 20, max 100.
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct PreviewLinkRequest {
    /// Link or `@username` (Telegram).
    pub url: String,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct CreateLinkRequest {
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    /// Link or `@username` (Telegram).
    pub url: String,
    /// "channel" | "chat" | "group" | "bot"
    pub kind: String,
    pub name: String,
    /// Why it is useful.
    pub description: Option<String>,
    /// Topic slug.
    pub topic: String,
    /// Omit for the whole country.
    pub city: Option<String>,
    /// Language names.
    pub languages: Option<Vec<String>>,
    /// The submitter runs this community.
    pub submitter_is_owner: Option<bool>,
}

/// Fields left out stay as they are; `""` clears `description` and `city`.
#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct UpdateLinkRequest {
    pub url: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub topic: Option<String>,
    pub city: Option<String>,
    pub languages: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
pub struct VerifyLinkRequest {
    pub verified: bool,
}
