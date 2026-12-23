use crate::data::schema::reports;
use crate::error::*;
use chrono::NaiveDateTime;
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

/// Reportable target (TEXT + CHECK). `conversation` is scaffolded for the
/// phase-3 messaging feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportTargetKind {
    Org,
    Person,
    Conversation,
    /// A community link.
    Link,
}

impl ReportTargetKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReportTargetKind::Org => "org",
            ReportTargetKind::Person => "person",
            ReportTargetKind::Conversation => "conversation",
            ReportTargetKind::Link => "link",
        }
    }
}

impl TryFrom<&str> for ReportTargetKind {
    type Error = AppError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        match value {
            "org" => Ok(ReportTargetKind::Org),
            "person" => Ok(ReportTargetKind::Person),
            "conversation" => Ok(ReportTargetKind::Conversation),
            "link" => Ok(ReportTargetKind::Link),
            other => Err(AppError::UnprocessableEntity(
                json!({ "error": format!("Unknown report target kind: {}", other) }),
            )),
        }
    }
}

#[derive(Debug, Serialize, Deserialize, Queryable, Insertable, Selectable, Clone)]
#[diesel(table_name = reports)]
pub struct Report {
    /// Report ID.
    pub id: Uuid,
    /// User who filed the report; null if that account was deleted.
    pub reporter_id: Option<Uuid>,
    /// What is reported: `org`, `person`, `conversation` or `link`.
    pub target_kind: String,
    /// ID of the reported item (no FK — polymorphic).
    pub target_id: Uuid,
    /// Free-text reason given by the reporter.
    pub reason: String,
    /// `open` (new), `resolved` or `dismissed`; open reports are counted in the moderation queue.
    pub status: String,
    /// Filing time (UTC, no timezone).
    pub created_at: NaiveDateTime,
}

impl Report {
    pub fn create(
        conn: &mut PgConnection,
        reporter_id: Uuid,
        target_kind: ReportTargetKind,
        target_id: Uuid,
        reason: &str,
    ) -> Result<Self, AppError> {
        let report = diesel::insert_into(reports::table)
            .values((
                reports::reporter_id.eq(reporter_id),
                reports::target_kind.eq(target_kind.as_str()),
                reports::target_id.eq(target_id),
                reports::reason.eq(reason),
            ))
            .get_result::<Report>(conn)?;

        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_report_target_kind_round_trip() {
        for kind in [
            ReportTargetKind::Org,
            ReportTargetKind::Person,
            ReportTargetKind::Conversation,
            ReportTargetKind::Link,
        ] {
            assert_eq!(ReportTargetKind::try_from(kind.as_str()).unwrap(), kind);
        }
    }

    /// Pinned by the CHECK constraint on reports.target_kind.
    #[test]
    fn test_report_target_kind_as_str() {
        assert_eq!(ReportTargetKind::Org.as_str(), "org");
        assert_eq!(ReportTargetKind::Person.as_str(), "person");
        assert_eq!(ReportTargetKind::Conversation.as_str(), "conversation");
        assert_eq!(ReportTargetKind::Link.as_str(), "link");
    }

    #[test]
    fn test_report_target_kind_rejects_unknown() {
        match ReportTargetKind::try_from("corridor") {
            Err(AppError::UnprocessableEntity(_)) => (),
            other => panic!("expected UnprocessableEntity, got {:?}", other),
        }
        assert!(ReportTargetKind::try_from("").is_err());
    }
}
