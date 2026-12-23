//! Keeps the member counts of published Telegram links current: a background
//! pass reads their public pages again, one at a time.

use super::usecases::CommunityLinkUsecase;
use std::time::Duration;

/// Hours between passes when `LINK_REFRESH_HOURS` is not set.
const DEFAULT_REFRESH_HOURS: u64 = 24;
/// The first pass waits for the server to settle.
const START_DELAY: Duration = Duration::from_secs(60);
/// Between two pages, so t.me is never asked in a burst.
const PAUSE: Duration = Duration::from_secs(3);

/// The interval `LINK_REFRESH_HOURS` asks for; `None` (`0`) turns the job off.
/// An unreadable value keeps the default.
pub fn refresh_interval(hours: Option<&str>) -> Option<Duration> {
    let hours = match hours.map(str::trim).filter(|v| !v.is_empty()) {
        None => DEFAULT_REFRESH_HOURS,
        Some(value) => value.parse().unwrap_or_else(|_| {
            log::warn!("LINK_REFRESH_HOURS={value} is not a number of hours; using the default");
            DEFAULT_REFRESH_HOURS
        }),
    };
    (hours > 0).then(|| Duration::from_secs(hours.saturating_mul(60 * 60)))
}

/// Runs a pass every `every` until the process ends. Call inside the actix
/// runtime.
pub fn spawn_member_count_refresh(usecase: CommunityLinkUsecase, every: Duration) {
    actix_web::rt::spawn(async move {
        actix_web::rt::time::sleep(START_DELAY).await;
        loop {
            // Links read more recently than this wait for the next pass, so a
            // restart does not read them all again.
            let fresh_for = chrono::Duration::seconds((every.as_secs() * 5 / 6) as i64);
            let read_before = chrono::Utc::now().naive_utc() - fresh_for;
            match usecase.refresh_member_counts(read_before, PAUSE).await {
                Ok(summary) => log::info!("community link refresh: {summary:?}"),
                Err(e) => log::error!("community link refresh failed: {e:?}"),
            }
            actix_web::rt::time::sleep(every).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_refresh_interval() {
        let day = Some(Duration::from_secs(24 * 60 * 60));
        assert_eq!(refresh_interval(None), day);
        assert_eq!(refresh_interval(Some("  ")), day);
        assert_eq!(refresh_interval(Some("daily")), day);
        assert_eq!(
            refresh_interval(Some("6")),
            Some(Duration::from_secs(6 * 60 * 60))
        );
        assert_eq!(refresh_interval(Some("0")), None);
    }
}
