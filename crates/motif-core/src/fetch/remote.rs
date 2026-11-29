//! Theme repository addresses.

use std::fmt;
use std::str::FromStr;

/// The longest address accepted, in bytes.
const MAX_LEN: usize = 512;

/// The most path segments an address may have.
const MAX_SEGMENTS: usize = 8;

/// The longest path segment accepted, in bytes.
const MAX_SEGMENT_LEN: usize = 100;

/// The address of a theme repository: an `https://` URL with a plain host
/// name and path.
///
/// An address is either a URL such as
/// `https://github.com/folke/tokyonight.nvim` or GitHub's `owner/repo`
/// shorthand. Everything that could make git reach somewhere other than the
/// host named, or log in as someone, is refused: other schemes, user names
/// and passwords, ports, IP addresses, percent-escapes, queries and
/// fragments. Path segments are limited to ASCII letters, digits, `.`, `_`
/// and `-`, and may not start with a dot.
///
/// # Examples
///
/// ```
/// use motif_core::fetch::Remote;
///
/// let remote: Remote = "bjarneo/omarchy-ash-theme".parse()?;
/// assert_eq!(remote.as_str(), "https://github.com/bjarneo/omarchy-ash-theme");
/// assert_eq!(remote.name(), "omarchy-ash-theme");
///
/// assert!("http://github.com/a/b".parse::<Remote>().is_err());
/// assert!("https://user@github.com/a/b".parse::<Remote>().is_err());
/// # Ok::<(), motif_core::fetch::RemoteError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Remote {
    url: String,
    /// Where the path starts in `url`, after the host.
    path_start: usize,
    /// Whether this is a test repository in a local folder.
    local: bool,
}

impl Remote {
    /// Parses an `https://` URL or GitHub's `owner/repo` shorthand.
    ///
    /// A trailing slash is dropped and the scheme and host are lowercased;
    /// the path is kept as given.
    ///
    /// # Errors
    ///
    /// Returns a [`RemoteError`] saying what is wrong with the address.
    pub fn parse(s: &str) -> Result<Self, RemoteError> {
        if s.len() > MAX_LEN {
            return Err(RemoteError::TooLong);
        }
        match s.split_once("://") {
            Some((scheme, rest)) => {
                if !scheme.eq_ignore_ascii_case("https") {
                    return Err(RemoteError::Scheme);
                }
                Self::from_host_and_path(rest)
            }
            None if is_shorthand(s) => Self::from_host_and_path(&format!("github.com/{s}")),
            None => Err(RemoteError::NotAnAddress),
        }
    }

    /// Reports whether `s` has the form of GitHub's `owner/repo` shorthand,
    /// so that a caller can tell it from a local path or a theme name.
    #[must_use]
    pub fn is_shorthand(s: &str) -> bool {
        is_shorthand(s)
    }

    fn from_host_and_path(rest: &str) -> Result<Self, RemoteError> {
        if rest.contains('@') {
            return Err(RemoteError::Credentials);
        }
        if rest.contains(['?', '#']) {
            return Err(RemoteError::QueryOrFragment);
        }
        let (host, path) = rest.split_once('/').ok_or(RemoteError::NoPath)?;
        if host.contains(':') {
            return Err(RemoteError::Port);
        }
        let host = host.to_ascii_lowercase();
        if !is_host_name(&host) {
            return Err(RemoteError::Host);
        }
        let path = path.strip_suffix('/').unwrap_or(path);
        if path.is_empty() {
            return Err(RemoteError::NoPath);
        }
        let segments: Vec<&str> = path.split('/').collect();
        if segments.len() > MAX_SEGMENTS || !segments.iter().all(|s| is_segment(s)) {
            return Err(RemoteError::Path);
        }
        let url = format!("https://{host}/{path}");
        Ok(Self {
            path_start: "https://".len() + host.len(),
            url,
            local: false,
        })
    }

    /// Returns the address of a repository in a local folder, for tests.
    ///
    /// Only tests can fetch from a local folder; the command line reaches
    /// nothing but `https://` addresses.
    #[cfg(test)]
    pub(crate) fn local_for_tests(dir: &std::path::Path) -> Self {
        let dir = dir.to_str().expect("a UTF-8 test path");
        let url = format!("file://{dir}");
        Self {
            path_start: "file://".len(),
            url,
            local: true,
        }
    }

    /// Reports whether this is a test repository in a local folder.
    pub(crate) fn is_local(&self) -> bool {
        self.local
    }

    /// Returns the URL, such as `https://github.com/owner/repo`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// Returns the URL's path without the leading slash, such as
    /// `owner/repo`.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.url[self.path_start + 1..]
    }

    /// Returns the repository's name: the last path segment without a
    /// `.git` suffix.
    #[must_use]
    pub fn name(&self) -> &str {
        let last = self.url.rsplit('/').next().unwrap_or_default();
        match last.strip_suffix(".git") {
            Some(stem) if !stem.is_empty() => stem,
            _ => last,
        }
    }
}

impl FromStr for Remote {
    type Err = RemoteError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.url)
    }
}

/// The error returned when an address is not one motif fetches from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RemoteError {
    /// The address is longer than motif accepts.
    #[error("the address is longer than {MAX_LEN} bytes")]
    TooLong,
    /// The address is neither a URL nor `owner/repo`.
    #[error("it is neither an https:// URL nor GitHub's owner/repo")]
    NotAnAddress,
    /// The scheme is not `https`.
    #[error("only https:// addresses are fetched")]
    Scheme,
    /// The address carries a user name or password.
    #[error("addresses with a user name or password are refused")]
    Credentials,
    /// The address names a port.
    #[error("addresses with a port are refused")]
    Port,
    /// The address has a query or a fragment.
    #[error("addresses with a query or fragment are refused")]
    QueryOrFragment,
    /// The host is not a plain DNS name.
    #[error("the host must be a plain DNS name such as github.com")]
    Host,
    /// The address has no path after the host.
    #[error("the address names no repository after the host")]
    NoPath,
    /// A path segment has characters other than letters, digits, `.`, `_`
    /// and `-`, starts with a dot, or there are too many segments.
    #[error(
        "the path may only have letters, digits, '.', '_' and '-', \
         with no segment starting with a dot"
    )]
    Path,
}

/// Reports whether `s` is `owner/repo` as GitHub allows them.
fn is_shorthand(s: &str) -> bool {
    let Some((owner, repo)) = s.split_once('/') else {
        return false;
    };
    let owner_ok = (1..=39).contains(&owner.len())
        && !owner.starts_with('-')
        && owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    owner_ok && is_segment(repo)
}

/// Reports whether `s` is a DNS name of at least two labels whose last label
/// is not numeric, which rules out IPv4 addresses.
fn is_host_name(s: &str) -> bool {
    let labels: Vec<&str> = s.split('.').collect();
    let label_ok = |l: &&str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    s.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(label_ok)
        && labels
            .last()
            .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_lowercase()))
}

/// Reports whether `s` is a plain path segment.
fn is_segment(s: &str) -> bool {
    (1..=MAX_SEGMENT_LEN).contains(&s.len())
        && !s.starts_with('.')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn accepts_plain_https_urls() {
        for (input, url, name) in [
            (
                "https://github.com/owner/omarchy-x-theme",
                "https://github.com/owner/omarchy-x-theme",
                "omarchy-x-theme",
            ),
            (
                "https://github.com/owner/omarchy-x-theme/",
                "https://github.com/owner/omarchy-x-theme",
                "omarchy-x-theme",
            ),
            (
                "HTTPS://GitHub.COM/Owner/Repo.git",
                "https://github.com/Owner/Repo.git",
                "Repo",
            ),
            (
                "https://gitlab.com/group/sub/repo",
                "https://gitlab.com/group/sub/repo",
                "repo",
            ),
            (
                "https://codeberg.org/a/tokyonight.nvim",
                "https://codeberg.org/a/tokyonight.nvim",
                "tokyonight.nvim",
            ),
        ] {
            let remote = Remote::parse(input).unwrap();
            assert_eq!(remote.as_str(), url, "{input}");
            assert_eq!(remote.name(), name, "{input}");
            assert!(!remote.is_local());
        }
        assert_eq!(
            Remote::parse("https://github.com/a/b").unwrap().path(),
            "a/b"
        );
    }

    #[test]
    fn expands_github_shorthand() {
        let remote = Remote::parse("bjarneo/omarchy-ash-theme").unwrap();
        assert_eq!(
            remote.as_str(),
            "https://github.com/bjarneo/omarchy-ash-theme"
        );
        assert!(Remote::is_shorthand("a-b/c.d_e"));
        for s in [
            "a", "a/b/c", "-a/b", "a/.b", "a/", "/b", "./b", "../b", "a b/c",
        ] {
            assert!(!Remote::is_shorthand(s), "{s}");
            assert!(Remote::parse(s).is_err(), "{s}");
        }
    }

    #[test]
    fn refuses_everything_else() {
        use RemoteError as E;
        for (input, error) in [
            ("http://github.com/a/b", E::Scheme),
            ("ssh://git@github.com/a/b", E::Scheme),
            ("git://github.com/a/b", E::Scheme),
            ("file:///etc/passwd", E::Scheme),
            ("ext::sh -c touch% /tmp/x", E::NotAnAddress),
            ("git@github.com:a/b.git", E::NotAnAddress),
            ("https://user:pw@github.com/a/b", E::Credentials),
            ("https://github.com@evil.com/a/b", E::Credentials),
            ("https://github.com:8443/a/b", E::Port),
            ("https://github.com/a/b?x=1", E::QueryOrFragment),
            ("https://github.com/a/b#main", E::QueryOrFragment),
            ("https://127.0.0.1/a/b", E::Host),
            ("https://[::1]/a/b", E::Port),
            ("https://localhost/a/b", E::Host),
            ("https://-x.com/a/b", E::Host),
            ("https://x_y.com/a/b", E::Host),
            ("https://github.com", E::NoPath),
            ("https://github.com/", E::NoPath),
            ("https://github.com/a/../b", E::Path),
            ("https://github.com/a/./b", E::Path),
            ("https://github.com/a//b", E::Path),
            ("https://github.com/a/%2e%2e", E::Path),
            ("https://github.com/a/b c", E::Path),
            ("https://github.com/a/.git", E::Path),
            ("https://github.com/a\\b", E::Path),
            ("https://github.com/a/b\n", E::Path),
            ("https://github.com/1/2/3/4/5/6/7/8/9", E::Path),
        ] {
            assert_eq!(Remote::parse(input), Err(error), "{input:?}");
        }
        let long = format!("https://github.com/a/{}", "b".repeat(MAX_LEN));
        assert_eq!(Remote::parse(&long), Err(E::TooLong));
    }

    proptest! {
        #[test]
        fn never_panics_and_only_yields_plain_https(s in "\\PC{0,80}") {
            if let Ok(remote) = Remote::parse(&s) {
                let url = remote.as_str();
                prop_assert!(url.starts_with("https://"));
                let rest = &url["https://".len()..];
                prop_assert!(!rest.contains(['@', ':', '?', '#', '%', '\\', ' ']));
                prop_assert!(!rest.split('/').any(|seg| seg.is_empty() || seg.starts_with('.')));
                prop_assert_eq!(Remote::parse(url), Ok(remote.clone()));
            }
        }

        #[test]
        fn accepts_any_valid_shorthand(
            owner in "[A-Za-z0-9][A-Za-z0-9-]{0,38}",
            repo in "[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}",
        ) {
            let remote = Remote::parse(&format!("{owner}/{repo}")).unwrap();
            prop_assert_eq!(remote.path(), format!("{owner}/{repo}"));
        }
    }
}
