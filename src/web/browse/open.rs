//! The builds whose 3D view is open to someone signed out: the first few
//! each of the largest categories lists. Any other's takes an account, as
//! the viewer is given the build's file, which a script could take for
//! every build there is.

use std::{
    cmp::Reverse,
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use sqlx::SqlitePool;
use tokio::sync::Mutex;

use crate::{
    account::User,
    build::{Build, Visibility},
    category::Category,
    screen,
    store::builds,
    web::browse::{list, query::HomeQuery},
};

/// How many categories have open builds, those listing the most.
const CATEGORIES: usize = 6;
/// How many builds of each are open.
const EACH: usize = 4;
/// How long the open builds are kept before they are chosen again, as
/// choosing them reads every build.
const KEPT: Duration = Duration::from_mins(10);

/// The open builds' ids, as last chosen, and when.
#[derive(Clone, Default)]
pub struct Open(Arc<Mutex<Option<Chosen>>>);

struct Chosen {
    ids: HashSet<String>,
    at: Instant,
}

impl Open {
    /// Whether `viewer` may see build `s`, one they may view, in 3D:
    /// anyone signed in may, and anyone else if it is open, or off the
    /// public listing, as only someone given its link finds it.
    pub(in crate::web) async fn shows(
        &self,
        db: &SqlitePool,
        viewer: Option<&User>,
        s: &Build,
    ) -> Result<bool, sqlx::Error> {
        if viewer.is_some() || s.entry.visibility != Visibility::Public {
            return Ok(true);
        }
        let mut kept = self.0.lock().await;
        if let Some(chosen) = &*kept
            && chosen.at.elapsed() < KEPT
        {
            return Ok(chosen.ids.contains(&s.id));
        }
        let ids = choose(&builds::public(db).await?);
        let shows = ids.contains(&s.id);
        *kept = Some(Chosen {
            ids,
            at: Instant::now(),
        });
        Ok(shows)
    }
}

/// The open builds of `all`, each category's in the order it lists them.
fn choose(all: &[Build]) -> HashSet<String> {
    let places = screen::places(all);
    let mut categories: Vec<Vec<Build>> = Category::all()
        .iter()
        .map(|category| {
            let query = HomeQuery::in_category(&category.name);
            let mut listed: Vec<Build> = all
                .iter()
                .filter(|s| query.picks.take(s, None))
                .cloned()
                .collect();
            list::order(&mut listed, &query.order(), &places);
            listed
        })
        .collect();
    categories.sort_by_key(|listed| Reverse(listed.len()));
    categories
        .into_iter()
        .take(CATEGORIES)
        .flat_map(|listed| listed.into_iter().take(EACH))
        .map(|s| s.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interface::Orientation;

    /// Four builds each of the six largest categories are open, and none
    /// of a smaller one.
    #[test]
    fn the_largest_categories_open_a_few_builds_each() {
        let names: Vec<String> = Category::all()
            .into_iter()
            .map(|c| c.name)
            .take(7)
            .collect();
        let mut all = Vec::new();
        for (n, category) in names.iter().enumerate() {
            for i in 0..12 - n {
                all.push(Build {
                    id: format!("{category}-{i}"),
                    ..crate::build::fixtures::schematic(
                        category,
                        Orientation::Horizontal,
                        &[],
                    )
                });
            }
        }
        let open = choose(&all);
        assert_eq!(open.len(), CATEGORIES * EACH);
        for (n, category) in names.iter().enumerate() {
            let of = (0..12 - n)
                .filter(|i| open.contains(&format!("{category}-{i}")))
                .count();
            assert_eq!(of, if n < CATEGORIES { EACH } else { 0 });
        }
    }
}
