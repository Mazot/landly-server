use super::{
    entities::{
        CommunityLink, LinkFilters, LinkKind, LinkPlatform, LinkPreview, LinkSort, LinkStatus,
        NewCommunityLink, SubmissionQuota, UpdateCommunityLink,
    },
    presenters::CommunityLinkPresenter,
    repositories::CommunityLinkRepository,
    urls::{ParsedLink, parse_link},
};
use crate::app::features::moderation::entities::TargetKind;
use crate::app::features::moderation::repositories::{ModerationRepository, SubmittedEventInput};
use crate::error::AppError;
use crate::utils::telegram::{
    TelegramCommunity, TelegramCommunityKind, TelegramLookup, TelegramPage,
};
use crate::utils::validation::{self as v, limits};
use actix_web::HttpResponse;
use chrono::NaiveDateTime;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use uuid::Uuid;

/// What a user who is not a moderator may have waiting and submit in a day.
const QUOTA: SubmissionQuota = SubmissionQuota {
    max_pending: 10,
    max_per_day: 20,
};
/// Failed reads in a row after which a refresh pass gives up: t.me is down or
/// refusing.
const MAX_FAILURES_IN_A_ROW: usize = 5;
/// The reason of the report a refresh files for a link that no longer works.
const GONE_REASON: &str = "Automatic check: Telegram no longer shows a community at this address";
/// Published links from which a submitter counts as trusted.
const TRUSTED_LIVE_LINKS: i64 = 3;

#[derive(Clone)]
pub struct CommunityLinkUsecase {
    link_repo: Arc<dyn CommunityLinkRepository>,
    link_presenter: Arc<dyn CommunityLinkPresenter>,
    moderation_repo: Arc<dyn ModerationRepository>,
    telegram: Arc<dyn TelegramLookup>,
}

pub struct ListLinksUsecaseInput {
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    pub q: Option<String>,
    pub topic: Option<String>,
    pub city: Option<String>,
    pub platforms: Vec<String>,
    pub kinds: Vec<String>,
    pub sort: Option<String>,
    pub limit: i64,
    pub offset: i64,
}

pub struct CreateLinkUsecaseInput {
    /// From the JWT.
    pub caller_user_id: Uuid,
    pub from_country_id: Uuid,
    pub to_country_id: Uuid,
    pub url: String,
    pub kind: String,
    pub name: String,
    pub description: Option<String>,
    pub topic: String,
    pub city: Option<String>,
    pub languages: Vec<String>,
    pub submitter_is_owner: bool,
}

/// Absent fields stay as they are; blank `description` / `city` clear them.
#[derive(Default)]
pub struct UpdateLinkUsecaseInput {
    pub url: Option<String>,
    pub kind: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub topic: Option<String>,
    pub city: Option<String>,
    pub languages: Option<Vec<String>>,
}

/// What one refresh pass did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RefreshSummary {
    /// Counts read again.
    pub read: usize,
    /// Links Telegram no longer shows as a community.
    pub gone: usize,
    /// Pages that told nothing or could not be fetched.
    pub unread: usize,
}

enum ManagedBy {
    Moderator,
    Creator,
}

fn unprocessable(message: impl Into<String>) -> AppError {
    AppError::UnprocessableEntity(json!({ "error": message.into() }))
}

/// Trimmed; `None` when nothing is left.
fn non_blank(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn required_name(value: &str) -> Result<String, AppError> {
    v::required_max_chars("name", value, limits::LINK_NAME)?;
    non_blank(Some(value)).ok_or_else(|| unprocessable("name is required"))
}

/// The first `max` characters.
fn cut(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// The kinds the link can be. What the platform says wins over what the URL
/// suggests: a few bots (`@BotFather`) do not end in "bot".
fn possible_kinds(link: &ParsedLink, community: Option<&TelegramCommunity>) -> Vec<LinkKind> {
    let kinds: &[LinkKind] = match community.map(|c| c.kind) {
        Some(TelegramCommunityKind::Channel) => &[LinkKind::Channel],
        Some(TelegramCommunityKind::Group) => &[LinkKind::Chat, LinkKind::Group],
        Some(TelegramCommunityKind::Bot) => &[LinkKind::Bot],
        None => link.kinds,
    };
    kinds.to_vec()
}

fn ensure_kind_matches(
    link: &ParsedLink,
    community: Option<&TelegramCommunity>,
    kind: LinkKind,
) -> Result<(), AppError> {
    let kinds = possible_kinds(link, community);
    if kinds.contains(&kind) {
        return Ok(());
    }
    let allowed: Vec<&str> = kinds.iter().map(|k| k.as_str()).collect();
    Err(unprocessable(format!(
        "kind of this link must be one of: {}",
        allowed.join(", ")
    )))
}

fn validate_texts(
    url: Option<&str>,
    description: Option<&str>,
    city: Option<&str>,
    languages: Option<&[String]>,
) -> Result<(), AppError> {
    v::max_chars("url", url, limits::URL)?;
    v::max_chars("description", description, limits::LINK_DESCRIPTION)?;
    v::max_chars("city", city, limits::CITY)?;
    v::tag_list("languages", languages, limits::TAGS_PER_LIST, limits::TAG)
}

impl CommunityLinkUsecase {
    pub fn new(
        link_repo: Arc<dyn CommunityLinkRepository>,
        link_presenter: Arc<dyn CommunityLinkPresenter>,
        moderation_repo: Arc<dyn ModerationRepository>,
        telegram: Arc<dyn TelegramLookup>,
    ) -> Self {
        Self {
            link_repo,
            link_presenter,
            moderation_repo,
            telegram,
        }
    }

    /// What Telegram shows for the link: `None` for other platforms, for a page
    /// without details and while t.me cannot be reached (the submitter then
    /// types them). A person's account and a missing username are refused.
    async fn look_up(&self, link: &ParsedLink) -> Result<Option<TelegramCommunity>, AppError> {
        if link.platform != LinkPlatform::Telegram {
            return Ok(None);
        }
        match self.telegram.lookup(&link.url).await {
            Ok(TelegramPage::Community(community)) => Ok(Some(community)),
            Ok(TelegramPage::NotFound) => Err(unprocessable("Telegram has no such username")),
            Ok(TelegramPage::PersonalAccount) => Err(unprocessable(
                "This is a personal account, not a chat, channel, group or bot",
            )),
            Ok(TelegramPage::Unknown) | Err(_) => Ok(None),
        }
    }

    /// Reads the Telegram pages of published links last read before
    /// `read_before` and stores the member counts, `pause` apart. Only the
    /// count changes: name and kind stay as the moderator approved them. A link
    /// that now leads nowhere, or to a person, loses its count and is reported
    /// to the moderators; it stays published until they decide.
    pub async fn refresh_member_counts(
        &self,
        read_before: NaiveDateTime,
        pause: Duration,
    ) -> Result<RefreshSummary, AppError> {
        let mut summary = RefreshSummary::default();
        let mut failures_in_a_row = 0;

        for (index, link) in self
            .link_repo
            .list_telegram_due(read_before)?
            .into_iter()
            .enumerate()
        {
            if index > 0 {
                actix_web::rt::time::sleep(pause).await;
            }
            let page = match self.telegram.lookup(&link.url).await {
                Ok(page) => page,
                Err(_) => {
                    summary.unread += 1;
                    failures_in_a_row += 1;
                    if failures_in_a_row >= MAX_FAILURES_IN_A_ROW {
                        log::warn!("community link refresh: t.me keeps failing, giving up");
                        break;
                    }
                    continue;
                }
            };
            failures_in_a_row = 0;

            let now = chrono::Utc::now().naive_utc();
            match page {
                TelegramPage::Community(community) => {
                    self.link_repo.store_members_count(
                        link.id,
                        &link.url_key,
                        community.members,
                        now,
                    )?;
                    summary.read += 1;
                }
                TelegramPage::NotFound | TelegramPage::PersonalAccount => {
                    // Not reported if its address was changed while being read.
                    if self
                        .link_repo
                        .store_members_count(link.id, &link.url_key, None, now)?
                    {
                        self.link_repo.report_once(link.id, GONE_REASON)?;
                    }
                    summary.gone += 1;
                }
                TelegramPage::Unknown => summary.unread += 1,
            }
        }

        Ok(summary)
    }

    pub async fn preview_link(&self, url: String) -> Result<HttpResponse, AppError> {
        v::required_max_chars("url", &url, limits::URL)?;
        let parsed = parse_link(&url)?;
        let community = self.look_up(&parsed).await?;
        let kinds = possible_kinds(&parsed, community.as_ref());

        Ok(self.link_presenter.to_preview_json(LinkPreview {
            platform: parsed.platform,
            url: parsed.url,
            handle: parsed.handle,
            kinds,
            // Cut to what the form will accept.
            name: community.as_ref().map(|c| cut(&c.name, limits::LINK_NAME)),
            description: community
                .as_ref()
                .and_then(|c| c.description.as_deref())
                .map(|d| cut(d, limits::LINK_DESCRIPTION)),
            members_count: community.and_then(|c| c.members),
        }))
    }

    /// The `submitted` event the moderation queue reads its hints from
    /// (best-effort: a failed write must not fail the submission).
    fn record_submitted(&self, link_id: Uuid, flags: serde_json::Value) {
        if let Err(e) = self.moderation_repo.record_submitted(SubmittedEventInput {
            target_kind: TargetKind::Link,
            target_id: link_id,
            flags,
        }) {
            log::error!("no moderation event for community link {link_id}: {e:?}");
        }
    }

    pub fn list_links(&self, input: ListLinksUsecaseInput) -> Result<HttpResponse, AppError> {
        v::max_chars("q", input.q.as_deref(), limits::FILTER)?;
        v::max_chars("topic", input.topic.as_deref(), limits::FILTER)?;
        v::max_chars("city", input.city.as_deref(), limits::FILTER)?;
        v::max_items(
            "platforms",
            Some(&input.platforms),
            limits::FILTER_LIST_ITEMS,
        )?;
        v::max_items("kinds", Some(&input.kinds), limits::FILTER_LIST_ITEMS)?;

        let platforms = input
            .platforms
            .iter()
            .map(|p| LinkPlatform::try_from(p.as_str()))
            .collect::<Result<Vec<_>, _>>()?;
        let kinds = input
            .kinds
            .iter()
            .map(|k| LinkKind::try_from(k.as_str()))
            .collect::<Result<Vec<_>, _>>()?;
        let sort = input
            .sort
            .as_deref()
            .map(LinkSort::try_from)
            .transpose()?
            .unwrap_or_default();

        let links = self.link_repo.list(LinkFilters {
            from_country_id: input.from_country_id,
            to_country_id: input.to_country_id,
            q: non_blank(input.q.as_deref()),
            topic: non_blank(input.topic.as_deref()),
            city: non_blank(input.city.as_deref()),
            platforms,
            kinds,
            sort,
            limit: input.limit,
            offset: input.offset,
        })?;

        Ok(self.link_presenter.to_multi_json(links))
    }

    pub fn fetch_facets(
        &self,
        from_country_id: Uuid,
        to_country_id: Uuid,
    ) -> Result<HttpResponse, AppError> {
        let facets = self.link_repo.facets(from_country_id, to_country_id)?;

        Ok(self.link_presenter.to_facets_json(facets))
    }

    /// Published links only; anything else is "not found" to the public.
    pub fn fetch_link(&self, id: Uuid) -> Result<HttpResponse, AppError> {
        let link = self.link_repo.fetch(id)?;
        if link.status != LinkStatus::Live.as_str() {
            return Err(AppError::NotFound(json!({ "error": "Link not found" })));
        }

        Ok(self.link_presenter.to_single_json(link))
    }

    pub fn fetch_my_links(
        &self,
        caller_user_id: Uuid,
        limit: i64,
        offset: i64,
    ) -> Result<HttpResponse, AppError> {
        let links = self
            .link_repo
            .list_created_by(caller_user_id, limit, offset)?;

        Ok(self.link_presenter.to_own_multi_json(links))
    }

    /// The quota that applies to `user_id` (none for moderators), after an
    /// early check that saves the outgoing request of a submission that cannot
    /// fit. The binding check is the one `create` makes.
    fn ensure_submission_quota(&self, user_id: Uuid) -> Result<Option<SubmissionQuota>, AppError> {
        if self.link_repo.fetch_user_role(user_id)?.is_moderator() {
            return Ok(None);
        }

        let since = chrono::Utc::now().naive_utc() - chrono::Duration::hours(24);
        QUOTA.check(
            self.link_repo.count_pending_created_by(user_id)?,
            self.link_repo.count_created_since(user_id, since)?,
        )?;

        Ok(Some(QUOTA))
    }

    /// A new link waits for moderation before anyone else sees it.
    pub async fn create_link(
        &self,
        input: CreateLinkUsecaseInput,
    ) -> Result<HttpResponse, AppError> {
        validate_texts(
            Some(&input.url),
            input.description.as_deref(),
            input.city.as_deref(),
            Some(&input.languages),
        )?;
        let name = required_name(&input.name)?;
        v::max_chars("topic", Some(&input.topic), limits::FILTER)?;
        if input.from_country_id == input.to_country_id {
            return Err(unprocessable(
                "from_country_id and to_country_id must differ",
            ));
        }
        let kind = LinkKind::try_from(input.kind.as_str())?;
        let parsed = parse_link(&input.url)?;
        let quota = self.ensure_submission_quota(input.caller_user_id)?;
        let parsed_is_number = parsed.url_key.starts_with("whatsapp:+");
        // After the quota, so it also bounds the outgoing requests.
        let community = self.look_up(&parsed).await?;
        ensure_kind_matches(&parsed, community.as_ref(), kind)?;
        let members_count = community.as_ref().and_then(|c| c.members);

        let live_links = self
            .link_repo
            .count_live_created_by(input.caller_user_id)
            .unwrap_or(0);
        let flags = json!({
            "ownerClaimed": input.submitter_is_owner,
            // A wa.me bot publishes a phone number: check it is not a person's.
            "phoneNumber": parsed_is_number,
            "listedElsewhere": self
                .link_repo
                .is_listed_elsewhere(&parsed.url_key)
                .unwrap_or(false),
            "creatorLiveLinks": live_links,
            "trustedVolunteer": live_links >= TRUSTED_LIVE_LINKS,
        });

        let link = self.link_repo.create(
            NewCommunityLink {
                from_country_id: input.from_country_id,
                to_country_id: input.to_country_id,
                platform: parsed.platform.as_str().to_string(),
                kind: kind.as_str().to_string(),
                url: parsed.url,
                url_key: parsed.url_key,
                handle: parsed.handle,
                name,
                description: non_blank(input.description.as_deref()),
                topic: input.topic,
                city: non_blank(input.city.as_deref()),
                languages: input.languages,
                members_count,
                metadata_refreshed_at: community.map(|_| chrono::Utc::now().naive_utc()),
                submitter_is_owner: input.submitter_is_owner,
                status: LinkStatus::Pending.as_str().to_string(),
                created_by: input.caller_user_id,
            },
            flags,
            quota,
        )?;

        Ok(self.link_presenter.to_own_json(link))
    }

    fn ensure_can_manage(
        &self,
        link: &CommunityLink,
        caller_user_id: Uuid,
    ) -> Result<ManagedBy, AppError> {
        if self
            .link_repo
            .fetch_user_role(caller_user_id)?
            .is_moderator()
        {
            return Ok(ManagedBy::Moderator);
        }
        if link.created_by == Some(caller_user_id) {
            return Ok(ManagedBy::Creator);
        }

        Err(AppError::Forbidden(json!({
            "error": "Only the creator or a moderator can modify this link"
        })))
    }

    /// The creator's edit of a published link sends it back to moderation.
    pub async fn update_link(
        &self,
        id: Uuid,
        caller_user_id: Uuid,
        input: UpdateLinkUsecaseInput,
    ) -> Result<HttpResponse, AppError> {
        let existing = self.link_repo.fetch(id)?;
        let managed_by = self.ensure_can_manage(&existing, caller_user_id)?;

        validate_texts(
            input.url.as_deref(),
            input.description.as_deref(),
            input.city.as_deref(),
            input.languages.as_deref(),
        )?;
        let name = input.name.as_deref().map(required_name).transpose()?;
        v::max_chars("topic", input.topic.as_deref(), limits::FILTER)?;

        let mut changes = UpdateCommunityLink {
            name,
            description: input.description.as_deref().map(|d| non_blank(Some(d))),
            topic: input.topic,
            city: input.city.as_deref().map(|c| non_blank(Some(c))),
            languages: input.languages,
            updated_at: Some(chrono::Utc::now().naive_utc()),
            ..Default::default()
        };

        if input.url.is_some() || input.kind.is_some() {
            let parsed = parse_link(input.url.as_deref().unwrap_or(&existing.url))?;
            let kind = LinkKind::try_from(input.kind.as_deref().unwrap_or(&existing.kind))?;
            // An unchanged link keeps the kind it was accepted with; anything
            // else is checked against what the platform says.
            let same_link = parsed.url_key == existing.url_key;
            if !same_link || kind.as_str() != existing.kind {
                let community = self.look_up(&parsed).await?;
                ensure_kind_matches(&parsed, community.as_ref(), kind)?;
                // Another community: nothing confirmed about the old one
                // carries over.
                if !same_link {
                    changes.verified = Some(false);
                    changes.members_count = Some(community.as_ref().and_then(|c| c.members));
                    changes.metadata_refreshed_at =
                        Some(community.map(|_| chrono::Utc::now().naive_utc()));
                }
            }
            changes.kind = Some(kind.as_str().to_string());
            changes.platform = Some(parsed.platform.as_str().to_string());
            changes.url = Some(parsed.url);
            changes.url_key = Some(parsed.url_key);
            changes.handle = Some(parsed.handle);
        }

        let mut resubmitted = None;
        if matches!(managed_by, ManagedBy::Creator) {
            if existing.status == LinkStatus::Live.as_str() {
                changes.status = Some(LinkStatus::Pending.as_str().to_string());
                changes.moderation_note = Some(None);
                resubmitted = Some(json!({ "editedAfterApproval": true }));
            } else if existing.status == LinkStatus::Pending.as_str()
                && existing.moderation_note.is_some()
            {
                changes.moderation_note = Some(None);
                resubmitted = Some(json!({ "resubmittedAfterChanges": true }));
            }
        }

        let link = self.link_repo.update(id, changes, existing.updated_at)?;
        if let Some(flags) = resubmitted {
            self.record_submitted(id, flags);
        }

        Ok(self.link_presenter.to_own_json(link))
    }

    pub fn delete_link(&self, id: Uuid, caller_user_id: Uuid) -> Result<HttpResponse, AppError> {
        let existing = self.link_repo.fetch(id)?;
        self.ensure_can_manage(&existing, caller_user_id)?;
        self.link_repo.delete(id)?;

        Ok(self.link_presenter.to_http_res())
    }

    /// "Owner confirmed" mark: moderators only, and not on their own link
    /// (admins are exempt, as for approval).
    pub fn set_verified(
        &self,
        id: Uuid,
        caller_user_id: Uuid,
        verified: bool,
    ) -> Result<HttpResponse, AppError> {
        let role = self.link_repo.fetch_user_role(caller_user_id)?;
        if !role.is_moderator() {
            return Err(AppError::Forbidden(
                json!({ "error": "Moderator role required" }),
            ));
        }
        let existing = self.link_repo.fetch(id)?;
        if verified && !role.is_admin() && existing.created_by == Some(caller_user_id) {
            return Err(AppError::Forbidden(json!({
                "error": "You cannot verify your own link; another moderator must"
            })));
        }

        let link = self
            .link_repo
            .set_verified(id, &existing.url_key, verified)?;

        Ok(self.link_presenter.to_own_json(link))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::features::community_link::entities::LinkFacets;
    use crate::app::features::community_link::presenters::CommunityLinkPresenterImpl;
    use crate::app::features::moderation::entities::{ModerationAction, QueueItem};
    use crate::app::features::user::entities::UserRole;
    use crate::utils::telegram::TelegramFuture;
    use std::sync::Mutex;

    /// Records what reached the repository so rejected calls can be proven not
    /// to write.
    #[derive(Default)]
    struct StubRepo {
        role: Option<UserRole>,
        existing: Option<CommunityLink>,
        pending: i64,
        today: i64,
        created: Mutex<Vec<NewCommunityLink>>,
        /// The `submitted` flags and quota each `create` got.
        submissions: Mutex<Vec<(serde_json::Value, Option<SubmissionQuota>)>>,
        verified: Mutex<Vec<(String, bool)>>,
        updated: Mutex<Vec<UpdateCommunityLink>>,
        deleted: Mutex<Vec<Uuid>>,
        /// What `list_telegram_due` answers.
        due: Vec<CommunityLink>,
        counts: Mutex<Vec<(Uuid, Option<i64>)>>,
        reported: Mutex<Vec<Uuid>>,
    }

    fn link(created_by: Uuid, status: &str) -> CommunityLink {
        let now = chrono::Utc::now().naive_utc();
        CommunityLink {
            id: Uuid::new_v4(),
            from_country_id: Uuid::new_v4(),
            to_country_id: Uuid::new_v4(),
            platform: "telegram".to_string(),
            kind: "chat".to_string(),
            url: "https://t.me/berlin_chat".to_string(),
            url_key: "telegram:berlin_chat".to_string(),
            handle: Some("@berlin_chat".to_string()),
            name: "Berlin chat".to_string(),
            description: None,
            topic: "newcomers".to_string(),
            city: None,
            languages: vec![],
            members_count: Some(100),
            metadata_refreshed_at: Some(now),
            verified: true,
            submitter_is_owner: false,
            status: status.to_string(),
            moderation_note: None,
            created_by: Some(created_by),
            published_at: None,
            created_at: now,
            updated_at: now,
        }
    }

    impl CommunityLinkRepository for StubRepo {
        fn list(&self, _filters: LinkFilters) -> Result<Vec<CommunityLink>, AppError> {
            Ok(vec![])
        }

        fn facets(&self, _from: Uuid, _to: Uuid) -> Result<LinkFacets, AppError> {
            Ok(LinkFacets::default())
        }

        fn fetch(&self, _id: Uuid) -> Result<CommunityLink, AppError> {
            self.existing
                .clone()
                .ok_or_else(|| AppError::NotFound(json!({ "error": "no link" })))
        }

        fn list_created_by(
            &self,
            _user_id: Uuid,
            _limit: i64,
            _offset: i64,
        ) -> Result<Vec<CommunityLink>, AppError> {
            Ok(vec![])
        }

        fn create(
            &self,
            record: NewCommunityLink,
            flags: serde_json::Value,
            quota: Option<SubmissionQuota>,
        ) -> Result<CommunityLink, AppError> {
            self.created.lock().unwrap().push(record.clone());
            self.submissions.lock().unwrap().push((flags, quota));
            Ok(link(record.created_by, &record.status))
        }

        fn update(
            &self,
            _id: Uuid,
            changes: UpdateCommunityLink,
            _unchanged_since: NaiveDateTime,
        ) -> Result<CommunityLink, AppError> {
            self.updated.lock().unwrap().push(changes);
            self.fetch(_id)
        }

        fn set_verified(
            &self,
            id: Uuid,
            url_key: &str,
            verified: bool,
        ) -> Result<CommunityLink, AppError> {
            self.verified
                .lock()
                .unwrap()
                .push((url_key.to_string(), verified));
            self.fetch(id)
        }

        fn delete(&self, id: Uuid) -> Result<(), AppError> {
            self.deleted.lock().unwrap().push(id);
            Ok(())
        }

        fn count_live_created_by(&self, _user_id: Uuid) -> Result<i64, AppError> {
            Ok(0)
        }

        fn is_listed_elsewhere(&self, _url_key: &str) -> Result<bool, AppError> {
            Ok(false)
        }

        fn count_pending_created_by(&self, _user_id: Uuid) -> Result<i64, AppError> {
            Ok(self.pending)
        }

        fn count_created_since(
            &self,
            _user_id: Uuid,
            _since: NaiveDateTime,
        ) -> Result<i64, AppError> {
            Ok(self.today)
        }

        fn list_telegram_due(
            &self,
            _read_before: NaiveDateTime,
        ) -> Result<Vec<CommunityLink>, AppError> {
            Ok(self.due.clone())
        }

        fn store_members_count(
            &self,
            id: Uuid,
            _url_key: &str,
            members_count: Option<i64>,
            _read_at: NaiveDateTime,
        ) -> Result<bool, AppError> {
            self.counts.lock().unwrap().push((id, members_count));
            Ok(true)
        }

        fn report_once(&self, id: Uuid, _reason: &str) -> Result<(), AppError> {
            self.reported.lock().unwrap().push(id);
            Ok(())
        }

        fn fetch_user_role(&self, _user_id: Uuid) -> Result<UserRole, AppError> {
            Ok(self.role.unwrap_or(UserRole::User))
        }
    }

    /// Keeps the flags of the `submitted` events.
    #[derive(Default)]
    struct StubModeration {
        submitted: Mutex<Vec<serde_json::Value>>,
    }

    impl ModerationRepository for StubModeration {
        fn record_submitted(&self, input: SubmittedEventInput) -> Result<(), AppError> {
            self.submitted.lock().unwrap().push(input.flags);
            Ok(())
        }

        fn fetch_queue(&self, _kind: Option<TargetKind>) -> Result<Vec<QueueItem>, AppError> {
            unimplemented!()
        }

        fn moderate(
            &self,
            _kind: TargetKind,
            _target_id: Uuid,
            _action: ModerationAction,
            _note: Option<String>,
            _moderator_id: Uuid,
        ) -> Result<(), AppError> {
            unimplemented!()
        }

        fn fetch_submitter(
            &self,
            _kind: TargetKind,
            _target_id: Uuid,
        ) -> Result<Option<Uuid>, AppError> {
            unimplemented!()
        }

        fn fetch_user_role(&self, _user_id: Uuid) -> Result<UserRole, AppError> {
            unimplemented!()
        }
    }

    /// Answers every lookup with `page`; `None` stands for t.me being down.
    struct StubTelegram(Option<TelegramPage>);

    impl TelegramLookup for StubTelegram {
        fn lookup<'a>(&'a self, _url: &'a str) -> TelegramFuture<'a> {
            Box::pin(async move { self.0.clone().ok_or(AppError::InternalServerError) })
        }
    }

    fn usecase_seeing(page: Option<TelegramPage>) -> (CommunityLinkUsecase, Arc<StubRepo>) {
        let repo = Arc::new(StubRepo::default());
        let usecase = CommunityLinkUsecase::new(
            repo.clone(),
            Arc::new(CommunityLinkPresenterImpl::new()),
            Arc::new(StubModeration::default()),
            Arc::new(StubTelegram(page)),
        );

        (usecase, repo)
    }

    fn usecase_with_events(
        repo: StubRepo,
    ) -> (CommunityLinkUsecase, Arc<StubRepo>, Arc<StubModeration>) {
        let repo = Arc::new(repo);
        let moderation = Arc::new(StubModeration::default());
        let usecase = CommunityLinkUsecase::new(
            repo.clone(),
            Arc::new(CommunityLinkPresenterImpl::new()),
            moderation.clone(),
            Arc::new(StubTelegram(Some(TelegramPage::Unknown))),
        );

        (usecase, repo, moderation)
    }

    fn usecase(repo: StubRepo) -> (CommunityLinkUsecase, Arc<StubRepo>) {
        let (usecase, repo, _) = usecase_with_events(repo);

        (usecase, repo)
    }

    fn input(url: &str, kind: &str) -> CreateLinkUsecaseInput {
        CreateLinkUsecaseInput {
            caller_user_id: Uuid::new_v4(),
            from_country_id: Uuid::new_v4(),
            to_country_id: Uuid::new_v4(),
            url: url.to_string(),
            kind: kind.to_string(),
            name: "  Kita Berlin ".to_string(),
            description: Some("   ".to_string()),
            topic: "kids".to_string(),
            city: Some(" Berlin ".to_string()),
            languages: vec!["Russian".to_string()],
            submitter_is_owner: true,
        }
    }

    #[actix_web::test]
    async fn test_create_stores_a_pending_link_built_from_the_parsed_url() {
        let (usecase, repo) = usecase(StubRepo::default());

        usecase
            .create_link(input("t.me/Kita_Berlin", "chat"))
            .await
            .unwrap();

        let created = repo.created.lock().unwrap()[0].clone();
        assert_eq!(created.status, "pending");
        assert_eq!(created.platform, "telegram");
        assert_eq!(created.url, "https://t.me/Kita_Berlin");
        assert_eq!(created.url_key, "telegram:kita_berlin");
        assert_eq!(created.handle.as_deref(), Some("@Kita_Berlin"));
        assert_eq!(created.name, "Kita Berlin");
        assert_eq!(created.description, None, "a blank text is no text");
        assert_eq!(created.city.as_deref(), Some("Berlin"));
        assert!(created.submitter_is_owner);
    }

    #[actix_web::test]
    async fn test_the_queue_is_told_about_submissions_and_resubmissions() {
        let owner = Uuid::new_v4();
        let (usecase, repo, moderation) = usecase_with_events(StubRepo {
            existing: Some(link(owner, "live")),
            ..Default::default()
        });

        usecase
            .create_link(input("https://wa.me/493000001122", "bot"))
            .await
            .unwrap();
        usecase
            .update_link(Uuid::new_v4(), owner, Default::default())
            .await
            .unwrap();

        let submissions = repo.submissions.lock().unwrap();
        assert_eq!(submissions[0].0["phoneNumber"], true);
        assert_eq!(submissions[0].0["trustedVolunteer"], false);
        assert_eq!(submissions[0].1, Some(QUOTA), "checked again on insert");
        assert_eq!(
            *moderation.submitted.lock().unwrap(),
            [json!({ "editedAfterApproval": true })]
        );
    }

    #[actix_web::test]
    async fn test_invalid_submissions_never_reach_the_repository() {
        let (usecase, repo) = usecase(StubRepo::default());
        let same = Uuid::new_v4();
        let mut bad = vec![
            input("https://evil.example/chat", "chat"),
            input("@kita_berlin", "bot"),
            input("@kita_bot", "chat"),
            input("@kita_berlin", "forum"),
        ];
        let mut blank_name = input("@kita_berlin", "chat");
        blank_name.name = "  ".to_string();
        let mut long_text = input("@kita_berlin", "chat");
        long_text.description = Some("x".repeat(limits::LINK_DESCRIPTION + 1));
        let mut one_country = input("@kita_berlin", "chat");
        one_country.from_country_id = same;
        one_country.to_country_id = same;
        bad.extend([blank_name, long_text, one_country]);

        for input in bad {
            assert!(matches!(
                usecase.create_link(input).await,
                Err(AppError::UnprocessableEntity(_))
            ));
        }
        assert!(repo.created.lock().unwrap().is_empty());
    }

    #[actix_web::test]
    async fn test_quota_applies_to_users_but_not_moderators() {
        for (pending, today) in [(QUOTA.max_pending, 0), (0, QUOTA.max_per_day)] {
            let (users, repo) = usecase(StubRepo {
                pending,
                today,
                ..Default::default()
            });
            assert!(matches!(
                users.create_link(input("@kita_berlin", "chat")).await,
                Err(AppError::TooManyRequests(_))
            ));
            assert!(repo.created.lock().unwrap().is_empty());

            let (moderators, _) = usecase(StubRepo {
                role: Some(UserRole::Moderator),
                pending,
                today,
                ..Default::default()
            });
            assert!(
                moderators
                    .create_link(input("@kita_berlin", "chat"))
                    .await
                    .is_ok()
            );
        }
    }

    #[actix_web::test]
    async fn test_only_the_creator_or_a_moderator_edits_or_deletes() {
        let owner = Uuid::new_v4();
        let (usecase, repo) = usecase(StubRepo {
            existing: Some(link(owner, "live")),
            ..Default::default()
        });

        assert!(matches!(
            usecase
                .update_link(Uuid::new_v4(), Uuid::new_v4(), Default::default())
                .await,
            Err(AppError::Forbidden(_))
        ));
        assert!(matches!(
            usecase.delete_link(Uuid::new_v4(), Uuid::new_v4()),
            Err(AppError::Forbidden(_))
        ));
        assert!(repo.updated.lock().unwrap().is_empty());
        assert!(repo.deleted.lock().unwrap().is_empty());

        assert!(usecase.delete_link(Uuid::new_v4(), owner).is_ok());
    }

    #[actix_web::test]
    async fn test_creator_edit_of_a_live_link_returns_it_to_moderation() {
        let owner = Uuid::new_v4();
        let (by_owner, repo) = usecase(StubRepo {
            existing: Some(link(owner, "live")),
            ..Default::default()
        });
        by_owner
            .update_link(Uuid::new_v4(), owner, Default::default())
            .await
            .unwrap();
        assert_eq!(
            repo.updated.lock().unwrap()[0].status.as_deref(),
            Some("pending")
        );

        let (by_moderator, repo) = usecase(StubRepo {
            role: Some(UserRole::Moderator),
            existing: Some(link(owner, "live")),
            ..Default::default()
        });
        by_moderator
            .update_link(Uuid::new_v4(), Uuid::new_v4(), Default::default())
            .await
            .unwrap();
        assert_eq!(repo.updated.lock().unwrap()[0].status, None);
    }

    #[actix_web::test]
    async fn test_pointing_a_link_elsewhere_drops_what_was_confirmed() {
        let owner = Uuid::new_v4();
        let (usecase, repo) = usecase(StubRepo {
            existing: Some(link(owner, "pending")),
            ..Default::default()
        });
        let change = |url: &str| UpdateLinkUsecaseInput {
            url: Some(url.to_string()),
            ..Default::default()
        };

        usecase
            .update_link(Uuid::new_v4(), owner, change("@Berlin_Chat"))
            .await
            .unwrap();
        usecase
            .update_link(Uuid::new_v4(), owner, change("@other_chat"))
            .await
            .unwrap();

        let updated = repo.updated.lock().unwrap();
        assert_eq!(
            updated[0].verified, None,
            "same community, another spelling"
        );
        assert_eq!(updated[1].verified, Some(false));
        assert_eq!(updated[1].members_count, Some(None));
    }

    #[actix_web::test]
    async fn test_clearing_city_and_description() {
        let owner = Uuid::new_v4();
        let (usecase, repo) = usecase(StubRepo {
            existing: Some(link(owner, "pending")),
            ..Default::default()
        });

        usecase
            .update_link(
                Uuid::new_v4(),
                owner,
                UpdateLinkUsecaseInput {
                    city: Some("".to_string()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();

        let updated = repo.updated.lock().unwrap();
        assert_eq!(updated[0].city, Some(None));
        assert_eq!(updated[0].description, None, "untouched");
    }

    #[test]
    fn test_verifying_is_for_moderators_and_never_their_own_link() {
        let author = Uuid::new_v4();
        let with = |role| {
            usecase(StubRepo {
                role: Some(role),
                existing: Some(link(author, "live")),
                ..Default::default()
            })
        };

        for (role, caller) in [(UserRole::User, author), (UserRole::Moderator, author)] {
            let (usecase, repo) = with(role);
            assert!(matches!(
                usecase.set_verified(Uuid::new_v4(), caller, true),
                Err(AppError::Forbidden(_))
            ));
            assert!(repo.updated.lock().unwrap().is_empty());
        }

        let (usecase, _) = with(UserRole::Moderator);
        assert!(
            usecase
                .set_verified(Uuid::new_v4(), Uuid::new_v4(), true)
                .is_ok()
        );
        let (usecase, _) = with(UserRole::Admin);
        assert!(usecase.set_verified(Uuid::new_v4(), author, true).is_ok());
    }

    #[test]
    fn test_unpublished_links_are_not_found_and_bad_filters_refused() {
        let (usecase, _) = usecase(StubRepo {
            existing: Some(link(Uuid::new_v4(), "pending")),
            ..Default::default()
        });
        assert!(matches!(
            usecase.fetch_link(Uuid::new_v4()),
            Err(AppError::NotFound(_))
        ));

        let filters = |platforms: &[&str], sort: Option<&str>| ListLinksUsecaseInput {
            from_country_id: Uuid::new_v4(),
            to_country_id: Uuid::new_v4(),
            q: None,
            topic: None,
            city: None,
            platforms: platforms.iter().map(|p| p.to_string()).collect(),
            kinds: vec![],
            sort: sort.map(str::to_string),
            limit: 20,
            offset: 0,
        };
        assert!(usecase.list_links(filters(&["telegram"], None)).is_ok());
        assert!(usecase.list_links(filters(&["signal"], None)).is_err());
        assert!(usecase.list_links(filters(&[], Some("random"))).is_err());
    }

    #[actix_web::test]
    async fn test_telegram_facts_are_stored_and_people_refused() {
        let community = |kind| {
            Some(TelegramPage::Community(TelegramCommunity {
                kind,
                name: "Name on Telegram".to_string(),
                description: None,
                members: Some(1240),
            }))
        };

        let (usecase, repo) = usecase_seeing(community(TelegramCommunityKind::Group));
        usecase
            .create_link(input("@kita_berlin", "group"))
            .await
            .unwrap();
        {
            let created = repo.created.lock().unwrap();
            assert_eq!(created[0].members_count, Some(1240));
            assert!(created[0].metadata_refreshed_at.is_some());
            assert_eq!(created[0].name, "Kita Berlin", "the submitter's name stays");
        }

        for page in [
            community(TelegramCommunityKind::Channel),
            Some(TelegramPage::PersonalAccount),
            Some(TelegramPage::NotFound),
        ] {
            let (usecase, repo) = usecase_seeing(page);
            assert!(matches!(
                usecase.create_link(input("@kita_berlin", "chat")).await,
                Err(AppError::UnprocessableEntity(_))
            ));
            assert!(repo.created.lock().unwrap().is_empty());
        }

        // Telegram unreachable or silent: the submission still goes through.
        for page in [None, Some(TelegramPage::Unknown)] {
            let (usecase, repo) = usecase_seeing(page);
            usecase
                .create_link(input("@kita_berlin", "chat"))
                .await
                .unwrap();
            assert_eq!(repo.created.lock().unwrap()[0].members_count, None);
        }
    }

    #[actix_web::test]
    async fn test_a_bot_is_accepted_on_telegrams_word() {
        let (usecase, repo) = usecase_seeing(Some(TelegramPage::Community(TelegramCommunity {
            kind: TelegramCommunityKind::Bot,
            name: "BotFather".to_string(),
            description: None,
            members: None,
        })));

        usecase
            .create_link(input("@BotFather", "bot"))
            .await
            .unwrap();

        assert_eq!(repo.created.lock().unwrap()[0].kind, "bot");
    }

    #[test]
    fn test_cut_counts_characters() {
        assert_eq!(cut("привет", 3), "при");
        assert_eq!(cut("ok", 3), "ok");
    }

    #[test]
    fn test_kinds_are_narrowed_by_what_the_platform_says() {
        let link = parse_link("@kita_berlin").unwrap();
        assert_eq!(possible_kinds(&link, None), link.kinds);
        let channel = TelegramCommunity {
            kind: TelegramCommunityKind::Channel,
            name: "n".to_string(),
            description: None,
            members: None,
        };
        assert_eq!(possible_kinds(&link, Some(&channel)), [LinkKind::Channel]);
        // A bot whose username does not say so.
        let bot = TelegramCommunity {
            kind: TelegramCommunityKind::Bot,
            ..channel
        };
        let father = parse_link("@BotFather").unwrap();
        assert_eq!(possible_kinds(&father, Some(&bot)), [LinkKind::Bot]);
    }

    #[actix_web::test]
    async fn test_editing_an_unchanged_link_keeps_its_accepted_kind() {
        let owner = Uuid::new_v4();
        let mut father = link(owner, "pending");
        father.url = "https://t.me/BotFather".to_string();
        father.url_key = "telegram:botfather".to_string();
        father.kind = "bot".to_string();
        let (usecase, repo) = usecase(StubRepo {
            existing: Some(father),
            ..Default::default()
        });
        let edit = |kind: &str| UpdateLinkUsecaseInput {
            kind: Some(kind.to_string()),
            name: Some("Bot".to_string()),
            ..Default::default()
        };

        usecase
            .update_link(Uuid::new_v4(), owner, edit("bot"))
            .await
            .unwrap();
        assert_eq!(repo.updated.lock().unwrap().len(), 1);
    }

    /// Answers the lookups in turn; `None` stands for t.me being down.
    struct ScriptedTelegram(Mutex<std::collections::VecDeque<Option<TelegramPage>>>);

    impl TelegramLookup for ScriptedTelegram {
        fn lookup<'a>(&'a self, _url: &'a str) -> TelegramFuture<'a> {
            Box::pin(async move {
                self.0
                    .lock()
                    .unwrap()
                    .pop_front()
                    .expect("no more lookups expected")
                    .ok_or(AppError::InternalServerError)
            })
        }
    }

    async fn refresh(
        due: usize,
        pages: Vec<Option<TelegramPage>>,
    ) -> (RefreshSummary, Arc<StubRepo>) {
        let repo = Arc::new(StubRepo {
            due: (0..due).map(|_| link(Uuid::new_v4(), "live")).collect(),
            ..Default::default()
        });
        let usecase = CommunityLinkUsecase::new(
            repo.clone(),
            Arc::new(CommunityLinkPresenterImpl::new()),
            Arc::new(StubModeration::default()),
            Arc::new(ScriptedTelegram(Mutex::new(pages.into()))),
        );
        let summary = usecase
            .refresh_member_counts(chrono::Utc::now().naive_utc(), Duration::ZERO)
            .await
            .unwrap();

        (summary, repo)
    }

    #[actix_web::test]
    async fn test_refresh_stores_counts_and_reports_links_that_are_gone() {
        let community = TelegramPage::Community(TelegramCommunity {
            kind: TelegramCommunityKind::Channel,
            name: "Renamed on Telegram".to_string(),
            description: None,
            members: Some(2000),
        });

        let (summary, repo) = refresh(
            4,
            vec![
                Some(community),
                Some(TelegramPage::NotFound),
                Some(TelegramPage::PersonalAccount),
                Some(TelegramPage::Unknown),
            ],
        )
        .await;

        assert_eq!(
            summary,
            RefreshSummary {
                read: 1,
                gone: 2,
                unread: 1
            }
        );
        let ids: Vec<Uuid> = repo.due.iter().map(|l| l.id).collect();
        assert_eq!(
            *repo.counts.lock().unwrap(),
            [(ids[0], Some(2000)), (ids[1], None), (ids[2], None)],
            "a page that tells nothing keeps the old count"
        );
        assert_eq!(*repo.reported.lock().unwrap(), [ids[1], ids[2]]);
        assert!(
            repo.updated.lock().unwrap().is_empty(),
            "name and status are not edited"
        );
    }

    #[actix_web::test]
    async fn test_refresh_gives_up_when_telegram_keeps_failing() {
        let mut pages = vec![None, Some(TelegramPage::Unknown)];
        pages.extend(vec![None; MAX_FAILURES_IN_A_ROW]);

        // Ten links, but only seven are asked about.
        let (summary, repo) = refresh(10, pages).await;

        assert_eq!(summary.unread, MAX_FAILURES_IN_A_ROW + 2);
        assert!(repo.counts.lock().unwrap().is_empty());
    }

    #[actix_web::test]
    async fn test_changing_the_kind_asks_telegram_again() {
        let owner = Uuid::new_v4();
        let mut channel = link(owner, "pending");
        channel.kind = "channel".to_string();
        let repo = Arc::new(StubRepo {
            existing: Some(channel),
            ..Default::default()
        });
        let usecase = CommunityLinkUsecase::new(
            repo.clone(),
            Arc::new(CommunityLinkPresenterImpl::new()),
            Arc::new(StubModeration::default()),
            Arc::new(StubTelegram(Some(TelegramPage::Community(
                TelegramCommunity {
                    kind: TelegramCommunityKind::Channel,
                    name: "n".to_string(),
                    description: None,
                    members: None,
                },
            )))),
        );
        let change = UpdateLinkUsecaseInput {
            kind: Some("group".to_string()),
            ..Default::default()
        };

        assert!(matches!(
            usecase.update_link(Uuid::new_v4(), owner, change).await,
            Err(AppError::UnprocessableEntity(_))
        ));
        assert!(repo.updated.lock().unwrap().is_empty());
    }

    #[test]
    fn test_the_mark_is_set_on_the_community_the_moderator_saw() {
        let (usecase, repo) = usecase(StubRepo {
            role: Some(UserRole::Moderator),
            existing: Some(link(Uuid::new_v4(), "live")),
            ..Default::default()
        });

        usecase
            .set_verified(Uuid::new_v4(), Uuid::new_v4(), true)
            .unwrap();

        assert_eq!(
            *repo.verified.lock().unwrap(),
            [("telegram:berlin_chat".to_string(), true)]
        );
    }
}
