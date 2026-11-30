//! `rgv+ssh://[user@]host[:port]/absolute/path` locations (ADR 0010, "Locations").

use std::fmt;

use rgv_hts::SERVED_SCHEME;
use rgv_remote_protocol::message::ServerPath;
use thiserror::Error;

/// The machine a location names: what `ssh` is asked to connect to. Two locations share a
/// connection exactly when their targets are equal.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Target {
    pub user: Option<String>,
    /// A host name, an address, or an alias from `~/.ssh/config`.
    pub host: String,
    pub port: Option<u16>,
}

impl fmt::Display for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(user) = &self.user {
            write!(formatter, "{user}@")?;
        }
        if self.host.contains(':') {
            write!(formatter, "[{}]", self.host)?;
        } else {
            formatter.write_str(&self.host)?;
        }
        if let Some(port) = self.port {
            write!(formatter, ":{port}")?;
        }
        Ok(())
    }
}

/// A file on a server.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ServedLocation {
    pub target: Target,
    pub path: ServerPath,
}

impl fmt::Display for ServedLocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{SERVED_SCHEME}{}{}",
            self.target,
            self.path.display()
        )
    }
}

#[derive(Debug, Error, Eq, PartialEq)]
pub enum LocationError {
    #[error("{0} does not start with {SERVED_SCHEME}")]
    NotServed(String),
    #[error("{0} names no host")]
    MissingHost(String),
    #[error("{0} has an invalid port")]
    InvalidPort(String),
    #[error("{0} names no absolute path on the server")]
    MissingPath(String),
}

impl ServedLocation {
    /// Parses a location. The path is taken literally (no percent-decoding), so names with
    /// spaces work as they are written.
    ///
    /// # Errors
    /// When `location` is not an `rgv+ssh://` location with a host and an absolute path.
    pub fn parse(location: &str) -> Result<Self, LocationError> {
        if !rgv_hts::is_served_location(location) {
            return Err(LocationError::NotServed(location.to_owned()));
        }
        let rest = &location[SERVED_SCHEME.len()..];
        let slash = rest
            .find('/')
            .ok_or_else(|| LocationError::MissingPath(location.to_owned()))?;
        let (authority, path) = rest.split_at(slash);
        if path.len() < 2 {
            return Err(LocationError::MissingPath(location.to_owned()));
        }
        let (user, host_port) = match authority.rsplit_once('@') {
            Some((user, host_port)) if !user.is_empty() => (Some(user.to_owned()), host_port),
            Some(_) => return Err(LocationError::MissingHost(location.to_owned())),
            None => (None, authority),
        };
        let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
            let (host, after) = bracketed
                .split_once(']')
                .ok_or_else(|| LocationError::MissingHost(location.to_owned()))?;
            let port = match after.strip_prefix(':') {
                Some(port) => Some(port),
                None if after.is_empty() => None,
                None => return Err(LocationError::InvalidPort(location.to_owned())),
            };
            (host, port)
        } else {
            match host_port.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (host_port, None),
            }
        };
        if host.is_empty() {
            return Err(LocationError::MissingHost(location.to_owned()));
        }
        let port = port
            .map(|port| {
                port.parse::<u16>()
                    .ok()
                    .filter(|port| *port != 0)
                    .ok_or_else(|| LocationError::InvalidPort(location.to_owned()))
            })
            .transpose()?;
        Ok(Self {
            target: Target {
                user,
                host: host.to_owned(),
                port,
            },
            path: ServerPath::from(path),
        })
    }

    /// The location of another file on the same server.
    #[must_use]
    pub fn sibling(&self, path: ServerPath) -> Self {
        Self {
            target: self.target.clone(),
            path,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(user: Option<&str>, host: &str, port: Option<u16>) -> Target {
        Target {
            user: user.map(str::to_owned),
            host: host.to_owned(),
            port,
        }
    }

    #[test]
    fn locations_parse_into_target_and_path() {
        let location =
            ServedLocation::parse("rgv+ssh://coultoa@login006.example.org/nemo/a b/V2d1.bam")
                .unwrap();
        assert_eq!(
            location.target,
            target(Some("coultoa"), "login006.example.org", None)
        );
        assert_eq!(location.path, ServerPath::from("/nemo/a b/V2d1.bam"));
        assert_eq!(
            location.to_string(),
            "rgv+ssh://coultoa@login006.example.org/nemo/a b/V2d1.bam"
        );

        let aliased = ServedLocation::parse("rgv+ssh://cluster:2222/data/x.cram").unwrap();
        assert_eq!(aliased.target, target(None, "cluster", Some(2222)));

        let ipv6 = ServedLocation::parse("rgv+ssh://me@[::1]:22/x.bam").unwrap();
        assert_eq!(ipv6.target, target(Some("me"), "::1", Some(22)));
        assert_eq!(ipv6.to_string(), "rgv+ssh://me@[::1]:22/x.bam");
    }

    #[test]
    fn malformed_locations_are_refused() {
        for location in [
            "https://host/a.bam",
            "rgv+ssh://host",
            "rgv+ssh://host/",
            "rgv+ssh:///a.bam",
            "rgv+ssh://@host/a.bam",
            "rgv+ssh://host:0/a.bam",
            "rgv+ssh://host:ssh/a.bam",
            "rgv+ssh://[::1/a.bam",
        ] {
            assert!(ServedLocation::parse(location).is_err(), "{location}");
        }
    }
}
