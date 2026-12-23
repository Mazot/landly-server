use super::{
    requests::{
        CreateLinkRequest, LinkFacetsQueryRequest, ListLinksQueryRequest, MyLinksQueryRequest,
        PreviewLinkRequest, UpdateLinkRequest, VerifyLinkRequest,
    },
    usecases::{CreateLinkUsecaseInput, ListLinksUsecaseInput, UpdateLinkUsecaseInput},
};
use crate::app::drivers::middlewares::state::AppState;
use crate::error::AppError;
use actix_web::{
    HttpMessage, HttpRequest, HttpResponse,
    web::{Data, Json, Path, Query},
};
use serde_json::json;
use uuid::Uuid;

/// Extracts the authenticated user id inserted by the auth middleware.
fn caller_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    req.extensions()
        .get::<Uuid>()
        .copied()
        .ok_or_else(|| AppError::Unauthorized(json!({ "error": "Missing authenticated user" })))
}

/// Splits a comma-separated query value, dropping empty chunks.
fn parse_csv(value: &Option<String>) -> Vec<String> {
    value
        .as_deref()
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn page(limit: Option<i64>, offset: Option<i64>) -> (i64, i64) {
    (
        limit.unwrap_or(20).clamp(0, 100),
        offset.unwrap_or(0).max(0),
    )
}

// [authorship] AI-generated (Claude) — the whole community_link feature is new.
#[utoipa::path(
    get,
    path = "/community-link/list",
    context_path = "/api",
    params(ListLinksQueryRequest),
    responses(
        (status = 200, description = "Published links of the corridor", body = super::presenters::MultipleCommunityLinksResponse),
        (status = 422, description = "Unknown platform, kind or sort", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn list_links(
    state: Data<AppState>,
    query: Query<ListLinksQueryRequest>,
) -> Result<HttpResponse, AppError> {
    let (limit, offset) = page(query.limit, query.offset);

    state
        .di_container
        .community_link_usecase
        .list_links(ListLinksUsecaseInput {
            from_country_id: query.from_country_id,
            to_country_id: query.to_country_id,
            q: query.q.clone(),
            topic: query.topic.clone(),
            city: query.city.clone(),
            platforms: parse_csv(&query.platforms),
            kinds: parse_csv(&query.kinds),
            sort: query.sort.clone(),
            limit,
            offset,
        })
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    get,
    path = "/community-link/facets",
    context_path = "/api",
    params(LinkFacetsQueryRequest),
    responses(
        (status = 200, description = "Counters of the corridor's published links by topic and city", body = super::presenters::LinkFacetsContent),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn fetch_link_facets(
    state: Data<AppState>,
    query: Query<LinkFacetsQueryRequest>,
) -> Result<HttpResponse, AppError> {
    state
        .di_container
        .community_link_usecase
        .fetch_facets(query.from_country_id, query.to_country_id)
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    get,
    path = "/community-link/fetch/{id}",
    context_path = "/api",
    params(("id" = Uuid, Path, description = "Link ID")),
    responses(
        (status = 200, description = "A published link", body = super::presenters::CommunityLinkContent),
        (status = 404, description = "No published link with this ID", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn fetch_link(state: Data<AppState>, id: Path<Uuid>) -> Result<HttpResponse, AppError> {
    state
        .di_container
        .community_link_usecase
        .fetch_link(id.into_inner())
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    get,
    path = "/community-link/mine",
    context_path = "/api",
    params(MyLinksQueryRequest),
    responses(
        (status = 200, description = "The caller's links in every status, newest first, with the moderator's note", body = super::presenters::MyCommunityLinksResponse),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn list_my_links(
    req: HttpRequest,
    state: Data<AppState>,
    query: Query<MyLinksQueryRequest>,
) -> Result<HttpResponse, AppError> {
    let caller = caller_user_id(&req)?;
    let (limit, offset) = page(query.limit, query.offset);

    state
        .di_container
        .community_link_usecase
        .fetch_my_links(caller, limit, offset)
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    post,
    path = "/community-link/create",
    context_path = "/api",
    request_body = CreateLinkRequest,
    responses(
        (status = 200, description = "Submitted; waits for moderation as `pending`", body = super::presenters::MyCommunityLinkContent),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 422, description = "Invalid input, unsupported link or topic, or the corridor already lists it (constraint community_links_url_corridor_key)", body = AppError),
        (status = 429, description = "Rate limit or submission quota exceeded: at most 10 links waiting for moderation and 20 submissions per day for regular users", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn create_link(
    req: HttpRequest,
    state: Data<AppState>,
    form: Json<CreateLinkRequest>,
) -> Result<HttpResponse, AppError> {
    let caller = caller_user_id(&req)?;
    let form = form.into_inner();

    state
        .di_container
        .community_link_usecase
        .create_link(CreateLinkUsecaseInput {
            caller_user_id: caller,
            from_country_id: form.from_country_id,
            to_country_id: form.to_country_id,
            url: form.url,
            kind: form.kind,
            name: form.name,
            description: form.description,
            topic: form.topic,
            city: form.city,
            languages: form.languages.unwrap_or_default(),
            submitter_is_owner: form.submitter_is_owner.unwrap_or(false),
        })
        .await
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    post,
    path = "/community-link/preview",
    context_path = "/api",
    request_body = PreviewLinkRequest,
    responses(
        (status = 200, description = "What the link is, with Telegram's name, description and count when it tells", body = super::presenters::LinkPreviewContent),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 422, description = "Unsupported link, unknown Telegram username or a personal account", body = AppError),
        (status = 429, description = "Rate limit", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn preview_link(
    state: Data<AppState>,
    form: Json<PreviewLinkRequest>,
) -> Result<HttpResponse, AppError> {
    state
        .di_container
        .community_link_usecase
        .preview_link(form.into_inner().url)
        .await
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    put,
    path = "/community-link/update/{id}",
    context_path = "/api",
    params(("id" = Uuid, Path, description = "Link ID")),
    request_body = UpdateLinkRequest,
    responses(
        (status = 200, description = "Updated; a creator edit of a published link sends it back to `pending`", body = super::presenters::MyCommunityLinkContent),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 403, description = "Forbidden (creator or moderator)", body = AppError),
        (status = 404, description = "Not found", body = AppError),
        (status = 422, description = "Invalid input", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn update_link(
    req: HttpRequest,
    state: Data<AppState>,
    id: Path<Uuid>,
    form: Json<UpdateLinkRequest>,
) -> Result<HttpResponse, AppError> {
    let caller = caller_user_id(&req)?;
    let form = form.into_inner();

    state
        .di_container
        .community_link_usecase
        .update_link(
            id.into_inner(),
            caller,
            UpdateLinkUsecaseInput {
                url: form.url,
                kind: form.kind,
                name: form.name,
                description: form.description,
                topic: form.topic,
                city: form.city,
                languages: form.languages,
            },
        )
        .await
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    delete,
    path = "/community-link/delete/{id}",
    context_path = "/api",
    params(("id" = Uuid, Path, description = "Link ID")),
    responses(
        (status = 200, description = "Deleted"),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 403, description = "Forbidden (creator or moderator)", body = AppError),
        (status = 404, description = "Not found", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn delete_link(
    req: HttpRequest,
    state: Data<AppState>,
    id: Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let caller = caller_user_id(&req)?;

    state
        .di_container
        .community_link_usecase
        .delete_link(id.into_inner(), caller)
}

// [authorship] AI-generated (Claude).
#[utoipa::path(
    put,
    path = "/community-link/verify/{id}",
    context_path = "/api",
    params(("id" = Uuid, Path, description = "Link ID")),
    request_body = VerifyLinkRequest,
    responses(
        (status = 200, description = "Owner-confirmed mark set or removed", body = super::presenters::MyCommunityLinkContent),
        (status = 401, description = "Unauthorized", body = AppError),
        (status = 403, description = "Moderator only, and not on their own link", body = AppError),
        (status = 404, description = "Not found", body = AppError),
        (status = 500, description = "Internal server error", body = AppError)
    ),
    tag = "Community link"
)]
pub async fn verify_link(
    req: HttpRequest,
    state: Data<AppState>,
    id: Path<Uuid>,
    form: Json<VerifyLinkRequest>,
) -> Result<HttpResponse, AppError> {
    let caller = caller_user_id(&req)?;

    state
        .di_container
        .community_link_usecase
        .set_verified(id.into_inner(), caller, form.verified)
}

/// DB-backed HTTP tests (skipped without TEST_DATABASE_URL, see test_support).
#[cfg(test)]
mod http_tests {
    use crate::app::features::community_link::entities::{NewCommunityLink, SubmissionQuota};
    use crate::app::features::community_link::presenters::CommunityLinkPresenterImpl;
    use crate::app::features::community_link::repositories::{
        CommunityLinkRepository, CommunityLinkRepositoryImpl,
    };
    use crate::app::features::community_link::usecases::{
        CommunityLinkUsecase, UpdateLinkUsecaseInput,
    };
    use crate::app::features::moderation::repositories::ModerationRepositoryImpl;
    use crate::data::schema::community_links;
    use crate::error::AppError;
    use crate::test_support::{self as ts, TestUser, call, require_db, test_app};
    use crate::utils::cache::{CacheService, NoOpCacheService, TypedCache};
    use crate::utils::db::DbPool;
    use crate::utils::telegram::{TelegramFuture, TelegramLookup, TelegramPage};
    use actix_web::http::{Method, StatusCode};
    use diesel::prelude::*;
    use serde_json::{Value, json};
    use serial_test::serial;
    use std::sync::Arc;
    use uuid::Uuid;

    /// A fresh corridor, so the test sees only its own links.
    fn corridor(pool: &DbPool) -> (Uuid, Uuid) {
        (ts::country(pool).id, ts::country(pool).id)
    }

    fn body(corridor: (Uuid, Uuid), extra: Value) -> Value {
        let mut body = json!({
            "from_country_id": corridor.0,
            "to_country_id": corridor.1,
            "url": format!("@c_{}", ts::unique()),
            "kind": "chat",
            "name": "Newcomers",
            "topic": "newcomers",
        });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    }

    fn publish(pool: &DbPool, id: &str) {
        diesel::update(community_links::table.find(id.parse::<Uuid>().unwrap()))
            .set((
                community_links::status.eq("live"),
                community_links::published_at.eq(chrono::Utc::now().naive_utc()),
            ))
            .execute(&mut pool.get().unwrap())
            .unwrap();
    }

    fn query(corridor: (Uuid, Uuid), extra: &str) -> String {
        format!(
            "from_country_id={}&to_country_id={}{extra}",
            corridor.0, corridor.1
        )
    }

    fn names(list: &Value) -> Vec<&str> {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap())
            .collect()
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_a_link_is_listed_only_once_published_and_filters_narrow_the_list() {
        let pool = require_db!();
        let app = test_app!(pool);
        let me: TestUser = ts::user(&pool, "user");
        let corridor = corridor(&pool);

        let mut ids = Vec::new();
        for extra in [
            json!({ "name": "Berlin chat", "city": "Berlin" }),
            json!({ "name": "Hamburg chat", "city": "Hamburg", "topic": "jobs" }),
            json!({ "name": "Germany bot", "kind": "bot", "url": format!("@c_{}_bot", ts::unique()) }),
            json!({ "name": "100% sale", "kind": "group", "topic": "buy-sell",
                    "url": "https://chat.whatsapp.com/".to_string() + &ts::unique() }),
        ] {
            let (status, created) = call(
                &app,
                Method::POST,
                "/api/community-link/create",
                Some(&me.token),
                Some(body(corridor, extra)),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{created}");
            assert_eq!(created["status"], "pending");
            ids.push(created["id"].as_str().unwrap().to_string());
        }

        let list = async |extra: &str| {
            let path = format!("/api/community-link/list?{}", query(corridor, extra));
            let (status, body) = call(&app, Method::GET, &path, None, None).await;
            assert_eq!(status, StatusCode::OK, "{body}");
            body
        };
        assert_eq!(list("").await["total"], 0, "pending links are not listed");
        let (status, _) = call(
            &app,
            Method::GET,
            &format!("/api/community-link/fetch/{}", ids[0]),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);

        for id in &ids {
            publish(&pool, id);
        }

        assert_eq!(list("").await["total"], 4);
        let berlin = list("&city=berlin&sort=newest").await;
        assert!(!names(&berlin).contains(&"Hamburg chat"));
        assert_eq!(berlin["total"], 3, "the city's and the country-wide links");
        assert_eq!(names(&list("&topic=jobs").await), ["Hamburg chat"]);
        assert_eq!(names(&list("&kinds=bot").await), ["Germany bot"]);
        assert_eq!(names(&list("&platforms=whatsapp").await), ["100% sale"]);
        assert_eq!(names(&list("&q=100%25").await), ["100% sale"]);
        assert_eq!(list("&q=%25zz").await["total"], 0, "% is literal");

        let (status, facets) = call(
            &app,
            Method::GET,
            &format!("/api/community-link/facets?{}", query(corridor, "")),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(facets["total"], 4);
        assert_eq!(facets["topics"].as_array().unwrap().len(), 10);
        assert_eq!(facets["topics"][0]["slug"], "newcomers");
        assert_eq!(facets["topics"][0]["count"], 2);
        assert_eq!(facets["cities"].as_array().unwrap().len(), 2);

        let (status, one) = call(
            &app,
            Method::GET,
            &format!("/api/community-link/fetch/{}", ids[0]),
            None,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        for private in ["createdBy", "moderationNote", "submitterIsOwner", "status"] {
            assert!(one.get(private).is_none(), "{private} must not be public");
        }
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_refresh_queries_and_the_automatic_report() {
        let pool = require_db!();
        let app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let (status, created) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            Some(&me.token),
            Some(body(corridor(&pool), json!({}))),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{created}");
        let id: Uuid = created["id"].as_str().unwrap().parse().unwrap();
        let repo = repository(&pool);
        let now = chrono::Utc::now().naive_utc();
        let due = |before| {
            repo.list_telegram_due(before)
                .unwrap()
                .iter()
                .any(|link| link.id == id)
        };

        assert!(!due(now), "a pending link is not refreshed");
        publish(&pool, &id.to_string());
        assert!(due(now), "never read");
        let url_key = repo.fetch(id).unwrap().url_key;
        assert!(
            repo.store_members_count(id, &url_key, Some(7), now)
                .unwrap()
        );
        assert!(!due(now - chrono::Duration::hours(1)), "read just now");
        assert!(due(now + chrono::Duration::hours(1)));

        repo.report_once(id, "gone").unwrap();
        repo.report_once(id, "gone").unwrap();
        let conn = &mut pool.get().unwrap();
        let filed: i64 = crate::data::schema::reports::table
            .filter(crate::data::schema::reports::target_id.eq(id))
            .count()
            .get_result(conn)
            .unwrap();
        assert_eq!(filed, 1);
        let (count, updated_at): (Option<i64>, chrono::NaiveDateTime) = community_links::table
            .find(id)
            .select((community_links::members_count, community_links::updated_at))
            .first(conn)
            .unwrap();
        assert_eq!(count, Some(7));
        assert!(updated_at < now, "a refresh is not an edit");
    }

    fn repository(pool: &DbPool) -> CommunityLinkRepositoryImpl {
        CommunityLinkRepositoryImpl::new(
            pool.clone(),
            TypedCache::new(Arc::new(NoOpCacheService) as Arc<dyn CacheService>),
        )
    }

    fn record(corridor: (Uuid, Uuid), author: Uuid) -> NewCommunityLink {
        let name = format!("c_{}", ts::unique());
        NewCommunityLink {
            from_country_id: corridor.0,
            to_country_id: corridor.1,
            platform: "telegram".to_string(),
            kind: "chat".to_string(),
            url: format!("https://t.me/{name}"),
            url_key: format!("telegram:{name}"),
            handle: None,
            name,
            description: None,
            topic: "newcomers".to_string(),
            city: None,
            languages: vec![],
            members_count: None,
            metadata_refreshed_at: None,
            submitter_is_owner: false,
            status: "pending".to_string(),
            created_by: author,
        }
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_parallel_submissions_cannot_pass_the_quota_and_deleting_refunds_nothing() {
        let pool = require_db!();
        let _app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let corridor = corridor(&pool);
        let quota = SubmissionQuota {
            max_pending: 2,
            max_per_day: 3,
        };

        let attempts: Vec<_> = (0..6)
            .map(|_| {
                let (repo, record) = (repository(&pool), record(corridor, me.id));
                std::thread::spawn(move || repo.create(record, json!({}), Some(quota)))
            })
            .collect();
        let results: Vec<_> = attempts.into_iter().map(|t| t.join().unwrap()).collect();
        let created: Vec<_> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
        assert_eq!(created.len(), 2, "no more than may wait");
        assert!(
            results
                .iter()
                .filter_map(|r| r.as_ref().err())
                .all(|e| matches!(e, AppError::TooManyRequests(_)))
        );

        // Deleted links free the waiting places but not the day's count.
        let repo = repository(&pool);
        for link in created {
            repo.delete(link.id).unwrap();
        }
        let since = chrono::Utc::now().naive_utc() - chrono::Duration::hours(1);
        assert_eq!(repo.count_pending_created_by(me.id).unwrap(), 0);
        assert_eq!(repo.count_created_since(me.id, since).unwrap(), 2);
        let third = repo
            .create(record(corridor, me.id), json!({}), Some(quota))
            .unwrap();
        repo.delete(third.id).unwrap();
        assert!(matches!(
            repo.create(record(corridor, me.id), json!({}), Some(quota)),
            Err(AppError::TooManyRequests(_))
        ));
        assert!(
            repo.create(record(corridor, me.id), json!({}), None)
                .is_ok(),
            "moderators have no quota"
        );
    }

    /// Approves the link while its owner's new address is still being read.
    struct ApprovesMeanwhile(DbPool, Uuid);

    impl TelegramLookup for ApprovesMeanwhile {
        fn lookup<'a>(&'a self, _url: &'a str) -> TelegramFuture<'a> {
            Box::pin(async move {
                diesel::update(community_links::table.find(self.1))
                    .set((
                        community_links::status.eq("live"),
                        community_links::updated_at.eq(chrono::Utc::now().naive_utc()),
                    ))
                    .execute(&mut self.0.get().unwrap())
                    .unwrap();
                Ok(TelegramPage::Unknown)
            })
        }
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_nothing_is_written_over_a_link_that_changed_meanwhile() {
        let pool = require_db!();
        let _app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let repo = repository(&pool);
        let link = repo
            .create(record(corridor(&pool), me.id), json!({}), None)
            .unwrap();
        let usecase = CommunityLinkUsecase::new(
            Arc::new(repository(&pool)),
            Arc::new(CommunityLinkPresenterImpl::new()),
            Arc::new(ModerationRepositoryImpl::new(
                pool.clone(),
                TypedCache::new(Arc::new(NoOpCacheService) as Arc<dyn CacheService>),
            )),
            Arc::new(ApprovesMeanwhile(pool.clone(), link.id)),
        );

        let result = usecase
            .update_link(
                link.id,
                me.id,
                UpdateLinkUsecaseInput {
                    url: Some(format!("@c_{}", ts::unique())),
                    ..Default::default()
                },
            )
            .await;

        assert!(matches!(result, Err(AppError::UnprocessableEntity(_))));
        let stored = repo.fetch(link.id).unwrap();
        assert_eq!(stored.url_key, link.url_key, "the unreviewed address");
        assert_eq!(stored.status, "live");

        // The mark and the refreshed count belong to the community, too.
        assert!(repo.set_verified(link.id, "telegram:other", true).is_err());
        assert!(
            !repo
                .store_members_count(link.id, "telegram:other", Some(5), stored.updated_at)
                .unwrap()
        );
        assert!(
            repo.set_verified(link.id, &link.url_key, true)
                .unwrap()
                .verified
        );
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_preview_needs_a_session_and_a_supported_link() {
        let pool = require_db!();
        let app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let preview = async |token: Option<&str>, url: &str| {
            call(
                &app,
                Method::POST,
                "/api/community-link/preview",
                token,
                Some(json!({ "url": url })),
            )
            .await
        };

        let (status, _) = preview(None, "@berlin_chat").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, _) = preview(Some(&me.token), "https://evil.example/x").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        let (status, body) = preview(Some(&me.token), "t.me/Berlin_Chat").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["platform"], "telegram");
        assert_eq!(body["url"], "https://t.me/Berlin_Chat");
        assert_eq!(body["handle"], "@Berlin_Chat");
        assert_eq!(body["kinds"], json!(["channel", "chat", "group"]));
        assert_eq!(body["name"], Value::Null);
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_moderation_reports_and_bookmarks() {
        let pool = require_db!();
        let app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let moderator = ts::user(&pool, "moderator");
        let corridor = corridor(&pool);
        let (status, created) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            Some(&me.token),
            Some(body(corridor, json!({ "submitter_is_owner": true }))),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{created}");
        let id = created["id"].as_str().unwrap().to_string();

        let queued = async || {
            let (status, queue) = call(
                &app,
                Method::GET,
                "/api/moderation/queue?kind=link",
                Some(&moderator.token),
                None,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{queue}");
            queue["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["targetId"] == id.as_str())
                .cloned()
        };
        let decide = async |action: &str, note: Option<&str>| {
            let (status, body) = call(
                &app,
                Method::POST,
                &format!("/api/moderation/{action}"),
                Some(&moderator.token),
                Some(json!({ "kind": "link", "target_id": id, "note": note })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        };
        let report = async || {
            let (status, body) = call(
                &app,
                Method::POST,
                "/api/report/create",
                Some(&me.token),
                Some(json!({ "target_kind": "link", "target_id": id, "reason": "Asks for money" })),
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{body}");
        };
        let published = async || {
            let (status, _) = call(
                &app,
                Method::GET,
                &format!("/api/community-link/fetch/{id}"),
                None,
                None,
            )
            .await;
            status == StatusCode::OK
        };

        let item = queued().await.expect("a new link is queued");
        assert_eq!(item["status"], "pending");
        assert!(item["url"].as_str().unwrap().starts_with("https://t.me/"));
        assert_eq!(item["lastEvent"]["flags"]["ownerClaimed"], true);

        decide("approve", None).await;
        assert!(published().await);
        assert!(queued().await.is_none());

        report().await;
        let item = queued()
            .await
            .expect("a reported link returns to the queue");
        assert_eq!(item["status"], "live");
        assert_eq!(item["openReports"], 1);
        assert!(published().await, "a report alone hides nothing");

        decide("approve", None).await;
        assert!(queued().await.is_none(), "approving dismisses the reports");

        report().await;
        decide("request-changes", Some("Describe the group")).await;
        assert!(!published().await, "a link needing changes is taken down");
        let item = queued().await.expect("pending again");
        assert_eq!(item["openReports"], 0);

        decide("reject", Some("Scam")).await;
        assert!(queued().await.is_none());
        assert!(!published().await);

        // Bookmarks and reports go with the link.
        let (status, saved) = call(
            &app,
            Method::POST,
            "/api/saved/create",
            Some(&me.token),
            Some(json!({ "kind": "link", "target_id": id })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{saved}");
        let (_, counts) = call(
            &app,
            Method::GET,
            "/api/saved/counts",
            Some(&me.token),
            None,
        )
        .await;
        assert_eq!(counts["link"], 1);
        report().await;
        let (status, _) = call(
            &app,
            Method::DELETE,
            &format!("/api/community-link/delete/{id}"),
            Some(&me.token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let (_, counts) = call(
            &app,
            Method::GET,
            "/api/saved/counts",
            Some(&me.token),
            None,
        )
        .await;
        assert_eq!(counts["link"], 0);
        let left: i64 = crate::data::schema::reports::table
            .filter(crate::data::schema::reports::target_id.eq(id.parse::<Uuid>().unwrap()))
            .count()
            .get_result(&mut pool.get().unwrap())
            .unwrap();
        assert_eq!(left, 0);
    }

    #[actix_web::test]
    #[serial(jwt_env)]
    async fn test_ownership_moderation_fields_and_duplicates() {
        let pool = require_db!();
        let app = test_app!(pool);
        let me = ts::user(&pool, "user");
        let stranger = ts::user(&pool, "user");
        let moderator = ts::user(&pool, "moderator");
        let corridor = corridor(&pool);
        let url = format!("https://t.me/c_{}", ts::unique());

        let request = body(corridor, json!({ "url": url }));
        let (status, _) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            None,
            Some(request.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let (status, created) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            Some(&me.token),
            Some(request.clone()),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{created}");
        let id = created["id"].as_str().unwrap().to_string();

        let (status, error) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            Some(&stranger.token),
            Some(request),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(error["constraint"], "community_links_url_corridor_key");
        let (status, _) = call(
            &app,
            Method::POST,
            "/api/community-link/create",
            Some(&me.token),
            Some(body(corridor, json!({ "topic": "astronomy" }))),
        )
        .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

        publish(&pool, &id);
        let update = format!("/api/community-link/update/{id}");
        let (status, _) = call(
            &app,
            Method::PUT,
            &update,
            Some(&stranger.token),
            Some(json!({ "name": "Taken over" })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, updated) = call(
            &app,
            Method::PUT,
            &update,
            Some(&me.token),
            Some(json!({ "name": "Renamed" })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{updated}");
        assert_eq!(updated["status"], "pending");

        let (status, mine) = call(
            &app,
            Method::GET,
            "/api/community-link/mine",
            Some(&me.token),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(mine["total"], 1);
        assert_eq!(mine["items"][0]["name"], "Renamed");

        let verify = format!("/api/community-link/verify/{id}");
        let (status, _) = call(
            &app,
            Method::PUT,
            &verify,
            Some(&me.token),
            Some(json!({ "verified": true })),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, verified) = call(
            &app,
            Method::PUT,
            &verify,
            Some(&moderator.token),
            Some(json!({ "verified": true })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(verified["verified"], true);

        let delete = format!("/api/community-link/delete/{id}");
        let (status, _) = call(&app, Method::DELETE, &delete, Some(&stranger.token), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        let (status, _) = call(&app, Method::DELETE, &delete, Some(&me.token), None).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = call(&app, Method::DELETE, &delete, Some(&me.token), None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}
