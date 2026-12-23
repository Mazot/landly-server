use super::entities::{ModerationAction, ModerationEvent, QueueItem, TargetKind};
use crate::app::features::community_link::entities::{CommunityLink, LinkStatus};
use crate::app::features::organisation::entities::{Organisation, OrganisationStatus};
use crate::app::features::person::entities::{Person, PersonStatus};
use crate::app::features::user::entities::{User, UserRole};
use crate::data::schema::{community_links, moderation_events, organisations, people, reports};
use crate::{
    error::AppError,
    utils::{
        cache::{CacheKeys, CacheService, TypedCache},
        db::DbPool,
    },
};
use diesel::prelude::*;
use std::sync::Arc;
use uuid::Uuid;

pub struct SubmittedEventInput {
    /// Organisation, person or community link.
    pub target_kind: TargetKind,
    /// ID of the submitted item.
    pub target_id: Uuid,
    /// Auto-check results stored in `moderation_events.flags`.
    pub flags: serde_json::Value,
}

pub trait ModerationRepository: Send + Sync + 'static {
    /// Records the auto-check `submitted` event at submission time.
    fn record_submitted(&self, input: SubmittedEventInput) -> Result<(), AppError>;

    fn fetch_queue(&self, kind: Option<TargetKind>) -> Result<Vec<QueueItem>, AppError>;

    /// Applies a moderator decision: flips target status, stores the note on
    /// the target, and appends an audit event — in one transaction.
    fn moderate(
        &self,
        kind: TargetKind,
        target_id: Uuid,
        action: ModerationAction,
        note: Option<String>,
        moderator_id: Uuid,
    ) -> Result<(), AppError>;

    /// Who submitted the organisation or link / recommended the person (None for
    /// seeded rows or when that account is gone). `NotFound` if the target
    /// does not exist.
    fn fetch_submitter(&self, kind: TargetKind, target_id: Uuid) -> Result<Option<Uuid>, AppError>;

    fn fetch_user_role(&self, user_id: Uuid) -> Result<UserRole, AppError>;
}

#[derive(Clone)]
pub struct ModerationRepositoryImpl {
    pool: DbPool,
    cache_service: TypedCache<Arc<dyn CacheService>>,
}

impl ModerationRepositoryImpl {
    pub fn new(pool: DbPool, cache_service: TypedCache<Arc<dyn CacheService>>) -> Self {
        Self {
            pool,
            cache_service,
        }
    }

    fn open_reports_count(
        conn: &mut PgConnection,
        kind: TargetKind,
        target_id: Uuid,
    ) -> Result<i64, AppError> {
        let count = reports::table
            .filter(reports::target_kind.eq(kind.as_str()))
            .filter(reports::target_id.eq(target_id))
            .filter(reports::status.eq("open"))
            .count()
            .get_result::<i64>(conn)?;

        Ok(count)
    }

    fn last_event(
        conn: &mut PgConnection,
        kind: TargetKind,
        target_id: Uuid,
    ) -> Result<Option<ModerationEvent>, AppError> {
        let event = moderation_events::table
            .filter(moderation_events::target_kind.eq(kind.as_str()))
            .filter(moderation_events::target_id.eq(target_id))
            .order(moderation_events::created_at.desc())
            .first::<ModerationEvent>(conn)
            .optional()?;

        Ok(event)
    }

    /// A decision on a community link also answers its open reports: keeping
    /// it dismisses them, anything else resolves them. Unlike an organisation,
    /// a link that needs changes leaves the catalogue until it is fixed.
    fn moderate_link(
        conn: &mut PgConnection,
        target_id: Uuid,
        action: ModerationAction,
        note: Option<&String>,
    ) -> Result<(), AppError> {
        let link = community_links::table
            .find(target_id)
            .first::<CommunityLink>(conn)?;
        let now = chrono::Utc::now().naive_utc();

        let (status, published_at, reports_status) = match action {
            ModerationAction::Approve => (
                LinkStatus::Live,
                link.published_at.or(Some(now)),
                "dismissed",
            ),
            ModerationAction::Reject => (LinkStatus::Rejected, link.published_at, "resolved"),
            ModerationAction::RequestChanges => {
                (LinkStatus::Pending, link.published_at, "resolved")
            }
        };

        diesel::update(community_links::table.find(target_id))
            .set((
                community_links::status.eq(status.as_str()),
                community_links::published_at.eq(published_at),
                community_links::moderation_note.eq(note),
                community_links::updated_at.eq(now),
            ))
            .execute(conn)?;
        diesel::update(
            reports::table
                .filter(reports::target_kind.eq(TargetKind::Link.as_str()))
                .filter(reports::target_id.eq(target_id))
                .filter(reports::status.eq("open")),
        )
        .set(reports::status.eq(reports_status))
        .execute(conn)?;

        Ok(())
    }

    fn insert_event(
        conn: &mut PgConnection,
        kind: TargetKind,
        target_id: Uuid,
        action: &str,
        note: Option<&String>,
        flags: Option<&serde_json::Value>,
        moderator_id: Option<Uuid>,
    ) -> Result<(), AppError> {
        diesel::insert_into(moderation_events::table)
            .values((
                moderation_events::target_kind.eq(kind.as_str()),
                moderation_events::target_id.eq(target_id),
                moderation_events::moderator_id.eq(moderator_id),
                moderation_events::action.eq(action),
                moderation_events::note.eq(note),
                moderation_events::flags.eq(flags),
            ))
            .execute(conn)?;

        Ok(())
    }
}

impl ModerationRepository for ModerationRepositoryImpl {
    fn record_submitted(&self, input: SubmittedEventInput) -> Result<(), AppError> {
        let conn = &mut self.pool.get()?;

        Self::insert_event(
            conn,
            input.target_kind,
            input.target_id,
            "submitted",
            None,
            Some(&input.flags),
            None,
        )
    }

    fn fetch_queue(&self, kind: Option<TargetKind>) -> Result<Vec<QueueItem>, AppError> {
        let conn = &mut self.pool.get()?;
        let mut items: Vec<QueueItem> = Vec::new();

        if kind.is_none() || kind == Some(TargetKind::Org) {
            let orgs = organisations::table
                .filter(organisations::status.eq(OrganisationStatus::Pending.as_str()))
                .order(organisations::created_at.asc())
                .load::<Organisation>(conn)?;

            for org in orgs {
                items.push(QueueItem {
                    kind: TargetKind::Org,
                    target_id: org.id,
                    name: org.name,
                    status: org.status,
                    city: org.city,
                    submitted_by: org.created_by,
                    created_at: org.created_at,
                    last_event: Self::last_event(conn, TargetKind::Org, org.id)?,
                    open_reports: Self::open_reports_count(conn, TargetKind::Org, org.id)?,
                    url: None,
                });
            }
        }

        if kind.is_none() || kind == Some(TargetKind::Person) {
            let persons = people::table
                .filter(people::status.eq(PersonStatus::Pending.as_str()))
                .order(people::created_at.asc())
                .load::<Person>(conn)?;

            for person in persons {
                items.push(QueueItem {
                    kind: TargetKind::Person,
                    target_id: person.id,
                    name: person.name,
                    status: person.status,
                    city: person.city,
                    submitted_by: person.recommended_by,
                    created_at: person.created_at,
                    last_event: Self::last_event(conn, TargetKind::Person, person.id)?,
                    open_reports: Self::open_reports_count(conn, TargetKind::Person, person.id)?,
                    url: None,
                });
            }
        }

        if kind.is_none() || kind == Some(TargetKind::Link) {
            // A published link stays in the catalogue while its reports wait
            // here; a rejected one is done with.
            let reported = reports::table
                .filter(reports::target_kind.eq(TargetKind::Link.as_str()))
                .filter(reports::status.eq("open"))
                .select(reports::target_id);
            let links = community_links::table
                .filter(
                    community_links::status.eq(LinkStatus::Pending.as_str()).or(
                        community_links::status
                            .eq(LinkStatus::Live.as_str())
                            .and(community_links::id.eq_any(reported)),
                    ),
                )
                .order(community_links::created_at.asc())
                .load::<CommunityLink>(conn)?;

            for link in links {
                items.push(QueueItem {
                    kind: TargetKind::Link,
                    target_id: link.id,
                    name: link.name,
                    status: link.status,
                    city: link.city,
                    submitted_by: link.created_by,
                    created_at: link.created_at,
                    last_event: Self::last_event(conn, TargetKind::Link, link.id)?,
                    open_reports: Self::open_reports_count(conn, TargetKind::Link, link.id)?,
                    url: Some(link.url),
                });
            }
        }

        items.sort_by_key(|item| item.created_at);

        Ok(items)
    }

    fn moderate(
        &self,
        kind: TargetKind,
        target_id: Uuid,
        action: ModerationAction,
        note: Option<String>,
        moderator_id: Uuid,
    ) -> Result<(), AppError> {
        let conn = &mut self.pool.get()?;

        conn.transaction::<(), AppError, _>(|conn| {
            match kind {
                TargetKind::Org => {
                    // Ensure the target exists before mutating.
                    let _ = organisations::table
                        .find(target_id)
                        .first::<Organisation>(conn)?;

                    let new_status = match action {
                        ModerationAction::Approve => Some(OrganisationStatus::Live),
                        ModerationAction::Reject => Some(OrganisationStatus::Rejected),
                        ModerationAction::RequestChanges => None, // stays pending
                    };

                    if let Some(status) = new_status {
                        diesel::update(organisations::table.find(target_id))
                            .set((
                                organisations::status.eq(status.as_str()),
                                organisations::moderation_note.eq(note.clone()),
                                organisations::updated_at.eq(chrono::Utc::now().naive_utc()),
                            ))
                            .execute(conn)?;
                    } else {
                        diesel::update(organisations::table.find(target_id))
                            .set((
                                organisations::moderation_note.eq(note.clone()),
                                organisations::updated_at.eq(chrono::Utc::now().naive_utc()),
                            ))
                            .execute(conn)?;
                    }
                }
                TargetKind::Person => {
                    let person = people::table.find(target_id).first::<Person>(conn)?;
                    let _ = person; // existence check

                    let new_status = match action {
                        ModerationAction::Approve => Some(PersonStatus::Awaiting),
                        ModerationAction::Reject => Some(PersonStatus::Declined),
                        ModerationAction::RequestChanges => None,
                    };

                    if let Some(status) = new_status {
                        diesel::update(people::table.find(target_id))
                            .set((
                                people::status.eq(status.as_str()),
                                people::moderation_note.eq(note.clone()),
                                people::updated_at.eq(chrono::Utc::now().naive_utc()),
                            ))
                            .execute(conn)?;
                    } else {
                        diesel::update(people::table.find(target_id))
                            .set((
                                people::moderation_note.eq(note.clone()),
                                people::updated_at.eq(chrono::Utc::now().naive_utc()),
                            ))
                            .execute(conn)?;
                    }
                }
                TargetKind::Link => {
                    Self::moderate_link(conn, target_id, action, note.as_ref())?;
                }
            }

            Self::insert_event(
                conn,
                kind,
                target_id,
                action.as_str(),
                note.as_ref(),
                None,
                Some(moderator_id),
            )?;

            Ok(())
        })?;

        // Approved orgs become visible in list/search immediately.
        let _ = self
            .cache_service
            .invalidate_pattern(&CacheKeys::organisation_pattern());
        let _ = self
            .cache_service
            .invalidate_pattern(&CacheKeys::person_pattern());
        let _ = self
            .cache_service
            .invalidate_pattern(&CacheKeys::community_link_pattern());

        Ok(())
    }

    fn fetch_submitter(&self, kind: TargetKind, target_id: Uuid) -> Result<Option<Uuid>, AppError> {
        let conn = &mut self.pool.get()?;

        let submitter = match kind {
            TargetKind::Org => organisations::table
                .find(target_id)
                .select(organisations::created_by)
                .first::<Option<Uuid>>(conn)?,
            TargetKind::Person => people::table
                .find(target_id)
                .select(people::recommended_by)
                .first::<Option<Uuid>>(conn)?,
            TargetKind::Link => community_links::table
                .find(target_id)
                .select(community_links::created_by)
                .first::<Option<Uuid>>(conn)?,
        };

        Ok(submitter)
    }

    fn fetch_user_role(&self, user_id: Uuid) -> Result<UserRole, AppError> {
        let conn = &mut self.pool.get()?;

        User::fetch_role(conn, user_id)
    }
}
