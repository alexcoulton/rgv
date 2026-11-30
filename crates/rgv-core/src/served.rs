//! `rgv+ssh://` locations: files on a server reached over the user's own `ssh` and read there
//! by `rgv-serve` (ADR 0010). Every crate that classifies a location asks here.

/// Scheme prefix of a file on a server reached over `ssh`.
pub const SERVED_SCHEME: &str = "rgv+ssh://";

/// Whether `location` names a file on a server reached over `ssh`.
#[must_use]
pub fn is_served_location(location: &str) -> bool {
    location
        .get(..SERVED_SCHEME.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(SERVED_SCHEME))
}

/// A served location as it may be saved: everything is kept (the user name is not a secret,
/// and the path is taken literally, so it must not be re-encoded) except a password, which
/// `ssh` never takes from a location anyway.
#[must_use]
pub fn served_location_for_persistence(location: &str) -> String {
    let rest = &location[SERVED_SCHEME.len().min(location.len())..];
    let authority_end = rest.find('/').unwrap_or(rest.len());
    let (authority, path) = rest.split_at(authority_end);
    let authority = match authority.rsplit_once('@') {
        Some((user, host)) => match user.split_once(':') {
            Some((name, _password)) => format!("{name}@{host}"),
            None => authority.to_owned(),
        },
        None => authority.to_owned(),
    };
    format!("{SERVED_SCHEME}{authority}{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn served_locations_are_recognised_by_scheme() {
        assert!(is_served_location("rgv+ssh://host/data/a.bam"));
        assert!(is_served_location("RGV+SSH://user@host:2222/a.bam"));
        assert!(!is_served_location("https://host/a.bam"));
        assert!(!is_served_location("/data/rgv+ssh://a.bam"));
        assert!(!is_served_location("rgv+ssh:/"));
    }

    #[test]
    fn only_a_password_is_removed_before_saving() {
        assert_eq!(
            served_location_for_persistence("rgv+ssh://me@cluster/nemo/a b/x.bam"),
            "rgv+ssh://me@cluster/nemo/a b/x.bam"
        );
        assert_eq!(
            served_location_for_persistence("rgv+ssh://me:secret@cluster:22/x.bam"),
            "rgv+ssh://me@cluster:22/x.bam"
        );
    }

    #[test]
    fn served_sources_survive_redaction_for_sessions() {
        let source = crate::TrackSource::Remote {
            url: "rgv+ssh://coultoa@login006.example.org/nemo/project/a b/V2d1.bam".to_owned(),
        };
        assert_eq!(source.redacted_for_persistence(), source);
    }
}
