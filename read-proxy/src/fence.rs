use hyper::Method;

#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(&'static str),
}

fn is_safe_id(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'+' | b'=' | b'.')
        })
}

fn check_path(path: &str) -> Decision {
    let Some(rest) = path.strip_prefix("/v1.0/me") else {
        return Decision::Deny("path not allowlisted");
    };
    if rest.is_empty() {
        return Decision::Allow;
    }
    let Some(rest) = rest.strip_prefix('/') else {
        return Decision::Deny("path not allowlisted");
    };
    if rest.split('/').any(str::is_empty) {
        return Decision::Deny("path not allowlisted");
    }
    let segments: Vec<&str> = rest.split('/').collect();
    let allowed = match segments.as_slice() {
        ["messages"] | ["mailFolders"] | ["events"] | ["calendars"] | ["calendarGroups"] => true,
        ["messages", id]
        | ["mailFolders", id]
        | ["events", id]
        | ["calendars", id]
        | ["calendarGroups", id] => is_safe_id(id),
        ["mailFolders", folder, "messages"] => is_safe_id(folder),
        ["mailFolders", folder, "messages", message] => is_safe_id(folder) && is_safe_id(message),
        ["calendars", calendar, "events"] => is_safe_id(calendar),
        ["calendars", calendar, "events", event] => is_safe_id(calendar) && is_safe_id(event),
        ["calendarGroups", group, "calendars"] => is_safe_id(group),
        ["calendarGroups", group, "calendars", calendar] => {
            is_safe_id(group) && is_safe_id(calendar)
        }
        ["calendarGroups", group, "calendars", calendar, "events"] => {
            is_safe_id(group) && is_safe_id(calendar)
        }
        [
            "calendarGroups",
            group,
            "calendars",
            calendar,
            "events",
            event,
        ] => is_safe_id(group) && is_safe_id(calendar) && is_safe_id(event),
        _ => false,
    };
    if allowed {
        Decision::Allow
    } else {
        Decision::Deny("path not allowlisted")
    }
}

pub fn check(method: &Method, path: &str) -> Decision {
    if !matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return Decision::Deny("method not allowed");
    }
    check_path(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permits_me_mail_and_calendar_reads() {
        for path in [
            "/v1.0/me",
            "/v1.0/me/messages",
            "/v1.0/me/messages/AQMk-_=+",
            "/v1.0/me/mailFolders/inbox/messages",
            "/v1.0/me/mailFolders/AQMk_=/messages/AAMk-_=+",
            "/v1.0/me/events",
            "/v1.0/me/events/AQMk_-=+",
            "/v1.0/me/calendars/AAMk_=/events",
            "/v1.0/me/calendarGroups/group/calendars/calendar/events/event",
        ] {
            assert_eq!(check(&Method::GET, path), Decision::Allow, "{path}");
        }
    }

    #[test]
    fn denies_other_users_writes_and_unsafe_paths() {
        assert!(matches!(
            check(&Method::GET, "/v1.0/users/alice/messages"),
            Decision::Deny(_)
        ));
        assert!(matches!(
            check(&Method::POST, "/v1.0/me/sendMail"),
            Decision::Deny(_)
        ));
        assert!(matches!(
            check(&Method::GET, "/v1.0/me/messages/%2e%2e"),
            Decision::Deny(_)
        ));
        assert!(matches!(
            check(&Method::GET, "/v1.0/me/messages/id/attachments"),
            Decision::Deny(_)
        ));
    }
}
