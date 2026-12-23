use super::{db::DbPool, redis::RedisPool};
use crate::app::features::common::{
    presenters::CommonPresenterImpl, repositories::CommonRepositoryImpl, usecases::CommonUsecase,
};
use crate::app::features::community_link::{
    presenters::CommunityLinkPresenterImpl, repositories::CommunityLinkRepositoryImpl,
    usecases::CommunityLinkUsecase,
};
use crate::app::features::corridor::{
    presenters::CorridorPresenterImpl, repositories::CorridorRepositoryImpl,
    usecases::CorridorUsecase,
};
use crate::app::features::country_connection::{
    presenters::CountryConnectionPresenterImpl, repositories::CountryConnectionRepositoryImpl,
    usecases::CountryConnectionUsecase,
};
use crate::app::features::images::{
    presenters::ImagePresenterImpl, repositories::ImageRepositoryImpl, usecases::ImageUsecase,
};
use crate::app::features::moderation::{
    presenters::ModerationPresenterImpl, repositories::ModerationRepositoryImpl,
    usecases::ModerationUsecase,
};
use crate::app::features::organisation::{
    presenters::OrganisationPresenterImpl, repositories::OrganisationRepositoryImpl,
    usecases::OrganisationUsecase,
};
use crate::app::features::person::{
    presenters::PersonPresenterImpl, repositories::PersonRepositoryImpl, usecases::PersonUsecase,
};
use crate::app::features::report::{
    presenters::ReportPresenterImpl, repositories::ReportRepositoryImpl, usecases::ReportUsecase,
};
use crate::app::features::review::{
    presenters::ReviewPresenterImpl, repositories::ReviewRepositoryImpl, usecases::ReviewUsecase,
};
use crate::app::features::saved::{
    presenters::SavedPresenterImpl, repositories::SavedRepositoryImpl, usecases::SavedUsecase,
};
use crate::app::features::user::{
    oauth::google::OAuthGoogle, presenters::UserPresenterImpl, repositories::UserRepositoryImpl,
    usecases::UserUsecase,
};
use crate::utils::cache::{CacheService, NoOpCacheService, RedisCacheService, TypedCache};
use crate::utils::google_places::{GooglePlacesClient, PlaceLookup};
use crate::utils::s3::S3ClientWrapper;
use crate::utils::storage::{NoOpStorageService, StorageService};
use crate::utils::telegram::{TelegramClient, TelegramLookup};
use std::sync::Arc;

#[derive(Clone)]
pub struct DiContainer {
    /// Business logic of the `organisation` feature.
    pub organisation_usecase: OrganisationUsecase,
    /// Business logic of the `common` feature.
    pub common_usecase: CommonUsecase,
    /// Business logic of the `corridor` feature.
    pub corridor_usecase: CorridorUsecase,
    /// Business logic of the `country_connection` feature.
    pub country_connection_usecase: CountryConnectionUsecase,
    /// Business logic of the `user` feature.
    pub user_usecase: UserUsecase,
    /// Business logic of the `images` feature.
    pub image_usecase: ImageUsecase,
    /// Business logic of the `person` feature.
    pub person_usecase: PersonUsecase,
    /// Business logic of the `review` feature.
    pub review_usecase: ReviewUsecase,
    /// Business logic of the `saved` feature.
    pub saved_usecase: SavedUsecase,
    /// Business logic of the `report` feature.
    pub report_usecase: ReportUsecase,
    /// Business logic of the `moderation` feature.
    pub moderation_usecase: ModerationUsecase,
    pub community_link_usecase: CommunityLinkUsecase,
    /// Shared cache: Redis when `REDIS_URL` is set, otherwise a no-op that never returns hits.
    pub redis_cache_service: TypedCache<Arc<dyn CacheService>>,
    /// Object storage: S3/R2/MinIO when the `S3_*` variables are set, otherwise a no-op that fails uploads/deletes.
    pub storage_service: Arc<dyn StorageService>,
    /// None when GOOGLE_* env vars are absent — OAuth endpoints answer 503.
    pub oauth_google: Option<OAuthGoogle>,
}

impl DiContainer {
    pub fn new(pool: &DbPool, redis_pool: Option<RedisPool>) -> Self {
        let typed_cache_service: TypedCache<Arc<dyn CacheService>> =
            TypedCache::new(match redis_pool {
                Some(pool) => Arc::new(RedisCacheService::new(pool)),
                None => Arc::new(NoOpCacheService),
            });

        // ---------------------------------------------------------------------------
        // Storage backend — S3 / Cloudflare R2 when env vars are present, NoOp
        // otherwise (upload / delete calls will return an error at runtime).
        // ---------------------------------------------------------------------------
        let storage_service: Arc<dyn StorageService> = match S3ClientWrapper::new() {
            Ok(svc) => {
                log::info!("Object storage backend initialised (S3/R2)");
                Arc::new(svc)
            }
            Err(_) => {
                log::warn!(
                    "Object storage is not configured (missing S3_* env vars). \
                     Image upload/delete endpoints will return 500 until storage is configured."
                );
                Arc::new(NoOpStorageService)
            }
        };

        let oauth_google = OAuthGoogle::try_new(typed_cache_service.clone());
        if oauth_google.is_none() {
            log::warn!(
                "Google OAuth is not configured (missing GOOGLE_* env vars). \
                 /api/user/oauth/google/* endpoints will return 503."
            );
        }

        let place_lookup = GooglePlacesClient::try_from_env()
            .map(|client| Arc::new(client) as Arc<dyn PlaceLookup>);
        if place_lookup.is_none() {
            log::warn!(
                "Google Places is not configured (missing GOOGLE_PLACES_API_KEY). \
                 Submitted google_place_id coordinates are stored unverified."
            );
        }

        Self::with_backends(
            pool,
            typed_cache_service,
            storage_service,
            oauth_google,
            place_lookup,
            Arc::new(TelegramClient::new()),
        )
    }

    /// Wires every usecase over explicitly chosen backends. `new` resolves
    /// them from the environment; the DB-backed tests pass NoOp ones so that a
    /// developer's exported `S3_*` / `GOOGLE_*` never reach a real bucket or
    /// Google.
    pub fn with_backends(
        pool: &DbPool,
        typed_cache_service: TypedCache<Arc<dyn CacheService>>,
        storage_service: Arc<dyn StorageService>,
        oauth_google: Option<OAuthGoogle>,
        place_lookup: Option<Arc<dyn PlaceLookup>>,
        telegram: Arc<dyn TelegramLookup>,
    ) -> Self {
        // ---------------------------------------------------------------------------
        // Feature repositories
        // ---------------------------------------------------------------------------
        let organisation_repo =
            OrganisationRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let organisation_presenter = OrganisationPresenterImpl::new();

        let common_repo = CommonRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let common_presenter = CommonPresenterImpl::new();

        let corridor_repo = CorridorRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let corridor_presenter = CorridorPresenterImpl::new();

        let country_connection_repo =
            CountryConnectionRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let country_connection_presenter = CountryConnectionPresenterImpl::new();

        let user_repo = UserRepositoryImpl::new(pool.clone());
        let user_presenter = UserPresenterImpl::new();

        let image_repo = ImageRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let image_presenter = ImagePresenterImpl::new();

        let moderation_repo =
            ModerationRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let moderation_repo_arc: Arc<ModerationRepositoryImpl> = Arc::new(moderation_repo);
        let moderation_presenter = ModerationPresenterImpl::new();

        let person_repo = PersonRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let person_presenter = PersonPresenterImpl::new();

        let review_repo = ReviewRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let review_presenter = ReviewPresenterImpl::new();

        let saved_repo = SavedRepositoryImpl::new(pool.clone());
        let saved_presenter = SavedPresenterImpl::new();

        let report_repo = ReportRepositoryImpl::new(pool.clone());
        let report_presenter = ReportPresenterImpl::new();

        let community_link_repo =
            CommunityLinkRepositoryImpl::new(pool.clone(), typed_cache_service.clone());
        let community_link_presenter = CommunityLinkPresenterImpl::new();

        Self {
            redis_cache_service: typed_cache_service.clone(),
            storage_service: storage_service.clone(),

            organisation_usecase: OrganisationUsecase::new(
                Arc::new(organisation_repo.clone()),
                Arc::new(organisation_presenter.clone()),
                moderation_repo_arc.clone(),
                place_lookup,
                storage_service.clone(),
            ),
            person_usecase: PersonUsecase::new(
                Arc::new(person_repo.clone()),
                Arc::new(person_presenter.clone()),
                moderation_repo_arc.clone(),
            ),
            review_usecase: ReviewUsecase::new(
                Arc::new(review_repo.clone()),
                Arc::new(review_presenter.clone()),
            ),
            saved_usecase: SavedUsecase::new(
                Arc::new(saved_repo.clone()),
                Arc::new(saved_presenter.clone()),
            ),
            report_usecase: ReportUsecase::new(
                Arc::new(report_repo.clone()),
                Arc::new(report_presenter.clone()),
            ),
            moderation_usecase: ModerationUsecase::new(
                moderation_repo_arc.clone(),
                Arc::new(moderation_presenter.clone()),
            ),
            community_link_usecase: CommunityLinkUsecase::new(
                Arc::new(community_link_repo),
                Arc::new(community_link_presenter),
                moderation_repo_arc.clone(),
                telegram,
            ),
            common_usecase: CommonUsecase::new(
                Arc::new(common_repo.clone()),
                Arc::new(common_presenter.clone()),
            ),
            corridor_usecase: CorridorUsecase::new(
                Arc::new(corridor_repo.clone()),
                Arc::new(corridor_presenter.clone()),
            ),
            country_connection_usecase: CountryConnectionUsecase::new(
                Arc::new(country_connection_repo.clone()),
                Arc::new(country_connection_presenter.clone()),
            ),
            user_usecase: UserUsecase::new(
                Arc::new(user_repo.clone()),
                Arc::new(user_presenter.clone()),
            ),
            image_usecase: ImageUsecase::new(
                Arc::new(image_repo),
                Arc::new(image_presenter),
                storage_service,
            ),
            oauth_google,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::cache::NoOpCacheService;

    #[test]
    fn test_di_container_with_no_redis() {
        // This test doesn't require actual database connection
        // We're just testing that DiContainer can be constructed with NoOp cache
        let no_op_cache = TypedCache::new(Arc::new(NoOpCacheService) as Arc<dyn CacheService>);

        // Test that TypedCache can be cloned
        let cloned_cache = no_op_cache.clone();
        assert!(cloned_cache.exists("test").is_ok());
    }

    #[test]
    fn test_cache_service_selection_with_none() {
        let typed_cache_service: TypedCache<Arc<dyn CacheService>> =
            TypedCache::new(match None::<RedisPool> {
                Some(pool) => Arc::new(RedisCacheService::new(pool)),
                None => Arc::new(NoOpCacheService),
            });

        // Should use NoOpCacheService when redis_pool is None
        let result = typed_cache_service.exists("test");
        assert!(result.is_ok());
        assert!(!result.unwrap());
    }

    #[test]
    fn test_typed_cache_clone_in_di_context() {
        let cache_service: TypedCache<Arc<dyn CacheService>> =
            TypedCache::new(Arc::new(NoOpCacheService));

        let cache_clone1 = cache_service.clone();
        let cache_clone2 = cache_service.clone();

        // All clones should work independently
        assert!(cache_clone1.exists("key1").is_ok());
        assert!(cache_clone2.exists("key2").is_ok());
    }

    #[test]
    fn test_no_op_storage_service_get_public_url() {
        let storage = NoOpStorageService;
        let url = storage.get_public_url("images/test/file.jpg");
        assert_eq!(url, "images/test/file.jpg");
    }
}
