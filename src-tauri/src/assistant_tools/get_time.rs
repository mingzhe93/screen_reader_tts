use super::super::{network, ToolFuture, ToolResponse, ToolServices, ToolSpec, TimeoutSetting};
use chrono::{DateTime, Offset, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::{json, Value};
use std::sync::{atomic::AtomicBool, Arc};

pub(in crate::assistant_tools) const SPEC: ToolSpec = ToolSpec {
    name: "get_time",
    description: "Get the current time and date. Use place \"local\" for the user's own time, or give a city or time zone.",
    argument: "place",
    max_argument_bytes: 300,
    timeout: TimeoutSetting { default_secs: 5, min_secs: 1, max_secs: 300 },
    legacy_timeout: None,
    execute,
};

fn execute<'a>(services: &'a ToolServices, argument: &'a str, cancel: Arc<AtomicBool>) -> ToolFuture<'a> {
    Box::pin(async move {
        let local = chrono::Local::now();
        let user = local.offset().fix();
        if is_local(argument) {
            return Ok(response("the user's location", local.with_timezone(&Utc), &user, None));
        }
        // Zones the app knows are answered offline. Only another place name is looked up.
        let (label, zone) = match known_zone(argument) {
            Some(zone) => (argument.trim().to_string(), zone),
            None => {
                let (label, zone) = network::place_time_zone(argument, services.timeout(SPEC.name)?, &cancel).await?;
                let zone = zone.parse::<Tz>().map_err(|_| anyhow::anyhow!("The time zone of {label} is not known."))?;
                (label, zone)
            }
        };
        Ok(response(&label, Utc::now(), &zone, Some(&user)))
    })
}

fn is_local(place: &str) -> bool {
    let place = place.trim().trim_end_matches('.').to_lowercase();
    matches!(place.as_str(), "local" | "here" | "local time" | "my location" | "current location" | "user" | "me" | "home" | "now")
}

/// An exact zone id ("Asia/Tokyo", "UTC") or the city in one ("Tokyo", "new york"). A name with
/// a country or state is not matched here, because "Paris, Texas" is not Europe/Paris.
fn known_zone(place: &str) -> Option<Tz> {
    let wanted = place.trim().replace(' ', "_");
    if let Some(zone) = chrono_tz::TZ_VARIANTS.iter().find(|zone| zone.name().eq_ignore_ascii_case(&wanted)) {
        return Some(*zone);
    }
    chrono_tz::TZ_VARIANTS.iter().copied().find(|zone| match zone.name().split_once('/') {
        Some((area, city)) => {
            matches!(area, "Africa" | "America" | "Asia" | "Atlantic" | "Australia" | "Europe" | "Indian" | "Pacific")
                // Old Australian ids that are not cities.
                && !matches!(city, "North" | "South" | "West" | "Victoria")
                && city.eq_ignore_ascii_case(&wanted)
        }
        None => false,
    })
}

fn clock<Z: TimeZone>(now: &DateTime<Utc>, zone: &Z) -> String
where
    Z::Offset: std::fmt::Display,
{
    // Both forms: a small model converts between them unreliably.
    now.with_timezone(zone).format("%H:%M (%-I:%M %p) on %A, %-d %B %Y, UTC%:z").to_string()
}

fn response<Z: TimeZone>(label: &str, now: DateTime<Utc>, zone: &Z, user: Option<&chrono::FixedOffset>) -> ToolResponse
where
    Z::Offset: std::fmt::Display,
{
    let time = clock(&now, zone);
    let mut data = json!({"place": label, "time": time});
    if let Some(user) = user {
        let seconds = now.with_timezone(zone).offset().fix().local_minus_utc() - user.local_minus_utc();
        data["user_local_time"] = Value::String(clock(&now, user));
        data["difference"] = Value::String(difference(label, seconds));
    }
    ToolResponse::success(format!("{time}."), data, vec![])
}

fn difference(label: &str, seconds: i32) -> String {
    if seconds == 0 {
        return format!("{label} has the same time as the user.");
    }
    let minutes = seconds.unsigned_abs() / 60;
    let unit = |n: u32, name: &str| (n > 0).then(|| format!("{n} {name}{}", if n == 1 { "" } else { "s" }));
    let span = [unit(minutes / 60, "hour"), unit(minutes % 60, "minute")].into_iter().flatten().collect::<Vec<_>>().join(" ");
    format!("{label} is {span} {} the user.", if seconds > 0 { "ahead of" } else { "behind" })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_zones_match_ids_and_cities_but_not_qualified_or_ambiguous_names() {
        for (place, zone) in [("Asia/Tokyo", "Asia/Tokyo"), ("tokyo", "Asia/Tokyo"), ("New York", "America/New_York"), ("UTC", "UTC"), (" London ", "Europe/London")] {
            assert_eq!(known_zone(place).unwrap().name(), zone);
        }
        for place in ["Paris, Texas", "Victoria", "San Francisco", "Atlantis", ""] {
            assert!(known_zone(place).is_none(), "{place}");
        }
        assert!(is_local("local") && is_local(" Here ") && !is_local("London"));
    }
    #[test]
    fn times_follow_daylight_saving_and_state_the_difference() {
        let user = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
        let london = known_zone("London").unwrap();
        let winter = response("London", Utc.with_ymd_and_hms(2026, 12, 24, 16, 5, 0).unwrap(), &london, Some(&user));
        assert_eq!(winter.data["time"], "16:05 (4:05 PM) on Thursday, 24 December 2026, UTC+00:00");
        assert_eq!(winter.data["user_local_time"], "00:05 (12:05 AM) on Friday, 25 December 2026, UTC+08:00");
        assert_eq!(winter.data["difference"], "London is 8 hours behind the user.");
        let summer = response("London", Utc.with_ymd_and_hms(2026, 7, 1, 11, 0, 0).unwrap(), &london, Some(&user));
        assert_eq!(summer.data["difference"], "London is 7 hours behind the user.");
        assert_eq!(difference("Kathmandu", 9 * 3600 + 2700), "Kathmandu is 9 hours 45 minutes ahead of the user.");
        assert_eq!(difference("Perth", 0), "Perth has the same time as the user.");
        assert!(winter.sources.is_empty());
    }
    #[tokio::test]
    async fn local_and_known_places_need_no_network() {
        let services = crate::assistant_tools::tests::services("time-handler");
        for place in ["local", "Tokyo"] {
            let result = execute(&services, place, Arc::new(AtomicBool::new(false))).await.unwrap();
            assert_eq!(result.status, "ok");
        }
    }
}
