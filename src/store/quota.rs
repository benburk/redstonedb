//! How many different builds an account may take in a day and in a month,
//! so that copying every build takes one account months, and asking for a
//! dump is the easier way. A build counts once, when it is first taken in
//! the month, so taking it again costs nothing, and an account's own
//! uploads never count. Admins are told of an account nearing its day's.

use std::{collections::HashMap, time::Duration};

use sqlx::{SqliteConnection, SqlitePool};
use time::OffsetDateTime;

use crate::account::{Role, User};

const DAY: i64 = 24 * 60 * 60;
const MONTH: i64 = 30 * DAY;

/// A way of taking a build's file, each with a quota of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// Downloading it, or sending it to Schemati.
    Download,
    /// Seeing it in 3D, for which the browser is given the file. People
    /// look at more builds than they download.
    View,
}

/// How many different builds may be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quota {
    pub day: usize,
    pub month: usize,
}

/// `user`'s quota at `now`, in seconds since 1970; none for an admin.
/// Before these, the most an account but a scraper's had downloaded was 34
/// builds in a month, and the most anyone had seen in 3D was 86 in a week.
fn quota(user: &User, way: Way, now: i64) -> Option<Quota> {
    let (day, month) = match way {
        _ if user.role >= Role::Admin => return None,
        Way::Download if user.has_higher_limits() => (200, 500),
        Way::View if user.has_higher_limits() => (300, 1000),
        // Making another account is the way round a quota, so one Discord
        // made lately gets less.
        Way::Download if new_to_discord(user, now) => (20, 100),
        Way::View if new_to_discord(user, now) => (20, 250),
        Way::Download => (50, 100),
        Way::View => (60, 250),
    };
    Some(Quota { day, month })
}

/// Whether the Discord account behind `user` was made within the month, as
/// its ID says: its upper bits are milliseconds since 2015.
fn new_to_discord(user: &User, now: i64) -> bool {
    const DISCORD_EPOCH: u64 = 1_420_070_400_000;
    user.discord_id.parse::<u64>().is_ok_and(|id| {
        let made = ((id >> 22) + DISCORD_EPOCH) / 1000;
        i64::try_from(made).is_ok_and(|made| now - made < MONTH)
    })
}

/// A refusal: what was asked for goes past `quota`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spent {
    pub way: Way,
    pub quota: Quota,
    /// How long until there is room for it; `None` when there never is, as
    /// for more builds at once than a day's.
    pub wait: Option<Duration>,
}

impl Spent {
    /// What happened and what to do, in sentences.
    pub fn message(self) -> String {
        let Quota { day, month } = self.quota;
        let doing = match self.way {
            Way::Download => "download",
            Way::View => "see in 3D",
        };
        let next = match self.wait {
            None => format!("Choose at most {day} at once."),
            Some(wait) => {
                let hours = wait.as_secs().div_ceil(60 * 60);
                match hours {
                    0 | 1 => "Try again within the hour.".to_owned(),
                    2..=48 => format!("Try again in {hours} hours."),
                    _ => {
                        format!("Try again in {} days.", hours.div_ceil(24))
                    }
                }
            }
        };
        format!(
            "Your account can {doing} up to {day} different builds a day and \
             {month} a month. {next} For more, message @embizone on Discord \
             and ask for a dump or a higher limit."
        )
    }
}

/// Lets `user` take the builds `ids`, or refuses them all if they go past
/// the quota. A view is counted here; a download once it is logged, so the
/// caller lets the account start no other until then.
pub async fn take(
    db: &SqlitePool,
    user: &User,
    way: Way,
    ids: &[&str],
) -> Result<Result<(), Spent>, sqlx::Error> {
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let Some(quota) = quota(user, way, now) else {
        return Ok(Ok(()));
    };
    let mut tx = db.begin_with("BEGIN IMMEDIATE").await?;
    let taken = taken(&mut tx, user, way, now - MONTH).await?;
    let mut new = Vec::new();
    for &id in ids {
        if !taken.contains_key(id) && !uploaded(&mut tx, user, id).await? {
            new.push(id);
        }
    }
    if new.is_empty() {
        return Ok(Ok(()));
    }
    let times: Vec<i64> = taken.into_values().collect();
    if let Err(wait) = room(quota, times.clone(), new.len(), now) {
        return Ok(Err(Spent { way, quota, wait }));
    }
    if way == Way::View {
        sqlx::query(
            "DELETE FROM build_view
             WHERE user_id = ? AND unixepoch(at) <= ?",
        )
        .bind(user.id)
        .bind(now - MONTH)
        .execute(&mut *tx)
        .await?;
        for id in &new {
            sqlx::query(
                "INSERT INTO build_view (user_id, build_id) VALUES (?, ?)",
            )
            .bind(user.id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
    }
    let before = times.iter().filter(|&&at| at > now - DAY).count();
    let after = before + new.len();
    if after * 5 >= quota.day * 4 {
        tell_admins(&mut tx, user, way, after, quota).await?;
    }
    tx.commit().await?;
    Ok(Ok(()))
}

/// The builds `user` has taken since `since`, but those they uploaded,
/// each with when they first did.
async fn taken(
    db: &mut SqliteConnection,
    user: &User,
    way: Way,
    since: i64,
) -> Result<HashMap<String, i64>, sqlx::Error> {
    let query = match way {
        Way::Download => {
            "SELECT t.build_id, min(unixepoch(t.at)) FROM download t
             JOIN build b ON b.id = t.build_id
             WHERE t.user_id = ?1 AND b.uploaded_by IS NOT ?1
                AND t.at > strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch')
             GROUP BY t.build_id"
        }
        Way::View => {
            "SELECT t.build_id, unixepoch(t.at) FROM build_view t
             JOIN build b ON b.id = t.build_id
             WHERE t.user_id = ?1 AND b.uploaded_by IS NOT ?1
                AND t.at > strftime('%Y-%m-%dT%H:%M:%SZ', ?2, 'unixepoch')"
        }
    };
    let rows: Vec<(String, i64)> = sqlx::query_as(query)
        .bind(user.id)
        .bind(since)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().collect())
}

async fn uploaded(
    db: &mut SqliteConnection,
    user: &User,
    id: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM build WHERE id = ? AND uploaded_by = ?)",
    )
    .bind(id)
    .bind(user.id)
    .fetch_one(db)
    .await
}

/// Whether `quota` has room for `new` more builds at `now`, beside those
/// first taken at `times`, all within the month; or else how long until it
/// does, if ever.
fn room(
    quota: Quota,
    mut times: Vec<i64>,
    new: usize,
    now: i64,
) -> Result<(), Option<Duration>> {
    times.sort_unstable();
    let mut wait = 0;
    for (span, most) in [(DAY, quota.day), (MONTH, quota.month)] {
        let Some(kept) = most.checked_sub(new) else {
            return Err(None);
        };
        let within = &times[times.partition_point(|&at| at <= now - span)..];
        // Room comes as the oldest leave the span, down to those kept.
        if let Some(last) = within.len().checked_sub(kept + 1) {
            wait = wait.max(within[last] + span - now);
        }
    }
    match u64::try_from(wait) {
        Ok(0) | Err(_) => Ok(()),
        Ok(wait) => Err(Some(Duration::from_secs(wait))),
    }
}

/// Sends every admin a notice that `user` has taken `count` builds in a
/// day, unless one was sent of them within the day.
async fn tell_admins(
    db: &mut SqliteConnection,
    user: &User,
    way: Way,
    count: usize,
    quota: Quota,
) -> Result<(), sqlx::Error> {
    let done = match way {
        Way::Download => "downloaded",
        Way::View => "opened in 3D",
    };
    let reason = format!(
        "@{} {done} {count} different builds within a day, of the {} their \
         account may.",
        user.username, quota.day
    );
    sqlx::query(
        "INSERT INTO moderation_notice (recipient_id, actor_id, kind, reason)
         SELECT id, ?1, 'many_builds', ?2 FROM user
         WHERE role = 'admin' AND NOT EXISTS (
            SELECT 1 FROM moderation_notice
            WHERE kind = 'many_builds' AND actor_id = ?1
                AND at > strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day'))",
    )
    .bind(user.id)
    .bind(reason)
    .execute(db)
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Quota = Quota { day: 3, month: 5 };
    const NOW: i64 = 100 * DAY;

    /// A refusal until `secs` from now.
    fn wait(secs: i64) -> Result<(), Option<Duration>> {
        Err(Some(Duration::from_secs(secs.unsigned_abs())))
    }

    #[test]
    fn room_comes_back_as_builds_leave_the_day() {
        let today = vec![NOW - 10, NOW - 60, NOW - 30];
        assert_eq!(room(SMALL, today[..2].to_vec(), 1, NOW), Ok(()));
        assert_eq!(room(SMALL, today.clone(), 1, NOW), wait(DAY - 60));
        assert_eq!(room(SMALL, today, 2, NOW), wait(DAY - 30));
    }

    #[test]
    fn a_month_fills_though_each_day_has_room() {
        let times: Vec<i64> = (2..7).map(|day| NOW - day * DAY).collect();
        assert_eq!(room(SMALL, times[..4].to_vec(), 1, NOW), Ok(()));
        assert_eq!(room(SMALL, times, 1, NOW), wait(24 * DAY));
    }

    #[test]
    fn more_at_once_than_a_day_never_fits() {
        assert_eq!(room(SMALL, Vec::new(), 3, NOW), Ok(()));
        assert_eq!(room(SMALL, Vec::new(), 4, NOW), Err(None));
    }
}
