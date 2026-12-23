use super::entities::{
    CityCount, CommunityLink, LinkFacets, LinkFilters, LinkPlatform, LinkSort, LinkStatus,
    LinkTopic, NewCommunityLink, TopicCount, UpdateCommunityLink,
};
use crate::app::features::moderation::entities::TargetKind;
use crate::app::features::saved::entities::SavedKind;
use crate::app::features::user::entities::{User, UserRole};
use crate::data::schema::{community_links, link_topics, reports, saved_items};
use crate::{
    error::AppError,
    utils::{
        cache::{CacheKeys, CacheService, TypedCache},
        db::DbPool,
    },
};
use chrono::NaiveDateTime;
use diesel::dsl::count_star;
use diesel::prelude::*;
use std::{
    collections::HashMap,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
    sync::Arc,
    time::Duration,
};
use uuid::Uuid;

const CACHE_TTL: Duration = Duration::from_secs(5 * 60);

pub trait CommunityLinkRepository: Send + Sync + 'static {
    /// Published links only.
    fn list(&self, filters: LinkFilters) -> Result<Vec<CommunityLink>, AppError>;

    fn facets(&self, from_country_id: Uuid, to_country_id: Uuid) -> Result<LinkFacets, AppError>;

    /// Any status; `NotFound` when there is no such link.
    fn fetch(&self, id: Uuid) -> Result<CommunityLink, AppError>;

    fn list_created_by(
        &self,
        user_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<CommunityLink>, AppError>;

    fn create(&self, record: NewCommunityLink) -> Result<CommunityLink, AppError>;

    fn update(&self, id: Uuid, changes: UpdateCommunityLink) -> Result<CommunityLink, AppError>;

    /// Also removes the bookmarks and reports that point at the link.
    fn delete(&self, id: Uuid) -> Result<(), AppError>;

    fn count_live_created_by(&self, user_id: Uuid) -> Result<i64, AppError>;

    /// Whether another corridor already publishes this community.
    fn is_listed_elsewhere(&self, url_key: &str, id: Uuid) -> Result<bool, AppError>;

    fn count_pending_created_by(&self, user_id: Uuid) -> Result<i64, AppError>;

    fn count_created_since(&self, user_id: Uuid, since: NaiveDateTime) -> Result<i64, AppError>;

    /// Published Telegram links whose page was last read before `read_before`
    /// (or never), the longest unread first.
    fn list_telegram_due(&self, read_before: NaiveDateTime)
    -> Result<Vec<CommunityLink>, AppError>;

    /// What the platform's page said at `read_at`. Not an edit: status and
    /// `updated_at` stay as they are.
    fn store_members_count(
        &self,
        id: Uuid,
        members_count: Option<i64>,
        read_at: NaiveDateTime,
    ) -> Result<(), AppError>;

    /// Files a report with no reporter, so moderators see the link; once per
    /// link and `reason`, whatever became of the earlier one.
    fn report_once(&self, id: Uuid, reason: &str) -> Result<(), AppError>;

    fn fetch_user_role(&self, user_id: Uuid) -> Result<UserRole, AppError>;
}

#[derive(Clone)]
pub struct CommunityLinkRepositoryImpl {
    pool: DbPool,
    cache_service: TypedCache<Arc<dyn CacheService>>,
}

impl CommunityLinkRepositoryImpl {
    pub fn new(pool: DbPool, cache_service: TypedCache<Arc<dyn CacheService>>) -> Self {
        Self {
            pool,
            cache_service,
        }
    }

    fn invalidate(&self) {
        let _ = self
            .cache_service
            .invalidate_pattern(&CacheKeys::community_link_pattern());
    }
}

/// `text` taken literally inside a `LIKE` pattern.
fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// Case variants of one city are one city, spelled as most links spell it.
fn merge_cities(mut counts: Vec<(String, i64)>) -> Vec<CityCount> {
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut merged: Vec<CityCount> = Vec::new();
    let mut positions: HashMap<String, usize> = HashMap::new();
    for (city, count) in counts {
        match positions.get(&city.to_lowercase()) {
            Some(&at) => merged[at].count += count,
            None => {
                positions.insert(city.to_lowercase(), merged.len());
                merged.push(CityCount { city, count });
            }
        }
    }
    merged.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.city.cmp(&b.city)));
    merged
}

impl CommunityLinkRepository for CommunityLinkRepositoryImpl {
    fn list(&self, filters: LinkFilters) -> Result<Vec<CommunityLink>, AppError> {
        let mut hasher = DefaultHasher::new();
        filters.hash(&mut hasher);
        let cache_key = CacheKeys::community_links_list(&format!("{:x}", hasher.finish()));

        if let Some(cached) = self.cache_service.get::<Vec<CommunityLink>>(&cache_key)? {
            return Ok(cached);
        }

        let conn = &mut self.pool.get()?;
        let mut query = community_links::table
            .filter(community_links::status.eq(LinkStatus::Live.as_str()))
            .filter(community_links::from_country_id.eq(filters.from_country_id))
            .filter(community_links::to_country_id.eq(filters.to_country_id))
            .into_boxed();

        if let Some(q) = &filters.q {
            let pattern = format!("%{}%", like_escape(q));
            query = query.filter(
                community_links::name
                    .ilike(pattern.clone())
                    .nullable()
                    .or(community_links::description.ilike(pattern.clone()))
                    .or(community_links::handle.ilike(pattern)),
            );
        }
        if let Some(topic) = &filters.topic {
            query = query.filter(community_links::topic.eq(topic.clone()));
        }
        if let Some(city) = &filters.city {
            query = query.filter(
                community_links::city
                    .ilike(like_escape(city))
                    .or(community_links::city.is_null()),
            );
        }
        if !filters.platforms.is_empty() {
            let platforms: Vec<&str> = filters.platforms.iter().map(|p| p.as_str()).collect();
            query = query.filter(community_links::platform.eq_any(platforms));
        }
        if !filters.kinds.is_empty() {
            let kinds: Vec<&str> = filters.kinds.iter().map(|k| k.as_str()).collect();
            query = query.filter(community_links::kind.eq_any(kinds));
        }

        query = match filters.sort {
            LinkSort::Recommended => query
                .order_by(community_links::verified.desc())
                .then_order_by(community_links::members_count.desc().nulls_last())
                .then_order_by(community_links::published_at.desc().nulls_last()),
            LinkSort::Newest => query.order_by(community_links::published_at.desc().nulls_last()),
        };

        let links = query
            .then_order_by(community_links::id.asc())
            .limit(filters.limit)
            .offset(filters.offset)
            .load::<CommunityLink>(conn)?;

        let _ = self
            .cache_service
            .set::<Vec<CommunityLink>>(&cache_key, &links, Some(CACHE_TTL));

        Ok(links)
    }

    fn facets(&self, from_country_id: Uuid, to_country_id: Uuid) -> Result<LinkFacets, AppError> {
        let cache_key = CacheKeys::community_link_facets(&from_country_id, &to_country_id);

        if let Some(cached) = self.cache_service.get::<LinkFacets>(&cache_key)? {
            return Ok(cached);
        }

        let conn = &mut self.pool.get()?;
        let published = || {
            community_links::table
                .filter(community_links::status.eq(LinkStatus::Live.as_str()))
                .filter(community_links::from_country_id.eq(from_country_id))
                .filter(community_links::to_country_id.eq(to_country_id))
        };

        let by_topic: HashMap<String, i64> = published()
            .group_by(community_links::topic)
            .select((community_links::topic, count_star()))
            .load::<(String, i64)>(conn)?
            .into_iter()
            .collect();
        let topics = link_topics::table
            .order(link_topics::sort_order.asc())
            .load::<LinkTopic>(conn)?
            .into_iter()
            .map(|topic| TopicCount {
                count: by_topic.get(&topic.slug).copied().unwrap_or(0),
                slug: topic.slug,
                title: topic.title,
            })
            .collect();
        let cities = published()
            .filter(community_links::city.is_not_null())
            .group_by(community_links::city)
            .select((community_links::city, count_star()))
            .load::<(Option<String>, i64)>(conn)?
            .into_iter()
            .filter_map(|(city, count)| Some((city?, count)))
            .collect();

        let facets = LinkFacets {
            total: by_topic.values().sum(),
            topics,
            cities: merge_cities(cities),
        };

        let _ = self
            .cache_service
            .set::<LinkFacets>(&cache_key, &facets, Some(CACHE_TTL));

        Ok(facets)
    }

    fn fetch(&self, id: Uuid) -> Result<CommunityLink, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .find(id)
            .first::<CommunityLink>(conn)?)
    }

    fn list_created_by(
        &self,
        user_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<CommunityLink>, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .filter(community_links::created_by.eq(user_id))
            .order((
                community_links::created_at.desc(),
                community_links::id.asc(),
            ))
            .limit(limit)
            .offset(offset)
            .load::<CommunityLink>(conn)?)
    }

    fn create(&self, record: NewCommunityLink) -> Result<CommunityLink, AppError> {
        let conn = &mut self.pool.get()?;
        let link = diesel::insert_into(community_links::table)
            .values(&record)
            .get_result::<CommunityLink>(conn)?;
        self.invalidate();

        Ok(link)
    }

    fn update(&self, id: Uuid, changes: UpdateCommunityLink) -> Result<CommunityLink, AppError> {
        let conn = &mut self.pool.get()?;
        let link = diesel::update(community_links::table.find(id))
            .set(&changes)
            .get_result::<CommunityLink>(conn)?;
        self.invalidate();

        Ok(link)
    }

    fn delete(&self, id: Uuid) -> Result<(), AppError> {
        let conn = &mut self.pool.get()?;
        conn.transaction::<(), AppError, _>(|conn| {
            diesel::delete(community_links::table.find(id)).execute(conn)?;
            // Polymorphic rows have no FK to cascade from.
            diesel::delete(
                saved_items::table
                    .filter(saved_items::kind.eq(SavedKind::Link.as_str()))
                    .filter(saved_items::target_id.eq(id)),
            )
            .execute(conn)?;
            diesel::delete(
                reports::table
                    .filter(reports::target_kind.eq(TargetKind::Link.as_str()))
                    .filter(reports::target_id.eq(id)),
            )
            .execute(conn)?;
            Ok(())
        })?;
        self.invalidate();

        Ok(())
    }

    fn count_live_created_by(&self, user_id: Uuid) -> Result<i64, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .filter(community_links::created_by.eq(user_id))
            .filter(community_links::status.eq(LinkStatus::Live.as_str()))
            .count()
            .get_result(conn)?)
    }

    fn is_listed_elsewhere(&self, url_key: &str, id: Uuid) -> Result<bool, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(diesel::select(diesel::dsl::exists(
            community_links::table
                .filter(community_links::url_key.eq(url_key))
                .filter(community_links::id.ne(id))
                .filter(community_links::status.eq(LinkStatus::Live.as_str())),
        ))
        .get_result(conn)?)
    }

    fn count_pending_created_by(&self, user_id: Uuid) -> Result<i64, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .filter(community_links::created_by.eq(user_id))
            .filter(community_links::status.eq(LinkStatus::Pending.as_str()))
            .count()
            .get_result(conn)?)
    }

    fn count_created_since(&self, user_id: Uuid, since: NaiveDateTime) -> Result<i64, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .filter(community_links::created_by.eq(user_id))
            .filter(community_links::created_at.ge(since))
            .count()
            .get_result(conn)?)
    }

    fn list_telegram_due(
        &self,
        read_before: NaiveDateTime,
    ) -> Result<Vec<CommunityLink>, AppError> {
        let conn = &mut self.pool.get()?;

        Ok(community_links::table
            .filter(community_links::status.eq(LinkStatus::Live.as_str()))
            .filter(community_links::platform.eq(LinkPlatform::Telegram.as_str()))
            .filter(
                community_links::metadata_refreshed_at
                    .is_null()
                    .or(community_links::metadata_refreshed_at.lt(read_before)),
            )
            .order((
                community_links::metadata_refreshed_at.asc().nulls_first(),
                community_links::id.asc(),
            ))
            .load::<CommunityLink>(conn)?)
    }

    fn store_members_count(
        &self,
        id: Uuid,
        members_count: Option<i64>,
        read_at: NaiveDateTime,
    ) -> Result<(), AppError> {
        let conn = &mut self.pool.get()?;
        diesel::update(community_links::table.find(id))
            .set((
                community_links::members_count.eq(members_count),
                community_links::metadata_refreshed_at.eq(read_at),
            ))
            .execute(conn)?;
        self.invalidate();

        Ok(())
    }

    fn report_once(&self, id: Uuid, reason: &str) -> Result<(), AppError> {
        let conn = &mut self.pool.get()?;
        let filed: bool = diesel::select(diesel::dsl::exists(
            reports::table
                .filter(reports::target_kind.eq(TargetKind::Link.as_str()))
                .filter(reports::target_id.eq(id))
                .filter(reports::reporter_id.is_null())
                .filter(reports::reason.eq(reason)),
        ))
        .get_result(conn)?;
        if !filed {
            diesel::insert_into(reports::table)
                .values((
                    reports::target_kind.eq(TargetKind::Link.as_str()),
                    reports::target_id.eq(id),
                    reports::reason.eq(reason),
                ))
                .execute(conn)?;
        }

        Ok(())
    }

    fn fetch_user_role(&self, user_id: Uuid) -> Result<UserRole, AppError> {
        let conn = &mut self.pool.get()?;

        User::fetch_role(conn, user_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_like_escape_keeps_wildcards_literal() {
        assert_eq!(like_escape(r"50%_a\b"), r"50\%\_a\\b");
        assert_eq!(like_escape("Berlin"), "Berlin");
    }

    #[test]
    fn test_merge_cities_joins_case_variants_and_sorts_by_count() {
        let merged = merge_cities(vec![
            ("Hamburg".to_string(), 2),
            ("berlin".to_string(), 1),
            ("Berlin".to_string(), 3),
        ]);

        assert_eq!(
            merged,
            vec![
                CityCount {
                    city: "Berlin".to_string(),
                    count: 4
                },
                CityCount {
                    city: "Hamburg".to_string(),
                    count: 2
                },
            ]
        );
    }
}
