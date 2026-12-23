use super::entities::{CommunityLink, LinkFacets, LinkPreview};
use actix_web::HttpResponse;
use chrono::NaiveDateTime;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

pub trait CommunityLinkPresenter: Send + Sync + 'static {
    fn to_http_res(&self) -> HttpResponse;
    fn to_single_json(&self, link: CommunityLink) -> HttpResponse;
    fn to_multi_json(&self, links: Vec<CommunityLink>) -> HttpResponse;
    /// The author's (or a moderator's) view, with status and note.
    fn to_own_json(&self, link: CommunityLink) -> HttpResponse;
    fn to_own_multi_json(&self, links: Vec<CommunityLink>) -> HttpResponse;
    fn to_facets_json(&self, facets: LinkFacets) -> HttpResponse;
    fn to_preview_json(&self, preview: LinkPreview) -> HttpResponse;
}

/// What the form can fill in from the link alone.
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LinkPreviewContent {
    /// `telegram`, `whatsapp`, `facebook` or `viber`.
    pub platform: String,
    /// The https URL the link would be stored with.
    pub url: String,
    /// `@name` or a phone number; null for invite links.
    pub handle: Option<String>,
    /// Kinds this link can be; one when the platform told which.
    pub kinds: Vec<String>,
    /// Name, description and count are null when the platform does not tell.
    pub name: Option<String>,
    pub description: Option<String>,
    pub members_count: Option<i64>,
}

impl From<LinkPreview> for LinkPreviewContent {
    fn from(preview: LinkPreview) -> Self {
        Self {
            platform: preview.platform.as_str().to_string(),
            url: preview.url,
            handle: preview.handle,
            kinds: preview
                .kinds
                .iter()
                .map(|k| k.as_str().to_string())
                .collect(),
            name: preview.name,
            description: preview.description,
            members_count: preview.members_count,
        }
    }
}

/// A link as the catalogue shows it: nothing about who added it.
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CommunityLinkContent {
    pub id: Uuid,
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    /// `telegram`, `whatsapp`, `facebook` or `viber`.
    pub platform: String,
    /// `channel`, `chat`, `group` or `bot`.
    pub kind: String,
    /// https URL to open.
    pub url: String,
    /// `@name` or a phone number; null for invite links.
    pub handle: Option<String>,
    pub name: String,
    pub description: Option<String>,
    /// Topic slug.
    pub topic: String,
    /// Null: the whole destination country.
    pub city: Option<String>,
    pub languages: Vec<String>,
    /// Members, subscribers or monthly users, when the platform tells.
    pub members_count: Option<i64>,
    /// When name and count were last read from the platform.
    pub metadata_refreshed_at: Option<NaiveDateTime>,
    pub verified: bool,
    /// First approval (UTC, no timezone).
    pub published_at: Option<NaiveDateTime>,
    pub created_at: NaiveDateTime,
}

impl From<CommunityLink> for CommunityLinkContent {
    fn from(link: CommunityLink) -> Self {
        Self {
            id: link.id,
            from_country_id: link.from_country_id,
            to_country_id: link.to_country_id,
            platform: link.platform,
            kind: link.kind,
            url: link.url,
            handle: link.handle,
            name: link.name,
            description: link.description,
            topic: link.topic,
            city: link.city,
            languages: link.languages.into_iter().flatten().collect(),
            members_count: link.members_count,
            metadata_refreshed_at: link.metadata_refreshed_at,
            verified: link.verified,
            published_at: link.published_at,
            created_at: link.created_at,
        }
    }
}

/// The author's view: every status, with the moderator's note.
#[derive(Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MyCommunityLinkContent {
    #[serde(flatten)]
    pub link: CommunityLinkContent,
    /// `pending`, `live` or `rejected`.
    pub status: String,
    pub moderation_note: Option<String>,
    pub submitter_is_owner: bool,
    pub updated_at: NaiveDateTime,
}

impl From<CommunityLink> for MyCommunityLinkContent {
    fn from(link: CommunityLink) -> Self {
        Self {
            status: link.status.clone(),
            moderation_note: link.moderation_note.clone(),
            submitter_is_owner: link.submitter_is_owner,
            updated_at: link.updated_at,
            link: link.into(),
        }
    }
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct MultipleCommunityLinksResponse {
    pub items: Vec<CommunityLinkContent>,
    /// Number of items in this page.
    pub total: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct MyCommunityLinksResponse {
    /// The caller's links, newest first.
    pub items: Vec<MyCommunityLinkContent>,
    /// Number of items in this page.
    pub total: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct LinkTopicCountContent {
    pub slug: String,
    pub title: String,
    pub count: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct LinkCityCountContent {
    pub city: String,
    pub count: i64,
}

#[derive(Deserialize, Serialize, ToSchema)]
pub struct LinkFacetsContent {
    /// Published links of the corridor.
    pub total: i64,
    /// Every topic in reference order, zeros included.
    pub topics: Vec<LinkTopicCountContent>,
    /// Cities that have links, busiest first.
    pub cities: Vec<LinkCityCountContent>,
}

impl From<LinkFacets> for LinkFacetsContent {
    fn from(facets: LinkFacets) -> Self {
        Self {
            total: facets.total,
            topics: facets
                .topics
                .into_iter()
                .map(|t| LinkTopicCountContent {
                    slug: t.slug,
                    title: t.title,
                    count: t.count,
                })
                .collect(),
            cities: facets
                .cities
                .into_iter()
                .map(|c| LinkCityCountContent {
                    city: c.city,
                    count: c.count,
                })
                .collect(),
        }
    }
}

#[derive(Clone, Default)]
pub struct CommunityLinkPresenterImpl {}

impl CommunityLinkPresenterImpl {
    pub fn new() -> Self {
        Self {}
    }
}

impl CommunityLinkPresenter for CommunityLinkPresenterImpl {
    fn to_http_res(&self) -> HttpResponse {
        HttpResponse::Ok().json("OK")
    }

    fn to_single_json(&self, link: CommunityLink) -> HttpResponse {
        HttpResponse::Ok().json(CommunityLinkContent::from(link))
    }

    fn to_multi_json(&self, links: Vec<CommunityLink>) -> HttpResponse {
        let items: Vec<CommunityLinkContent> = links.into_iter().map(Into::into).collect();
        let total = items.len() as i64;

        HttpResponse::Ok().json(MultipleCommunityLinksResponse { items, total })
    }

    fn to_own_json(&self, link: CommunityLink) -> HttpResponse {
        HttpResponse::Ok().json(MyCommunityLinkContent::from(link))
    }

    fn to_own_multi_json(&self, links: Vec<CommunityLink>) -> HttpResponse {
        let items: Vec<MyCommunityLinkContent> = links.into_iter().map(Into::into).collect();
        let total = items.len() as i64;

        HttpResponse::Ok().json(MyCommunityLinksResponse { items, total })
    }

    fn to_facets_json(&self, facets: LinkFacets) -> HttpResponse {
        HttpResponse::Ok().json(LinkFacetsContent::from(facets))
    }

    fn to_preview_json(&self, preview: LinkPreview) -> HttpResponse {
        HttpResponse::Ok().json(LinkPreviewContent::from(preview))
    }
}
