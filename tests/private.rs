//! Visibility rules and each account's favourites.

mod common;

use app::{
    account::{self, Role, User},
    build::{Details, Visibility},
    store::builds,
};
use sqlx::SqlitePool;

/// Stores the fixture `name` as an adder uploaded by `by`, and returns its
/// id.
async fn store(db: &SqlitePool, name: &str, by: &User) -> String {
    let given = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    common::store(db, name, given, Some(by)).await
}

#[tokio::test]
async fn discovery_and_link_access_follow_visibility() {
    let db = common::database().await;
    let owner = common::sign_in(&db, "1", "steve").await;
    let other = common::sign_in(&db, "2", "alex").await;
    let admin = common::sign_in(&db, "3", "boss").await;
    let moderator = common::sign_in(&db, "4", "mod").await;
    User::set_role(&db, admin.id, Role::Admin).await.unwrap();
    User::set_role(&db, moderator.id, Role::Mod).await.unwrap();
    let admin = User::get_by_username(&db, "boss").await.unwrap().unwrap();
    let moderator = User::get_by_username(&db, "mod").await.unwrap().unwrap();

    let id = store(&db, "alpha-rca", &owner).await;
    let initial = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(initial.entry.visibility, Visibility::Public);
    for visibility in Visibility::ALL {
        builds::set_visibility(&db, &id, visibility).await.unwrap();
        let s = builds::get(&db, &id).await.unwrap().unwrap();
        let public = builds::public(&db).await.unwrap();
        assert_eq!(s.entry.visibility, visibility);
        assert_eq!(
            public.iter().any(|s| s.id == id),
            visibility == Visibility::Public
        );
        for viewer in [None, Some(&other), Some(&moderator)] {
            assert_eq!(
                account::can_view(viewer, &s),
                visibility != Visibility::Private
            );
        }
        for manager in [&owner, &admin] {
            assert!(account::can_view(Some(manager), &s));
            assert!(manager.may_edit(&s));
            assert!(manager.may_restore(&s));
            assert!(manager.may_delete(&s));
        }
        assert_eq!(moderator.may_edit(&s), visibility == Visibility::Public);
        assert_eq!(moderator.may_restore(&s), visibility == Visibility::Public);
        assert_eq!(moderator.may_delete(&s), visibility == Visibility::Public);
    }
}

#[tokio::test]
async fn a_build_can_be_private_from_its_first_insert() {
    let db = common::database().await;
    let owner = common::sign_in(&db, "1", "steve").await;
    let given = Details {
        category: "adder".to_owned(),
        visibility: Some(Visibility::Private),
        ..Details::default()
    };
    let id = common::store(&db, "alpha-rca", given, Some(&owner)).await;
    assert!(
        builds::get_viewable(&db, &id, None)
            .await
            .unwrap()
            .is_none()
    );
    let build = builds::get_viewable(&db, &id, Some(&owner))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(build.entry.visibility, Visibility::Private);
}

#[tokio::test]
async fn favourites_are_each_accounts_own() {
    let db = common::database().await;
    let steve = common::sign_in(&db, "1", "steve").await;
    let alex = common::sign_in(&db, "2", "alex").await;
    let id = store(&db, "alpha-rca", &steve).await;

    assert!(!builds::favorited(&db, alex.id, &id).await.unwrap());
    builds::set_favorite(&db, alex.id, &id, true).await.unwrap();
    // Favouriting twice keeps one.
    builds::set_favorite(&db, alex.id, &id, true).await.unwrap();
    assert!(builds::favorited(&db, alex.id, &id).await.unwrap());
    // Its cards and page count each account that favourited it once.
    assert_eq!(builds::favorite_count(&db, &id).await.unwrap(), 1);
    let s = builds::get(&db, &id).await.unwrap().unwrap();
    assert_eq!(s.entry.favorites, 1);
    assert_eq!(
        builds::favorites(&db, alex.id).await.unwrap(),
        std::slice::from_ref(&id)
    );
    assert!(builds::favorites(&db, steve.id).await.unwrap().is_empty());

    builds::set_favorite(&db, alex.id, &id, false)
        .await
        .unwrap();
    assert!(builds::favorites(&db, alex.id).await.unwrap().is_empty());

    // Deleting the build takes it out of everyone's favourites, and
    // restoring it puts it back.
    builds::set_favorite(&db, alex.id, &id, true).await.unwrap();
    assert!(builds::delete(&db, &id, steve.id).await.unwrap());
    assert!(builds::favorites(&db, alex.id).await.unwrap().is_empty());
    assert!(builds::undelete(&db, &id, steve.id).await.unwrap());
    assert_eq!(
        builds::favorites(&db, alex.id).await.unwrap(),
        std::slice::from_ref(&id)
    );
}

/// Run the upgrade against the previous schema, with real rows for both
/// values of the old Public checkbox. Existing links must keep working.
#[tokio::test]
async fn old_hidden_builds_become_unlisted_and_keep_their_ids() {
    let db = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    let mut migrations = sqlx::migrate!();
    let upgrade = 20_261_213_121_000;
    migrations
        .migrations
        .to_mut()
        .retain(|m| m.version < upgrade);
    migrations.run(&db).await.unwrap();
    sqlx::query(
        "INSERT INTO build (id, category, orientation, size_x, size_y, size_z, public)
         VALUES ('shared', 'adder', 'horz', 1, 1, 1, 0),
                ('listed', 'adder', 'horz', 1, 1, 1, 1)",
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::migrate!().run(&db).await.unwrap();
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, visibility FROM build ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(
        rows,
        [
            ("listed".to_owned(), "public".to_owned()),
            ("shared".to_owned(), "unlisted".to_owned()),
        ]
    );
}
