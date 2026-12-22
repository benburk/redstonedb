//! Limits on how fast one address or account may fetch what costs the site
//! most or what a scraper wants: pages with a query, which each read every
//! build; build files, by account; and the 3D viewer's copy of a build's
//! file, which anyone may fetch. A person stays well inside each; a script
//! walking every build is slowed to the rate it refills.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{LazyLock, Mutex, PoisonError},
    time::{Duration, Instant},
};

use crate::{
    account::User,
    web::{error::AppError, extractors::client_ip::ClientIp},
};
use axum::{
    extract::{FromRequestParts, MatchedPath, Request},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

/// More keys than this, and those whose buckets have refilled are
/// forgotten.
const REMEMBERED: usize = 10_000;

/// How much a key may take at once, and how often it gets one more once
/// that is spent.
#[derive(Clone, Copy)]
struct Rate {
    burst: f64,
    every: Duration,
}

/// Pages with a query, by address: filtered, sorted, and searched lists.
static QUERIES: Limiter = Limiter::new(Rate {
    burst: 60.0,
    every: Duration::from_secs(1),
});

/// Build files downloaded, by account, each file of a ZIP counted: room for
/// one ZIP of fifty builds, then thirty an hour. Downloads before 19
/// December peaked at eight a minute and sixty-two a day for one account;
/// a script took 364 builds, every one it could see, in six seconds.
static FILES: Limiter = Limiter::new(Rate {
    burst: 60.0,
    every: Duration::from_mins(2),
});

/// The 3D viewer's copies of build files, by account: a build's page
/// fetches one each time it opens or its colours change. No one viewing
/// builds in a week of the site's logs would have met this, and taking
/// every build through it takes a day.
static VIEWS: Limiter = Limiter::new(Rate {
    burst: 100.0,
    every: Duration::from_mins(5),
});

/// As [`FILES`], for an account with higher limits.
static MORE_FILES: Limiter = Limiter::new(Rate {
    burst: 200.0,
    every: Duration::from_secs(30),
});

/// As [`VIEWS`], for an account with higher limits.
static MORE_VIEWS: Limiter = Limiter::new(Rate {
    burst: 300.0,
    every: Duration::from_mins(1),
});

/// The viewer's copies for someone signed out, of the few builds open to
/// them, by network, so a script can't spread across one network's
/// addresses.
static OPEN_VIEWS: Limiter = Limiter::new(Rate {
    burst: 30.0,
    every: Duration::from_secs(20),
});

/// One rate, and each key's allowance under it.
struct Limiter {
    rate: Rate,
    buckets: LazyLock<Mutex<Buckets>>,
}

impl Limiter {
    const fn new(rate: Rate) -> Self {
        Self {
            rate,
            buckets: LazyLock::new(Mutex::default),
        }
    }

    /// Takes `n` from `key`'s allowance now, or else says how long until it
    /// has them.
    fn take(&self, key: &str, n: f64) -> Result<(), Duration> {
        self.buckets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(key, n, self.rate, Instant::now())
    }
}

/// An allowance: what it has left, as of when.
#[derive(Clone, Copy)]
struct Bucket {
    left: f64,
    at: Instant,
}

/// Each key's allowance.
#[derive(Default)]
struct Buckets(HashMap<String, Bucket>);

impl Buckets {
    /// Takes `n` from `key`'s allowance at `now`, or else says how long
    /// until it has them. More than a burst is never had.
    fn take(
        &mut self,
        key: &str,
        n: f64,
        rate: Rate,
        now: Instant,
    ) -> Result<(), Duration> {
        if self.0.len() >= REMEMBERED {
            self.0.retain(|_, b| refilled(*b, rate, now) < rate.burst);
        }
        let bucket = self.0.entry(key.to_owned()).or_insert(Bucket {
            left: rate.burst,
            at: now,
        });
        let left = refilled(*bucket, rate, now);
        if left >= n {
            *bucket = Bucket {
                left: left - n,
                at: now,
            };
            Ok(())
        } else {
            Err(rate.every.mul_f64(n.min(rate.burst) - left))
        }
    }
}

/// What `bucket` holds at `now`, refilled at `rate` since it was last taken
/// from.
fn refilled(bucket: Bucket, rate: Rate, now: Instant) -> f64 {
    let since = now.saturating_duration_since(bucket.at);
    (bucket.left + since.as_secs_f64() / rate.every.as_secs_f64())
        .min(rate.burst)
}

/// The network an address is one of: its /24, or for IPv6 its /64, which
/// one home or server is given.
fn network(ip: &str) -> String {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => {
            let [a, b, c, _] = v4.octets();
            format!("{a}.{b}.{c}.0/24")
        }
        Ok(IpAddr::V6(v6)) => {
            let s = v6.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        Err(_) => ip.to_owned(),
    }
}

/// Takes `files` build files from `account`'s allowance, or refuses them
/// with a 429.
pub(crate) fn files(account: &User, files: usize) -> Result<(), AppError> {
    let limiter = if account.has_higher_limits() {
        &MORE_FILES
    } else {
        &FILES
    };
    #[allow(clippy::cast_precision_loss)]
    limiter
        .take(&account.id.to_string(), files as f64)
        .map_err(AppError::TooManyRequests)
}

/// Takes one of the 3D viewer's copies from `account`'s allowance, or with
/// none from the allowance of `ip`'s network, or refuses it with a 429.
/// A request with neither, which came another way than through the proxy,
/// isn't limited.
pub(crate) fn preview(
    account: Option<&User>,
    ip: Option<&str>,
) -> Result<(), AppError> {
    match (account, ip) {
        (Some(account), _) => if account.has_higher_limits() {
            &MORE_VIEWS
        } else {
            &VIEWS
        }
        .take(&account.id.to_string(), 1.0),
        (None, Some(ip)) => OPEN_VIEWS.take(&network(ip), 1.0),
        (None, None) => Ok(()),
    }
    .map_err(AppError::TooManyRequests)
}

/// Answers 429 to an address past its allowance of pages with a query.
/// Requests that came another way than through the proxy, with no
/// address, aren't limited.
pub(crate) async fn queries(request: Request, next: Next) -> Response {
    // A single listing can revalidate dozens of versioned images, and a
    // build's files have allowances of their own. Match only those routes,
    // leaving all other queries limited.
    if request.uri().query().is_none_or(str::is_empty)
        || matches!(
            request
                .extensions()
                .get::<MatchedPath>()
                .map(MatchedPath::as_str),
            Some(
                "/schematics/{id}/thumbnail.webp"
                    | "/schematics/{id}/thumbnail.png"
                    | "/schematics/{id}/download"
                    | "/schematics/{id}/diff/{side}"
            )
        )
    {
        return next.run(request).await;
    }
    let (mut parts, body) = request.into_parts();
    let Ok(ClientIp(ip)) = ClientIp::from_request_parts(&mut parts, &()).await;
    let request = Request::from_parts(parts, body);
    let Some(ip) = ip else {
        return next.run(request).await;
    };
    match QUERIES.take(&ip, 1.0) {
        Ok(()) => next.run(request).await,
        Err(wait) => too_many(wait),
    }
}

/// A 429, saying how many seconds to wait.
pub(crate) fn too_many(wait: Duration) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, wait.as_secs().max(1).to_string())],
        "Too many requests. If you want many of the builds, please don't \
         scrape them: message @embizone on Discord and ask for a dump. See \
         https://redstonedb.com/about/scraping",
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: Rate = Rate {
        burst: 60.0,
        every: Duration::from_secs(1),
    };

    /// A key spends its burst, then gets one more each `every`; a key of
    /// its own is unaffected.
    #[test]
    fn a_key_waits_once_its_burst_is_spent() {
        let mut buckets = Buckets::default();
        let start = Instant::now();
        for _ in 0..60 {
            assert!(buckets.take("203.0.113.9", 1.0, RATE, start).is_ok());
        }
        assert_eq!(
            buckets.take("203.0.113.9", 1.0, RATE, start),
            Err(RATE.every)
        );
        assert!(buckets.take("198.51.100.1", 1.0, RATE, start).is_ok());
        let later = start + RATE.every;
        assert!(buckets.take("203.0.113.9", 1.0, RATE, later).is_ok());
        assert!(buckets.take("203.0.113.9", 1.0, RATE, later).is_err());
    }

    /// Taking many at once, as a ZIP does, is refused whole when they
    /// aren't all there, and leaves the allowance as it was.
    #[test]
    fn many_at_once_are_taken_whole_or_not_at_all() {
        let mut buckets = Buckets::default();
        let start = Instant::now();
        assert!(buckets.take("a", 50.0, RATE, start).is_ok());
        assert_eq!(buckets.take("a", 50.0, RATE, start), Err(RATE.every * 40));
        assert!(buckets.take("a", 10.0, RATE, start).is_ok());
        assert!(buckets.take("a", 1.0, RATE, start).is_err());
    }

    /// Addresses of one network share an allowance; IPv6 by its /64.
    #[test]
    fn addresses_are_grouped_by_network() {
        assert_eq!(network("90.96.181.72"), "90.96.181.0/24");
        assert_eq!(network("90.96.181.73"), "90.96.181.0/24");
        assert_eq!(network("2001:db8:1:2:aaaa::1"), "2001:db8:1:2::/64");
    }
}
