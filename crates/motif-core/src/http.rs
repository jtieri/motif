//! Downloading small files over HTTPS.

use std::io::Read;
use std::net::SocketAddr;
use std::time::Duration;

use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// How long a whole request may take, redirects included.
const TIMEOUT: Duration = Duration::from_secs(60);

/// How long connecting may take. ureq tries a host's addresses in turn and
/// gives each half the time of the one before.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The error returned when a download fails.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HttpError {
    /// The response was larger than the limit.
    #[error("the response is larger than {limit} bytes")]
    TooLarge {
        /// The limit.
        limit: u64,
    },
    /// The request failed or the server answered with an error.
    #[error(transparent)]
    Request(ureq::Error),
}

/// Downloads `url` into memory, refusing a response of more than `limit`
/// bytes. See [`agent`] for how.
pub(crate) fn get(url: &str, limit: u64) -> Result<Vec<u8>, HttpError> {
    let mut response = agent().get(url).call().map_err(HttpError::Request)?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|err| match err {
            ureq::Error::BodyExceedsLimit(_) => HttpError::TooLarge { limit },
            other => HttpError::Request(other),
        })
}

/// Downloads at most the first `len` bytes of `url`, as [`get`] does, and
/// returns them with the size of the whole file when the server says it.
///
/// The server is asked for that range alone; one that ignores the request
/// and sends the whole file is read no further than `len` bytes.
pub(crate) fn get_prefix(url: &str, len: u64) -> Result<(Vec<u8>, Option<u64>), HttpError> {
    let last = len.saturating_sub(1);
    let mut response = agent()
        .get(url)
        .header("Range", format!("bytes=0-{last}"))
        .call()
        .map_err(HttpError::Request)?;
    let header = |name| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let total = if response.status() == 206 {
        header("content-range").as_deref().and_then(range_total)
    } else {
        header("content-length").and_then(|v| v.trim().parse().ok())
    };
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(len)
        .read_to_end(&mut bytes)
        .map_err(|err| HttpError::Request(ureq::Error::Io(err)))?;
    Ok((bytes, total))
}

/// Returns the size of the whole file from a `Content-Range` header such
/// as `bytes 0-65535/1048576`.
fn range_total(value: &str) -> Option<u64> {
    let (unit, rest) = value.trim().split_once(' ')?;
    let (_, total) = rest.split_once('/')?;
    if unit != "bytes" {
        return None;
    }
    total.parse().ok()
}

/// Returns the agent every request is made with: HTTPS only, redirects
/// included, through rustls with Mozilla's root certificates, naming motif
/// and its version as the user agent and nothing else about the user.
fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(TIMEOUT))
        .timeout_connect(Some(CONNECT_TIMEOUT))
        .max_redirects(3)
        .user_agent(concat!("motif/", env!("CARGO_PKG_VERSION")))
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::new(), Interleaved::default())
}

/// Resolves host names as the system does, then alternates IPv6 and IPv4
/// addresses, as RFC 8305 recommends.
///
/// ureq tries addresses one at a time, giving the first half the connect
/// time. The system lists every IPv6 address before any IPv4 one, so on a
/// network whose IPv6 does not work the IPv4 addresses would get almost no
/// time at all.
#[derive(Debug, Default)]
struct Interleaved(DefaultResolver);

impl Resolver for Interleaved {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let resolved = self.0.resolve(uri, config, timeout)?;
        let mut addrs = self.empty();
        for addr in interleave(&resolved) {
            addrs.push(addr);
        }
        Ok(addrs)
    }
}

/// Alternates the address families, starting with the family of the first
/// address and keeping the order within each.
fn interleave(addrs: &[SocketAddr]) -> Vec<SocketAddr> {
    let Some(first) = addrs.first() else {
        return Vec::new();
    };
    let (mut same, mut other): (Vec<SocketAddr>, Vec<SocketAddr>) =
        addrs.iter().partition(|a| a.is_ipv6() == first.is_ipv6());
    same.reverse();
    other.reverse();
    let mut out = Vec::with_capacity(addrs.len());
    while !same.is_empty() || !other.is_empty() {
        out.extend(same.pop());
        out.extend(other.pop());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_size_from_a_content_range() {
        assert_eq!(range_total("bytes 0-65535/1048576"), Some(1_048_576));
        assert_eq!(range_total("bytes 0-9/*"), None);
        assert_eq!(range_total("items 0-9/10"), None);
        assert_eq!(range_total("bytes 0-9"), None);
    }

    #[test]
    fn alternates_address_families() {
        let addrs: Vec<SocketAddr> = [
            "[::1]:443",
            "[::2]:443",
            "[::3]:443",
            "1.0.0.1:443",
            "1.0.0.2:443",
        ]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();
        let order: Vec<String> = interleave(&addrs).iter().map(ToString::to_string).collect();
        assert_eq!(
            order,
            [
                "[::1]:443",
                "1.0.0.1:443",
                "[::2]:443",
                "1.0.0.2:443",
                "[::3]:443"
            ]
        );
        assert_eq!(interleave(&[]), Vec::<SocketAddr>::new());
    }
}
