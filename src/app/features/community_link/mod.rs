pub mod config;
pub mod controllers;
pub mod entities;
pub mod jobs;
pub mod presenters;
pub mod repositories;
pub mod requests;
pub mod urls;
pub mod usecases;

use utoipa::OpenApi;

/// Per-feature OpenAPI doc, merged into the root doc in main.rs.
#[derive(OpenApi)]
#[openapi(
    paths(
        controllers::list_links,
        controllers::fetch_link_facets,
        controllers::fetch_link,
        controllers::list_my_links,
        controllers::create_link,
        controllers::preview_link,
        controllers::update_link,
        controllers::delete_link,
        controllers::verify_link,
    ),
    components(schemas(
        requests::ListLinksQueryRequest,
        requests::LinkFacetsQueryRequest,
        requests::MyLinksQueryRequest,
        requests::CreateLinkRequest,
        requests::PreviewLinkRequest,
        presenters::LinkPreviewContent,
        requests::UpdateLinkRequest,
        requests::VerifyLinkRequest,
        presenters::CommunityLinkContent,
        presenters::MyCommunityLinkContent,
        presenters::MultipleCommunityLinksResponse,
        presenters::MyCommunityLinksResponse,
        presenters::LinkTopicCountContent,
        presenters::LinkCityCountContent,
        presenters::LinkFacetsContent,
    )),
    tags(
        (name = "Community link", description = "Chats, channels, groups and bots of a corridor, checked by moderators")
    )
)]
pub struct ApiDoc;
