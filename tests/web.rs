//! Who may reach which page, asked of the site as a browser asks it: a
//! visitor signed out is sent to log in, an account is refused another's
//! build, and a private build is no build at all to anyone but its
//! uploader and admins.

mod common;

use std::{
    io::{Cursor, Read as _},
    sync::Arc,
};

use app::{
    account::{Role, User},
    build::{Details, Visibility},
    store::{
        activity::{self, Filter, Kind},
        builds,
        sessions::{Session, now_micros},
        versions::{self, Replacing},
    },
    thumbnail::Thumbnails,
    web::{self, app_state::AppState},
};
use reqwest::{StatusCode, header};
use sqlx::SqlitePool;
use uuid::Uuid;

/// The site, served on a free port of its own, and a client that leaves
/// redirects for the test to see.
struct Site {
    base: String,
    client: reqwest::Client,
    db: SqlitePool,
    thumbnails: Arc<Thumbnails>,
}

impl Site {
    async fn start() -> Self {
        Self::with_key(None).await
    }

    async fn with_key(key: Option<String>) -> Self {
        let db = common::database().await;
        let http = reqwest::Client::new();
        let state = AppState {
            db: db.clone(),
            listed: builds::Listed::default(),
            discord: None,
            thumbnails: Arc::new(Thumbnails::new(http.clone())),
            http,
            analyses: Arc::default(),
            open: app::web::app_state::Open::default(),
            turns: app::web::app_state::Turns::default(),
        };
        let thumbnails = Arc::clone(&state.thumbnails);
        let app = web::router(state.clone(), key)
            .merge(web::assets::static_router())
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a free port");
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await });
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        Site {
            base,
            client,
            db,
            thumbnails,
        }
    }

    /// A session for `user`, as the cookie a browser would send.
    async fn session(&self, user: &User) -> String {
        let session = Session {
            id: Uuid::new_v4(),
            user_id: user.id,
            expires_at: now_micros() + 3_600_000_000,
        };
        Session::insert(&self.db, &session).await.unwrap();
        format!("session_id={}", session.id)
    }

    /// Sends `method` to `path`, as `cookie`'s account if one is given.
    async fn ask(
        &self,
        method: reqwest::Method,
        path: &str,
        cookie: Option<&str>,
    ) -> reqwest::Response {
        let mut request =
            self.client.request(method, format!("{}{path}", self.base));
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        request.send().await.expect("the site answers")
    }

    /// Deletes build `id` as `cookie`'s account, as its page's form does.
    async fn delete(&self, id: &str, cookie: &str) -> reqwest::Response {
        self.client
            .post(format!("{}/schematics/{id}/delete", self.base))
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body("next=")
            .send()
            .await
            .expect("the site answers")
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> reqwest::Response {
        self.ask(reqwest::Method::GET, path, cookie).await
    }

    async fn form(
        &self,
        path: &str,
        cookie: &str,
        body: &str,
    ) -> reqwest::Response {
        self.client
            .post(format!("{}{path}", self.base))
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(body.to_owned())
            .send()
            .await
            .unwrap()
    }

    async fn multipart(
        &self,
        path: &str,
        cookie: &str,
        fields: &[(&str, &str)],
    ) -> reqwest::Response {
        use std::fmt::Write as _;
        let boundary = "redstonedb-test";
        let mut body = String::new();
        for (name, value) in fields {
            write!(
                body,
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
            )
            .unwrap();
        }
        write!(body, "--{boundary}--\r\n").unwrap();
        self.client
            .post(format!("{}{path}", self.base))
            .header(header::COOKIE, cookie)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .unwrap()
    }

    /// An adder uploaded by `by`.
    async fn adder(&self, by: &User) -> String {
        let given = Details {
            category: "adder".to_owned(),
            ..Details::default()
        };
        common::store(&self.db, "alpha-rca", given, Some(by)).await
    }
}

#[tokio::test]
async fn only_staff_can_review_visible_reports_and_the_first_decision_stands() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "owner").await;
    let mod_user = common::sign_in(&site.db, "2", "alex").await;
    let admin = common::sign_in(&site.db, "3", "admin").await;
    let reporter = common::sign_in(&site.db, "4", "steve").await;
    User::set_role(&site.db, mod_user.id, Role::Mod)
        .await
        .unwrap();
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let mods = site.session(&mod_user).await;
    let admins = site.session(&admin).await;
    let owners = site.session(&owner).await;
    let id = site.adder(&owner).await;
    for (by, reason) in [(reporter.id, "metadata"), (owner.id, "credit")] {
        sqlx::query("INSERT INTO build_report(build_id,reporter,reason,details,created_at) VALUES(?,?,?,'Needs <review>','2026-12-10T12:00:00Z')")
            .bind(&id).bind(by).bind(reason).execute(&site.db).await.unwrap();
    }
    let action = "/reports/1";
    assert_eq!(
        site.get("/reports", Some(&owners)).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        site.form(action, &owners, "status=resolved").await.status(),
        StatusCode::FORBIDDEN
    );
    let response = site.get("/reports", Some(&mods)).await;
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, no-store"
    );
    let list = response.text().await.unwrap();
    assert!(list.contains("2 matching reports"));
    assert_eq!(list.matches("Edit build").count(), 1);
    assert!(list.contains("Needs &lt;review&gt;"));
    let query =
        "/reports?reason=metadata&reporter=Steve&from=2026-12-10&to=2026-12-10";
    let filtered = site.get(query, Some(&mods)).await.text().await.unwrap();
    assert!(filtered.contains("1 matching report"));
    assert!(!filtered.contains("/reports/2?"));
    for visibility in [Visibility::Private, Visibility::Unlisted] {
        builds::set_visibility(&site.db, &id, visibility)
            .await
            .unwrap();
        let hidden = site
            .get("/reports", Some(&mods))
            .await
            .text()
            .await
            .unwrap();
        assert!(hidden.contains("No matching reports"));
        assert!(!hidden.contains(&id));
        assert!(!hidden.contains("Needs"));
        assert_eq!(
            site.form(action, &mods, "status=resolved").await.status(),
            StatusCode::NOT_FOUND
        );
        let visible = site
            .get("/reports", Some(&admins))
            .await
            .text()
            .await
            .unwrap();
        assert!(visible.contains("2 matching reports"));
    }
    assert_eq!(
        site.form(
            action,
            &admins,
            "status=dismissed&message=+Width+is+%3Cright%3E+"
        )
        .await
        .status(),
        StatusCode::SEE_OTHER
    );
    builds::set_visibility(&site.db, &id, Visibility::Public)
        .await
        .unwrap();
    assert_eq!(
        site.form(action, &mods, "status=resolved").await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        site.form("/reports/2", &mods, "status=resolved")
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    let reviewed = site
        .get("/reports?status=dismissed", Some(&mods))
        .await
        .text()
        .await
        .unwrap();
    assert!(reviewed.contains("Reviewed by admin"));
    assert!(reviewed.contains("1 matching report"));
    assert!(reviewed.contains(">Width is &lt;right&gt;<"));
}

#[tokio::test]
async fn the_log_lists_reports_and_their_reviews_as_the_queue_shows_them() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "owner").await;
    let mod_user = common::sign_in(&site.db, "2", "alex").await;
    let admin = common::sign_in(&site.db, "3", "admin").await;
    for (user, role) in [(&mod_user, Role::Mod), (&admin, Role::Admin)] {
        User::set_role(&site.db, user.id, role).await.unwrap();
    }
    let mods = site.session(&mod_user).await;
    let admins = site.session(&admin).await;
    let id = site.adder(&owner).await;
    let path = format!("/schematics/{id}/report");
    for (cookie, reason) in [(&mods, "metadata"), (&admins, "credit")] {
        let body = format!("reason={reason}&details=Please+check.");
        let sent = site.form(&path, cookie, &body).await;
        assert_eq!(sent.status(), StatusCode::OK);
    }
    for (report, cookie, body) in [
        (1, &admins, "status=dismissed&message=Width+is+%3Cright%3E"),
        (2, &mods, "status=resolved"),
    ] {
        let sent = site.form(&format!("/reports/{report}"), cookie, body).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
    }

    // The log lists both reports and both reviews, in words and by filter.
    for path in ["/log", "/log?show=reports"] {
        let log = site.get(path, Some(&mods)).await.text().await.unwrap();
        assert_eq!(log.matches(" reported ").count(), 2, "{path}");
        assert_eq!(log.matches(" dismissed a report on ").count(), 1);
        assert_eq!(log.matches(" resolved a report on ").count(), 1);
        assert!(log.contains("Incorrect metadata"));
        assert!(log.contains(">Width is &lt;right&gt;<"));
    }
    let by_admin = site
        .get("/log?show=reports&user=admin&from=2020-01-01", Some(&mods))
        .await
        .text()
        .await
        .unwrap();
    assert!(by_admin.contains("2 matching events"));

    // Reports on a hidden build stay out of a moderator's log, as they do
    // out of the queue, even where the moderator uploaded it.
    sqlx::query("UPDATE build SET uploaded_by = ? WHERE id = ?")
        .bind(mod_user.id)
        .bind(&id)
        .execute(&site.db)
        .await
        .unwrap();
    builds::set_visibility(&site.db, &id, Visibility::Private)
        .await
        .unwrap();
    for (cookie, events) in [(&mods, 0), (&admins, 4)] {
        let log = site
            .get("/log?show=reports", Some(cookie))
            .await
            .text()
            .await
            .unwrap();
        assert!(log.contains(&format!("{events} matching events")));
    }
}

/// Where a redirect sends the browser.
fn location(response: &reqwest::Response) -> &str {
    response
        .headers()
        .get(header::LOCATION)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

async fn zip_download(
    site: &Site,
    cookie: Option<&str>,
    form: String,
) -> reqwest::Response {
    let mut request = site
        .client
        .post(format!("{}/builds/download", site.base))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn a_zip_download_contains_and_counts_each_current_file_once() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let given = Details {
        category: "other".to_owned(),
        name: Some("Circuit".to_owned()),
        ..Details::default()
    };
    let first =
        common::store(&site.db, "alpha-rca", given.clone(), Some(&owner)).await;
    let second =
        common::store(&site.db, "alpha-cla", given, Some(&owner)).await;
    builds::set_visibility(&site.db, &second, Visibility::Unlisted)
        .await
        .unwrap();
    second_version(&site.db, &first).await;

    let cookie = site.session(&other).await;
    let response = zip_download(
        &site,
        Some(&cookie),
        format!("id={first}&id={second}&id={first}"),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/zip");
    assert_eq!(
        response.headers()[header::CONTENT_DISPOSITION],
        "attachment; filename=\"RedstoneDB.zip\""
    );

    let data = response.bytes().await.unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).unwrap();
    assert_eq!(zip.len(), 2);
    for (index, (id, version, filename)) in [
        (&first, 2, "Circuit.schem"),
        (&second, 1, "Circuit_2.schem"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut contents = Vec::new();
        {
            let mut member = zip.by_index(index).unwrap();
            assert_eq!(member.name(), filename);
            member.read_to_end(&mut contents).unwrap();
        }
        let stored = app::store::versions::data(&site.db, id, version)
            .await
            .unwrap()
            .unwrap();
        let stored = app::schem::dust::complete(&stored).unwrap();
        assert_eq!(contents, app::schem::lines::without(&stored).unwrap());
        let build = builds::get(&site.db, id).await.unwrap().unwrap();
        assert_eq!(build.entry.downloads, 1);
        assert_eq!(
            downloads(&site.db, id).await,
            [(Some(other.id), version, "file".to_owned())]
        );
    }
}

#[tokio::test]
async fn a_zip_with_any_inaccessible_build_is_refused_without_counting() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let moderator = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    let public = site.adder(&owner).await;
    let private = common::store(
        &site.db,
        "alpha-cla",
        Details {
            category: "adder".to_owned(),
            ..Details::default()
        },
        Some(&owner),
    )
    .await;
    builds::set_visibility(&site.db, &private, Visibility::Private)
        .await
        .unwrap();

    let response = zip_download(&site, None, format!("id={public}")).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/sessions/new");

    let cookie = site.session(&moderator).await;
    for id in [private.as_str(), "missing"] {
        let response =
            zip_download(&site, Some(&cookie), format!("id={public}&id={id}"))
                .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    for form in [
        String::new(),
        (0..51)
            .map(|n| format!("id={n}"))
            .collect::<Vec<_>>()
            .join("&"),
    ] {
        let response = zip_download(&site, Some(&cookie), form).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
    let response = zip_download(&site, Some(&cookie), "id=".repeat(8192)).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert!(downloads(&site.db, &public).await.is_empty());
    assert!(downloads(&site.db, &private).await.is_empty());
    let build = builds::get(&site.db, &public).await.unwrap().unwrap();
    assert_eq!(build.entry.downloads, 0);

    let cookie = site.session(&owner).await;
    let response =
        zip_download(&site, Some(&cookie), format!("id={public}&id={private}"))
            .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn a_visitor_signed_out_is_sent_to_log_in_to_upload_or_edit() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    for path in [
        "/upload".to_owned(),
        "/settings".to_owned(),
        format!("/schematics/{id}/edit"),
        format!("/schematics/{id}/versions/new"),
        format!("/schematics/{id}/download"),
        format!("/schematics/{id}/download?colours=original"),
        format!("/schematics/{id}/versions/1/download"),
    ] {
        let response = site.get(&path, None).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER, "{path}");
        assert_eq!(location(&response), "/sessions/new", "{path}");
    }
}

#[tokio::test]
async fn staff_can_restrict_and_restore_an_accounts_upload_access() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let staff = common::sign_in(&site.db, "2", "alex").await;
    let admin = common::sign_in(&site.db, "3", "herobrine").await;
    User::set_role(&site.db, staff.id, Role::Mod).await.unwrap();
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let owners = site.session(&owner).await;
    let staff_cookie = site.session(&staff).await;
    let admin_cookie = site.session(&admin).await;
    let action = format!("/users/{}/upload-restriction", owner.id);
    let profile = site.get("/users/steve", Some(&staff_cookie)).await;
    assert!(profile.text().await.unwrap().contains(&action));
    let profile = site.get("/users/steve", Some(&owners)).await;
    assert!(!profile.text().await.unwrap().contains(&action));
    let restrict =
        "action=restrict&reason=Repeated+unverified+generated+builds";
    assert_eq!(
        site.form(&action, &owners, restrict).await.status(),
        StatusCode::FORBIDDEN
    );
    let peer = format!("/users/{}/upload-restriction", staff.id);
    let superior = format!("/users/{}/upload-restriction", admin.id);
    for path in [peer, superior] {
        assert_eq!(
            site.form(&path, &staff_cookie, restrict).await.status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        site.form(&action, &staff_cookie, "action=restrict&reason=+++")
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    for _ in 0..2 {
        let response = site.form(&action, &staff_cookie, restrict).await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&response), "/users/steve");
    }
    let profile = site.get("/users/steve", Some(&staff_cookie)).await;
    assert!(profile.text().await.unwrap().contains("Restore uploads"));

    let renamed = common::sign_in(&site.db, "1", "steve-renamed").await;
    assert_eq!(renamed.id, owner.id);
    assert!(!renamed.can_upload());
    let response = site.form(&action, &staff_cookie, "action=restore").await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/users/steve-renamed");
    assert_eq!(
        site.get("/upload", Some(&owners)).await.status(),
        StatusCode::OK
    );

    let log = activity::page(
        &site.db,
        &admin,
        Filter::UploadRestrictions,
        &activity::Search::default(),
        None,
        20,
    )
    .await
    .unwrap();
    assert_eq!(log.events.len(), 2);
    for event in &log.events {
        assert_eq!(event.user, Some(staff.id));
        assert_eq!(event.account, Some(owner.id));
    }
    assert!(log.events.iter().any(|event| {
        event.kind == Kind::RestrictUploads
            && event.detail.as_deref()
                == Some("Repeated unverified generated builds")
    }));
    assert!(
        log.events
            .iter()
            .any(|event| event.kind == Kind::RestoreUploads)
    );
    let page = site
        .get("/log?show=upload-restrictions", Some(&admin_cookie))
        .await;
    let page = page.text().await.unwrap();
    assert!(page.contains("restricted uploads for"));
    assert!(page.contains("restored uploads for"));
}

#[tokio::test]
async fn restricted_accounts_can_browse_and_edit_details_but_cannot_submit_files()
 {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let staff = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, staff.id, Role::Mod).await.unwrap();
    let owners = site.session(&owner).await;
    let id = site.adder(&owner).await;
    let build = format!("/schematics/{id}");
    let edit = format!("{build}/edit");
    let how = Replacing::NextVersion {
        added_by: Some(owner.id),
        added_from: None,
        note: None,
        restores: None,
    };
    let next = common::conventional("alpha-rca-slice");
    assert_eq!(
        versions::replace(&site.db, &id, &next, how).await.unwrap(),
        2
    );
    let reason = "Repeated unverified submissions";
    assert!(
        User::set_upload_restriction(
            &site.db,
            staff.id,
            owner.id,
            Some(reason)
        )
        .await
        .unwrap()
    );

    for path in ["/builds", &build, &format!("{build}/download"), &edit] {
        assert_eq!(
            site.get(path, Some(&owners)).await.status(),
            StatusCode::OK,
            "{path}"
        );
    }
    for path in [
        "/upload",
        "/upload/stale-analysis",
        "/upload/stale-analysis/progress",
        &format!("{build}/versions/new"),
        &format!("{build}/versions/check/stale-check"),
    ] {
        let response = site.get(path, Some(&owners)).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
        assert!(response.text().await.unwrap().contains(reason), "{path}");
    }
    for (path, fields) in [
        ("/upload/preview", vec![]),
        ("/upload", vec![("data", "stale-upload")]),
        (edit.as_str(), vec![("action", "file")]),
        (edit.as_str(), vec![("data", "stale-version")]),
    ] {
        let response = site.multipart(path, &owners, &fields).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN, "{path}");
    }
    let restore = format!("{build}/versions/1/restore");
    assert_eq!(
        site.form(&restore, &owners, "").await.status(),
        StatusCode::FORBIDDEN
    );
    let next = common::conventional("vert-3t-cca");
    let refused = versions::replace(&site.db, &id, &next, how)
        .await
        .unwrap_err();
    assert!(refused.to_string().contains("upload restricted"));
    assert_eq!(versions::list(&site.db, &id).await.unwrap().len(), 2);

    let fields = [
        ("category", "adder"),
        ("orientation", "horz"),
        ("visibility", "public"),
        ("description", "An edited description."),
    ];
    assert_eq!(
        site.multipart(&edit, &owners, &fields).await.status(),
        StatusCode::SEE_OTHER
    );
    let saved = builds::get(&site.db, &id).await.unwrap().unwrap();
    assert_eq!(saved.description.as_deref(), Some("An edited description."));
}

#[tokio::test]
async fn a_visitor_signed_out_sees_an_open_build_but_not_a_download() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;

    let preview = site
        .get(&format!("/schematics/{id}/download?preview=yes"), None)
        .await;
    assert_eq!(preview.status(), StatusCode::OK);
    let page = site.get(&format!("/schematics/{id}"), None).await;
    let page = page.text().await.unwrap();
    assert!(page.contains(r#"<script type="module" src="/viewer.js?v="#));
    assert!(!page.contains("Load 3D viewer"));
    assert!(page.contains("Sign in to download"));
    assert!(!page.contains(r#"commandfor="download" command="show-modal""#));
    assert_eq!(downloads(&site.db, &id).await, Vec::new());
}

#[tokio::test]
async fn large_schematics_require_opt_in_on_detail_edit_and_diff_pages() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    let build = format!("/schematics/{id}");
    let original = versions::data(&site.db, &id, 1).await.unwrap().unwrap();
    let blocks = app::schem::Blocks::read(&original).unwrap();
    let grid: std::collections::HashMap<_, _> = blocks
        .iter()
        .filter(|&(_, block)| block != app::schem::AIR)
        .map(|(pos, block)| (pos, block.to_owned()))
        .collect();
    let large =
        app::schem::rebox(&original, &grid, [0; 3], [50, 20, 101]).unwrap();
    // Keep the measured size small while giving the viewer a large box.
    sqlx::query(
        "UPDATE build_version SET data = ? WHERE build_id = ? AND version = 1",
    )
    .bind(large)
    .bind(&id)
    .execute(&site.db)
    .await
    .unwrap();

    let owners = site.session(&owner).await;
    for path in [build.clone(), format!("{build}/edit")] {
        let response = site.get(&path, Some(&owners)).await;
        assert_eq!(response.status(), StatusCode::OK);
        let page = response.text().await.unwrap();
        assert!(page.contains(&format!(
            r#"<img data-thumbnail src="{build}/thumbnail.webp?v="#
        )));
        assert!(
            page.contains(
                "20×50×101 H×W×D · 101,000 blocks in the bounding box"
            )
        );
        assert!(page.contains("may slow down or freeze your browser"));
        assert!(page.contains("Load 3D viewer"));
        assert!(!page.contains(r#"<script type="module" src="/viewer.js?v="#));
        assert!(page.contains(r#"<template><div class="relative h-[60vh]"#));
        assert!(
            page.contains(&format!(
                r#"data-src="{build}/download?preview=yes"#
            ))
        );
        if path == build {
            assert!(
                page.contains(r#"commandfor="download" command="show-modal""#)
            );
        }
    }

    second_version(&site.db, &id).await;
    let response = site.get(&format!("{build}/diff"), None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let page = response.text().await.unwrap();
    assert!(page.contains("Load 3D viewer"));
    assert!(!page.contains(r#"<script type="module" src="/viewer.js?v="#));
    assert!(page.contains(&format!(
        r#"data-before="{build}/diff/before?from=1&amp;to=2&amp;preview=yes""#
    )));
}

#[tokio::test]
async fn each_download_is_logged_with_who_took_it() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let id = site.adder(&owner).await;
    let others = site.session(&other).await;

    for path in [
        format!("/schematics/{id}/download"),
        format!("/schematics/{id}/download?preview=yes"),
        format!("/schematics/{id}/versions/1/download"),
    ] {
        let response = site.get(&path, Some(&others)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    let head = site
        .ask(
            reqwest::Method::HEAD,
            &format!("/schematics/{id}/download"),
            Some(&others),
        )
        .await;
    assert_eq!(head.status(), StatusCode::OK);

    // The viewer's fetch and a HEAD request are no download.
    let alex = Some(other.id);
    assert_eq!(
        downloads(&site.db, &id).await,
        [
            (alex, 1, "file".to_owned()),
            (alex, 1, "version".to_owned())
        ]
    );
    let s = builds::get(&site.db, &id).await.unwrap().unwrap();
    assert_eq!(
        s.entry.downloads, 1,
        "the counter counts the current file alone"
    );
}

/// Build `id`'s logged downloads, oldest first: who, which version, what.
async fn downloads(
    db: &SqlitePool,
    id: &str,
) -> Vec<(Option<Uuid>, i64, String)> {
    sqlx::query_as(
        "SELECT user_id, version, kind FROM download WHERE build_id = ? ORDER BY id",
    )
    .bind(id)
    .fetch_all(db)
    .await
    .unwrap()
}

#[tokio::test]
async fn only_a_builds_uploader_may_edit_it() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let id = site.adder(&owner).await;
    let path = format!("/schematics/{id}/edit");

    let owners = site.session(&owner).await;
    let response = site.get(&path, Some(&owners)).await;
    assert_eq!(response.status(), StatusCode::OK);

    let others = site.session(&other).await;
    let response = site.get(&path, Some(&others)).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let response = site.delete(&id, &others).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(builds::get(&site.db, &id).await.unwrap().is_some());
}

#[tokio::test]
async fn an_uploader_deletes_their_own_build() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    let form = format!("action=\"/schematics/{id}/delete\"");

    let owners = site.session(&owner).await;
    let page = site.get(&format!("/schematics/{id}"), Some(&owners)).await;
    assert!(page.text().await.unwrap().contains(&form));

    let response = site.delete(&id, &owners).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert!(builds::get(&site.db, &id).await.unwrap().is_none());
    let response = site.get(&format!("/schematics/{id}"), Some(&owners)).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // A build gone, or never there, is not found.
    let response = site.delete(&id, &owners).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    // Only an admin restores it, from the log, which shows the delete.
    let restore = format!("/log/deletions/{id}/restore");
    let response = site
        .ask(reqwest::Method::POST, &restore, Some(&owners))
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let admin = common::sign_in(&site.db, "3", "herobrine").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let admins = site.session(&admin).await;
    let moderator = common::sign_in(&site.db, "4", "alex").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    let mods = site.session(&moderator).await;
    let log = site.get("/log?show=deletions", Some(&mods)).await;
    let log = log.text().await.unwrap();
    assert!(log.contains(" deleted "), "{log}");
    assert!(!log.contains(&restore), "{log}");

    let log = site.get("/log?show=deletions", Some(&admins)).await;
    let log = log.text().await.unwrap();
    assert!(log.contains(" deleted "), "{log}");
    assert!(log.contains(&format!("action=\"{restore}\"")), "{log}");
    let response = site
        .client
        .post(format!("{}{restore}", site.base))
        .header(header::COOKIE, &admins)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body("show=deletions&user=steve&uploader=steve&from=2020-01-01")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        location(&response),
        "/log?user=steve&uploader=steve&from=2020-01-01&show=deletions"
    );
    assert!(builds::get(&site.db, &id).await.unwrap().is_some());
    let log = site.get("/log", Some(&admins)).await.text().await.unwrap();
    assert!(log.contains(" restored "), "{log}");
}

async fn bulk_edit(
    site: &Site,
    ids: &[&str],
    action: &str,
    visibility: &str,
    cookie: Option<&str>,
) -> reqwest::Response {
    let body = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(ids.iter().map(|&id| ("id", id)))
        .append_pair("action", action)
        .append_pair("visibility", visibility)
        .append_pair("next", "/?category=adder")
        .finish();
    let mut request = site
        .client
        .post(format!("{}/builds/edit", site.base))
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(body);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    request.send().await.unwrap()
}

#[tokio::test]
async fn bulk_visibility_edits_follow_the_results_and_keep_an_audit() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let details = Details {
        category: "adder".to_owned(),
        description: Some("Synthesized by Redmake".to_owned()),
        ..Details::default()
    };
    let first =
        common::store(&site.db, "alpha-rca", details.clone(), Some(&owner))
            .await;
    let second =
        common::store(&site.db, "alpha-cla", details, Some(&owner)).await;
    let human = common::store(
        &site.db,
        "cca-8-repeater-out",
        Details {
            category: "adder".to_owned(),
            description: Some("Built by hand".to_owned()),
            ..Details::default()
        },
        Some(&owner),
    )
    .await;
    let owners = site.session(&owner).await;
    let found = site
        .get(
            "/?status=all&q=description%3A%22Synthesized+by+Redmake%22",
            Some(&owners),
        )
        .await;
    let found = found.text().await.unwrap();
    assert!(found.contains("Select all shown"));
    assert!(found.contains(r#"formaction="/builds/download""#));
    for id in [&first, &second] {
        assert!(found.contains(&format!(r#"name="id" value="{id}""#)));
    }
    assert!(!found.contains(&human));

    let response = bulk_edit(
        &site,
        &[&first, &second, &first],
        "visibility",
        "private",
        Some(&owners),
    )
    .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), "/builds/adder");
    for id in [&first, &second] {
        let s = builds::get(&site.db, id).await.unwrap().unwrap();
        assert_eq!(s.entry.visibility, Visibility::Private);
    }
    let human = builds::get(&site.db, &human).await.unwrap().unwrap();
    assert_eq!(human.entry.visibility, Visibility::Public);

    let edits: Vec<(String, Uuid, String)> = sqlx::query_as(
        "SELECT build_id, user_id, changes FROM edit ORDER BY build_id",
    )
    .fetch_all(&site.db)
    .await
    .unwrap();
    assert_eq!(edits.len(), 2);
    for (id, user, changes) in edits {
        assert!(id == first || id == second);
        assert_eq!(user, owner.id);
        let changes: Vec<app::build::Change> =
            serde_json::from_str(&changes).unwrap();
        assert_eq!(
            changes.as_slice(),
            [app::build::Change {
                detail: "visibility".to_owned(),
                from: Some("public".to_owned()),
                to: Some("private".to_owned()),
            }]
        );
    }

    let response = site
        .client
        .post(format!("{}/builds/edit", site.base))
        .header(header::COOKIE, &owners)
        .header("FX-Request", "true")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(format!("id={first}&action=visibility&visibility=public&next=/?category=adder"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["FX-Notice"], "Set 1 build to Public.");
    assert_eq!(response.headers()["FX-Replace-Url"], "/builds/adder");
    let results = response.text().await.unwrap();
    assert!(results.starts_with(r#"<div id="listing">"#));
    assert!(results.contains(&first));
    assert!(!results.contains(&second));
}

#[tokio::test]
async fn bulk_edits_check_every_build_before_saving_changes() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let first = site.adder(&owner).await;
    let second = common::store(
        &site.db,
        "alpha-cla",
        Details {
            category: "adder".to_owned(),
            ..Details::default()
        },
        Some(&other),
    )
    .await;
    let owners = site.session(&owner).await;
    let ids = [&*first, &*second];
    let signed_out =
        bulk_edit(&site, &ids, "visibility", "private", None).await;
    assert_eq!(signed_out.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&signed_out), "/sessions/new");
    for action in ["visibility", "delete"] {
        let refused =
            bulk_edit(&site, &ids, action, "private", Some(&owners)).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    }
    let missing =
        bulk_edit(&site, &[&first, "missing"], "delete", "", Some(&owners))
            .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    for id in ids {
        let s = builds::get(&site.db, id).await.unwrap().unwrap();
        assert_eq!(s.entry.visibility, Visibility::Public);
    }

    User::set_role(&site.db, owner.id, Role::Mod).await.unwrap();
    let response = bulk_edit(&site, &ids, "delete", "", Some(&owners)).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    for id in ids {
        assert!(builds::get(&site.db, id).await.unwrap().is_none());
    }
    let deletions: Vec<(String, Uuid, bool)> =
        sqlx::query_as("SELECT build_id, user_id, restored FROM deletion")
            .fetch_all(&site.db)
            .await
            .unwrap();
    assert_eq!(deletions.len(), 2);
    assert!(deletions.iter().all(|(id, user, restored)| {
        ids.contains(&id.as_str()) && *user == owner.id && !restored
    }));
}

#[tokio::test]
async fn hidden_builds_can_be_bulk_edited_only_by_uploaders_and_admins() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let mod_user = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, mod_user.id, Role::Mod)
        .await
        .unwrap();
    let admin = common::sign_in(&site.db, "3", "herobrine").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let owner_cookie = site.session(&owner).await;
    let mod_cookie = site.session(&mod_user).await;
    let admin_cookie = site.session(&admin).await;
    let id = site.adder(&owner).await;
    for visibility in [Visibility::Unlisted, Visibility::Private] {
        let response = site
            .multipart(
                &format!("/schematics/{id}/edit"),
                &mod_cookie,
                &[
                    ("category", "adder"),
                    ("orientation", "horz"),
                    ("visibility", visibility.name()),
                ],
            )
            .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&response), "/builds");
        let path = format!("/?visibility={}&status=all", visibility.name());
        for (cookie, allowed) in [
            (None, false),
            (Some(owner_cookie.as_str()), true),
            (Some(mod_cookie.as_str()), false),
            (Some(admin_cookie.as_str()), true),
        ] {
            let result = site.get(&path, cookie).await.text().await.unwrap();
            assert_eq!(result.contains(&id), allowed);
        }
        let refused =
            bulk_edit(&site, &[&id], "visibility", "public", Some(&mod_cookie))
                .await;
        let expected = if visibility == Visibility::Private {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(refused.status(), expected);
        let response = bulk_edit(
            &site,
            &[&id],
            "visibility",
            "public",
            Some(&admin_cookie),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SEE_OTHER);
    }
}

#[tokio::test]
async fn staff_visibility_holds_protect_builds_until_admin_release() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let moderator = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    let admin = common::sign_in(&site.db, "3", "herobrine").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let owners = site.session(&owner).await;
    let mods = site.session(&moderator).await;
    let admins = site.session(&admin).await;
    let id = site.adder(&owner).await;
    let edit = format!("/schematics/{id}/edit");

    let hidden = site
        .multipart(
            &edit,
            &mods,
            &[
                ("category", "adder"),
                ("orientation", "horz"),
                ("visibility", "private"),
                ("reason", "  Verifying provenance  "),
            ],
        )
        .await;
    assert_eq!(hidden.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&hidden), "/builds");
    let visibility = [
        ("category", "adder"),
        ("orientation", "horz"),
        ("visibility", "public"),
    ];
    assert_eq!(
        site.multipart(&edit, &owners, &visibility).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        bulk_edit(&site, &[&id], "visibility", "public", Some(&owners))
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        site.delete(&id, &owners).await.status(),
        StatusCode::FORBIDDEN
    );
    let mod_log = site.get("/log", Some(&mods)).await.text().await.unwrap();
    assert!(!mod_log.contains(&id));
    let admin_log = site.get("/log", Some(&admins)).await.text().await.unwrap();
    assert!(admin_log.contains("Verifying provenance"));

    assert_eq!(
        site.get("/notices", None).await.status(),
        StatusCode::SEE_OTHER
    );
    let other_inbox = site
        .get("/notices", Some(&mods))
        .await
        .text()
        .await
        .unwrap();
    assert!(!other_inbox.contains("Verifying provenance"));
    let inbox = site.get("/notices", Some(&owners)).await;
    assert_eq!(inbox.headers()[header::CACHE_CONTROL], "private, no-store");
    let inbox = inbox.text().await.unwrap();
    assert!(inbox.contains("Verifying provenance"));
    assert!(inbox.contains(&id));
    assert!(inbox.contains("Unread"));

    let release = format!("/log/visibility/{id}/release");
    assert_eq!(
        site.form(&release, &mods, "").await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        site.form(&release, &admins, "reason=Verified")
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        site.multipart(&edit, &owners, &visibility).await.status(),
        StatusCode::SEE_OTHER
    );

    let read = site.form("/notices/read", &owners, "through=9999").await;
    assert_eq!(read.status(), StatusCode::SEE_OTHER);
    let inbox = site
        .get("/notices", Some(&owners))
        .await
        .text()
        .await
        .unwrap();
    assert!(inbox.contains("Verified"));
    assert!(!inbox.contains("Unread"));
}

#[tokio::test]
async fn staff_bulk_actions_and_restoration_send_notices() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let admin = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let owners = site.session(&owner).await;
    let admins = site.session(&admin).await;
    let id = site.adder(&owner).await;
    for body in [
        format!(
            "id={id}&action=visibility&visibility=unlisted&visibility_reason=Review+requested"
        ),
        format!(
            "id={id}&action=visibility&visibility=public&visibility_reason=Review+complete"
        ),
        format!("id={id}&action=delete&delete_reason=Duplicate+entry"),
    ] {
        assert_eq!(
            site.form("/builds/edit", &admins, &body).await.status(),
            StatusCode::SEE_OTHER
        );
    }
    assert_eq!(
        site.form(&format!("/log/deletions/{id}/restore"), &admins, "")
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    let stored = builds::get(&site.db, &id).await.unwrap().unwrap();
    assert_eq!(stored.entry.visibility, Visibility::Public);
    assert!(!stored.entry.visibility_held);
    let inbox = site
        .get("/notices", Some(&owners))
        .await
        .text()
        .await
        .unwrap();
    for text in [
        "Review requested",
        "Review complete",
        "Duplicate entry",
        "Staff restored",
    ] {
        assert!(inbox.contains(text), "{text}");
    }

    assert_eq!(
        site.form(
            &format!("/schematics/{id}/delete"),
            &admins,
            "reason=Needs+correction"
        )
        .await
        .status(),
        StatusCode::SEE_OTHER
    );
    let log = site
        .get("/log?show=deletions", Some(&admins))
        .await
        .text()
        .await
        .unwrap();
    assert!(log.contains("Needs correction"));
    let inbox = site
        .get("/notices", Some(&owners))
        .await
        .text()
        .await
        .unwrap();
    assert!(inbox.contains("Needs correction"));
}

#[tokio::test]
async fn an_upload_restriction_blocks_bulk_publication_of_hidden_builds() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let admin = common::sign_in(&site.db, "2", "herobrine").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let id = site.adder(&owner).await;
    assert!(
        User::set_upload_restriction(
            &site.db,
            admin.id,
            owner.id,
            Some("Review")
        )
        .await
        .unwrap()
    );
    let owners = site.session(&owner).await;
    let hidden =
        bulk_edit(&site, &[&id], "visibility", "private", Some(&owners)).await;
    assert_eq!(hidden.status(), StatusCode::SEE_OTHER);
    for visibility in ["unlisted", "public"] {
        let refused =
            bulk_edit(&site, &[&id], "visibility", visibility, Some(&owners))
                .await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    }
    let build = builds::get(&site.db, &id).await.unwrap().unwrap();
    assert_eq!(build.entry.visibility, Visibility::Private);
}

/// A deleted build holds no file back: its uploader uploads the same file
/// again, as to change something of it, and it is a new build. The deleted
/// one then stays deleted, as two builds can't hold one file, until the
/// new one is deleted in its turn.
#[tokio::test]
async fn a_deleted_builds_file_is_uploaded_again() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let old = site.adder(&owner).await;
    let owners = site.session(&owner).await;
    assert_eq!(
        site.delete(&old, &owners).await.status(),
        StatusCode::SEE_OTHER
    );
    let new = site.adder(&owner).await;
    assert_ne!(new, old);
    assert!(builds::get(&site.db, &new).await.unwrap().is_some());

    let admin = common::sign_in(&site.db, "3", "herobrine").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let admins = site.session(&admin).await;
    let restore = |id: &str| {
        site.client
            .post(format!("{}/log/deletions/{id}/restore", site.base))
            .header(header::COOKIE, &admins)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body("show=deletions")
            .send()
    };
    let refused = restore(&old).await.unwrap();
    assert_eq!(refused.status(), StatusCode::OK);
    let log = refused.text().await.unwrap();
    assert!(log.contains("File already on the site as"), "{log}");
    assert!(builds::get(&site.db, &old).await.unwrap().is_none());

    assert_eq!(
        site.delete(&new, &owners).await.status(),
        StatusCode::SEE_OTHER
    );
    let restored = restore(&old).await.unwrap();
    assert_eq!(restored.status(), StatusCode::SEE_OTHER);
    assert!(builds::get(&site.db, &old).await.unwrap().is_some());
}

/// Moderators can investigate, but only an admin can undo a logged action.
#[tokio::test]
async fn moderators_can_read_the_log_but_only_admins_can_undo() {
    let site = Site::start().await;
    for (id, name, role, allowed) in [
        ("1", "steve", Role::User, false),
        ("2", "alex", Role::Mod, true),
        ("3", "herobrine", Role::Admin, true),
    ] {
        let user = common::sign_in(&site.db, id, name).await;
        User::set_role(&site.db, user.id, role).await.unwrap();
        let cookie = site.session(&user).await;

        let response = site.get("/log", Some(&cookie)).await;
        let wanted = if allowed {
            StatusCode::OK
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(response.status(), wanted, "{name}");
        let home = site.get("/", Some(&cookie)).await.text().await.unwrap();
        assert_eq!(home.contains("href=\"/log\""), allowed, "{name}");
        if role != Role::Admin {
            for path in ["/log/edits/1/revert", "/log/deletions/id/restore"] {
                let response =
                    site.ask(reqwest::Method::POST, path, Some(&cookie)).await;
                assert_eq!(response.status(), StatusCode::FORBIDDEN, "{name}");
            }
        }
    }
}

#[tokio::test]
async fn an_unlisted_build_opens_from_its_link_and_its_uploaders_profile() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let id = site.adder(&owner).await;
    builds::set_visibility(&site.db, &id, Visibility::Unlisted)
        .await
        .unwrap();
    let link = format!("href=\"/schematics/{id}");

    let others = site.session(&other).await;
    let listing = site.get("/builds", Some(&others)).await;
    assert!(!listing.text().await.unwrap().contains(&link));
    for path in [
        format!("/schematics/{id}"),
        format!("/schematics/{id}/download"),
    ] {
        let response = site.get(&path, Some(&others)).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }
    let response = site
        .get(&format!("/schematics/{id}/edit"), Some(&others))
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    for path in [
        format!("/schematics/{id}"),
        format!("/schematics/{id}/download?preview=yes"),
    ] {
        let response = site.get(&path, None).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
    }

    let owners = site.session(&owner).await;
    let listing = site.get("/users/steve?show=unlisted", Some(&owners)).await;
    assert!(listing.text().await.unwrap().contains(&link));
}

/// Prime the in-memory cache with the file the viewer sees, so these
/// requests never need Minecraft's remote texture files.
async fn cache_thumbnail(site: &Site, id: &str, cookie: &str) {
    let data = site
        .get(&format!("/schematics/{id}/download"), Some(cookie))
        .await
        .bytes()
        .await
        .unwrap();
    site.thumbnails
        .keep(app::schem::sha256(&data), "picture".into());
}

#[tokio::test]
async fn thumbnail_reloads_do_not_spend_the_search_allowance() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let cookie = site.session(&owner).await;
    let id = site.adder(&owner).await;
    app::ingest::jobs::complete(&site.db, &id).await.unwrap();
    cache_thumbnail(&site, &id, &cookie).await;
    let get = |path: &str| {
        site.client
            .get(format!("{}{path}", site.base))
            .header("x-forwarded-for", "192.0.2.145")
    };
    let image = format!("/schematics/{id}/thumbnail.webp?v=1");
    let first = get(&image).send().await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    let tag = first.headers()[header::ETAG].clone();
    // Two homepage loads exceed the 60-query burst, even on cache hits.
    for _ in 0..96 {
        let hit = get(&image)
            .header(header::IF_NONE_MATCH, &tag)
            .send()
            .await
            .unwrap();
        assert_eq!(hit.status(), StatusCode::NOT_MODIFIED);
    }
    let search = || get("/builds?q=adder").send();
    assert_eq!(search().await.unwrap().status(), StatusCode::OK);
    for _ in 0..100 {
        if search().await.unwrap().status() == StatusCode::TOO_MANY_REQUESTS {
            for ext in ["webp", "png"] {
                let retry =
                    format!("/schematics/{id}/thumbnail.{ext}?v=1&retry=1");
                assert_eq!(
                    get(&retry).send().await.unwrap().status(),
                    StatusCode::OK
                );
            }
            return;
        }
    }
    panic!("Search queries should still be rate limited");
}

#[tokio::test]
async fn thumbnail_revalidation_follows_visibility_and_the_viewers_palette() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let cookie = site.session(&owner).await;
    let id = site.adder(&owner).await;
    app::ingest::jobs::complete(&site.db, &id).await.unwrap();
    cache_thumbnail(&site, &id, &cookie).await;
    let url = format!("{}/schematics/{id}/thumbnail.webp", site.base);
    let first = site.client.get(&url).send().await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()[header::CACHE_CONTROL], "private, no-cache");
    let tag = first.headers()[header::ETAG].clone();
    assert_eq!(first.bytes().await.unwrap(), "picture");
    let repeat = || site.client.get(&url).header(header::IF_NONE_MATCH, &tag);
    let hit = repeat().send().await.unwrap();
    assert_eq!(hit.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(hit.headers()[header::ETAG], tag);
    assert_eq!(hit.headers()[header::CACHE_CONTROL], "private, no-cache");
    assert!(hit.bytes().await.unwrap().is_empty());

    let palette = app::recognize::palette::presets().remove(0).2;
    app::store::users::set_palette(&site.db, owner.id, Some(&palette))
        .await
        .unwrap();
    cache_thumbnail(&site, &id, &cookie).await;
    let themed = repeat()
        .header(header::COOKIE, &cookie)
        .send()
        .await
        .unwrap();
    assert_eq!(themed.status(), StatusCode::OK);
    assert_ne!(themed.headers()[header::ETAG], tag);

    builds::set_visibility(&site.db, &id, Visibility::Unlisted)
        .await
        .unwrap();
    let hidden = repeat().send().await.unwrap();
    assert_eq!(hidden.status(), StatusCode::OK);
    assert_eq!(hidden.headers()[header::CACHE_CONTROL], "private, no-store");
    assert!(!hidden.headers().contains_key(header::ETAG));
    builds::set_visibility(&site.db, &id, Visibility::Private)
        .await
        .unwrap();
    assert_eq!(
        repeat().send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn private_build_pages_and_files_require_the_uploader_or_an_admin() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let moderator = common::sign_in(&site.db, "2", "mod").await;
    let admin = common::sign_in(&site.db, "3", "admin").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let id = site.adder(&owner).await;
    second_version(&site.db, &id).await;
    builds::set_visibility(&site.db, &id, Visibility::Private)
        .await
        .unwrap();
    let moderators = site.session(&moderator).await;
    let admins = site.session(&admin).await;
    let owners = site.session(&owner).await;
    let path = format!("/schematics/{id}");
    for suffix in [
        "",
        "/thumbnail.webp",
        "/download?preview=yes",
        "/diff",
        "/diff/before?preview=yes",
        "/trace/glitch",
        "/simulation",
    ] {
        let path = format!("{path}{suffix}");
        for cookie in [None, Some(moderators.as_str())] {
            let response = site.get(&path, cookie).await;
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }
    for suffix in ["/download", "/versions/1/download", "/edit"] {
        let response = site
            .get(&format!("{path}{suffix}"), Some(&moderators))
            .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{suffix}");
    }
    for cookie in [&admins, &owners] {
        let response = site.get(&path, Some(cookie)).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "private, no-store"
        );
    }
    assert_eq!(
        site.delete(&id, &moderators).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        site.delete(&id, &admins).await.status(),
        StatusCode::SEE_OTHER
    );
}

/// Gives build `id` a second version, one of its solid blocks glass, and
/// returns that block's position.
async fn second_version(db: &SqlitePool, id: &str) -> [i32; 3] {
    let old = app::store::versions::data(db, id, 1)
        .await
        .unwrap()
        .unwrap();
    let blocks = app::schem::Blocks::read(&old).unwrap();
    let (pos, _) = blocks
        .iter()
        .find(|(_, state)| app::schem::block::solid(state))
        .unwrap();
    let changes = std::collections::BTreeMap::from([(
        pos,
        "minecraft:white_stained_glass".to_owned(),
    )]);
    let new = app::schem::edit(&old, &changes).unwrap();
    let prepared =
        app::ingest::prepare::prepare_for(&new, common::IN_PLACE).unwrap();
    let how = app::store::versions::Replacing::NextVersion {
        added_by: None,
        added_from: None,
        note: Some("glass"),
        restores: None,
    };
    app::store::versions::replace(db, id, &prepared, how)
        .await
        .unwrap();
    pos
}

/// Once a build's test has run, its page shows its glitch traced in its
/// Timing section.
#[tokio::test]
async fn a_tested_build_shows_its_glitch_traced() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;

    app::ingest::jobs::complete(&site.db, &id).await.unwrap();
    let build = site.get(&format!("/schematics/{id}"), None).await;
    let build = build.text().await.unwrap();
    assert!(
        build
            .contains(&format!(r#"fx-action="/schematics/{id}/trace/glitch""#)),
        "{build}"
    );
    let glitch = site
        .get(&format!("/schematics/{id}/trace/glitch"), None)
        .await;
    let glitch = glitch.text().await.unwrap();
    assert!(
        glitch.contains("Glitch · ") && glitch.contains("<svg"),
        "{glitch}"
    );
}

#[tokio::test]
async fn anyone_may_see_a_diff_but_only_an_account_download_it() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    second_version(&site.db, &id).await;

    let page = site.get(&format!("/schematics/{id}/diff"), None).await;
    assert_eq!(page.status(), StatusCode::OK);
    let page = page.text().await.unwrap();
    assert!(page.contains("+1 −1 blocks"), "{page}");
    // Two versions, so neither a step back nor a step on.
    assert!(!page.contains(r#"rel="prev""#) && !page.contains(r#"rel="next""#));
    for side in ["before", "after"] {
        let preview =
            format!("/schematics/{id}/diff/{side}?from=1&to=2&preview=yes");
        let response = site.get(&preview, None).await;
        assert_eq!(response.status(), StatusCode::OK, "{side}");
    }
    let file = format!("/schematics/{id}/diff/after?from=1&to=2");
    let response = site.get(&file, None).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);

    let owners = site.session(&owner).await;
    let response = site.get(&file, Some(&owners)).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        downloads(&site.db, &id).await,
        [(Some(owner.id), 2, "diff".to_owned())]
    );
    let missing = site
        .get(&format!("/schematics/{id}/diff?from=1&to=9"), None)
        .await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_uploader_restores_an_earlier_version_as_a_new_one() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let other = common::sign_in(&site.db, "2", "alex").await;
    let id = site.adder(&owner).await;
    second_version(&site.db, &id).await;
    let restore = format!("/schematics/{id}/versions/1/restore");

    let others = site.session(&other).await;
    let refused = site
        .ask(reqwest::Method::POST, &restore, Some(&others))
        .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    let owners = site.session(&owner).await;
    let response = site
        .ask(reqwest::Method::POST, &restore, Some(&owners))
        .await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let versions = app::store::versions::list(&site.db, &id).await.unwrap();
    let (newest, first) = (&versions[0], &versions[2]);
    assert_eq!(newest.version, 3);
    assert_eq!(newest.restores, Some(1));
    assert_eq!(newest.note.as_deref(), Some("Restored version 1"));
    assert_eq!(newest.added_by.as_deref(), Some("steve"));
    let file = |n| app::store::versions::data(&site.db, &id, n);
    assert_eq!(file(3).await.unwrap(), file(first.version).await.unwrap());

    // The current version is no version to restore.
    let current = format!("/schematics/{id}/versions/3/restore");
    let response = site
        .ask(reqwest::Method::POST, &current, Some(&owners))
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_link_to_a_build_previews_its_name_authors_size_and_picture() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    let page = site.get(&format!("/schematics/{id}"), None).await;
    let page = page.text().await.unwrap();
    let s = builds::get(&site.db, &id).await.unwrap().unwrap();
    let title = format!(r#"<meta property="og:title" content="{}"#, s.name());
    assert!(page.contains(&title), "{page}");
    assert!(page.contains(" H×W×D, "), "{page}");
    assert!(page.contains(&format!(
        r#"<meta property="og:image" content="https://redstonedb.com/schematics/{id}/thumbnail.webp?v="#
    )));
    assert!(page.contains(r#"<meta name="twitter:card" content="summary">"#));
}

#[tokio::test]
async fn a_new_account_keeps_when_it_joined() {
    let site = Site::start().await;
    let user = common::sign_in(&site.db, "1", "steve").await;
    let at = user.created_at.clone();
    assert_eq!(at.len(), "2026-11-04T00:00:00Z".len());
    // A later login keeps the first one's time.
    let again = common::sign_in(&site.db, "1", "steve").await;
    assert_eq!(again.created_at, at);
}

/// A mod merges a build uploaded on its own into the one it fixes: its file
/// becomes that build's next version, noted as merged from it, and it is
/// gone. Its uploader, no mod, is refused, and a build isn't merged into
/// itself.
#[tokio::test]
async fn a_mod_merges_a_build_into_the_one_it_fixes() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let moderator = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    let into = site.adder(&owner).await;
    // The same build, a block changed, uploaded on its own.
    let given = Details {
        category: "adder".to_owned(),
        ..Details::default()
    };
    let from = common::store(&site.db, "alpha-cla", given, Some(&owner)).await;
    let first = app::store::versions::data(&site.db, &into, 1)
        .await
        .unwrap()
        .unwrap();
    let blocks = app::schem::Blocks::read(&first).unwrap();
    // A solid block nothing is hung on, so glass breaks no convention.
    let bare = |[x, y, z]: [i32; 3]| {
        [
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ]
        .iter()
        .all(|[dx, dy, dz]| {
            let near = blocks.get([x + dx, y + dy, z + dz]);
            !near.contains("lever") && !near.contains("button")
        })
    };
    let (pos, _) = blocks
        .iter()
        .find(|&(pos, state)| app::schem::block::solid(state) && bare(pos))
        .unwrap();
    let glass = std::collections::BTreeMap::from([(
        pos,
        "minecraft:white_stained_glass".to_owned(),
    )]);
    let fixed = app::schem::edit(&first, &glass).unwrap();
    let fixed =
        app::ingest::prepare::prepare_for(&fixed, common::IN_PLACE).unwrap();
    let how = app::store::versions::Replacing::NextVersion {
        added_by: None,
        added_from: None,
        note: None,
        restores: None,
    };
    app::store::versions::replace(&site.db, &from, &fixed, how)
        .await
        .unwrap();
    let merge = |cookie: String, target: String| {
        site.client
            .post(format!("{}/schematics/{from}/merge", site.base))
            .header(header::COOKIE, cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(format!("into={target}&note="))
            .send()
    };
    let link = format!("https://redstonedb.com/schematics/{into}");

    let refused = merge(site.session(&owner).await, link.clone())
        .await
        .unwrap();
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);
    let mods = site.session(&moderator).await;
    let itself = merge(mods.clone(), from.clone()).await.unwrap();
    assert_eq!(itself.status(), StatusCode::BAD_REQUEST);

    let response = merge(mods, link).await.unwrap();
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(location(&response), format!("/schematics/{into}"));
    let versions = app::store::versions::list(&site.db, &into).await.unwrap();
    assert_eq!(versions[0].version, 2);
    assert_eq!(versions[0].added_by.as_deref(), Some("alex"));
    assert!(
        versions[0]
            .note
            .as_deref()
            .is_some_and(|n| n.starts_with("Merged from")),
        "{:?}",
        versions[0].note
    );
    assert!(builds::get(&site.db, &from).await.unwrap().is_none());
}

#[tokio::test]
async fn hiding_a_build_removes_its_history_from_other_moderators_logs() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "501", "builder").await;
    let moderator = common::sign_in(&site.db, "502", "alex").await;
    let admin = common::sign_in(&site.db, "503", "admin").await;
    User::set_role(&site.db, moderator.id, Role::Mod)
        .await
        .unwrap();
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let mods = site.session(&moderator).await;
    let admins = site.session(&admin).await;
    let id = site.adder(&owner).await;
    for visibility in Visibility::ALL {
        builds::set_visibility(&site.db, &id, visibility)
            .await
            .unwrap();
        for (cookie, allowed) in
            [(&mods, visibility == Visibility::Public), (&admins, true)]
        {
            let log = site
                .get("/log?show=uploads", Some(cookie))
                .await
                .text()
                .await
                .unwrap();
            assert_eq!(log.contains(&id), allowed, "{visibility:?}");
            assert_eq!(log.contains("Find uploads"), allowed);
            let filtered = site
                .get(
                    "/log?user=builder&uploader=builder&show=uploads",
                    Some(cookie),
                )
                .await
                .text()
                .await
                .unwrap();
            assert_eq!(filtered.contains(&id), allowed);
            assert!(filtered.contains(if allowed {
                "1 matching event"
            } else {
                "0 matching events"
            }));
        }
    }
}

#[tokio::test]
async fn log_filters_distinguish_the_actor_from_the_builds_uploader() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let actor = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, actor.id, Role::Mod).await.unwrap();
    let viewer = site.session(&actor).await;
    let id = site.adder(&owner).await;
    let profile = site
        .get("/users/steve", Some(&viewer))
        .await
        .text()
        .await
        .unwrap();
    assert!(profile.contains(r#"href="/log?user=steve""#));
    let profile = site.get("/users/steve", None).await.text().await.unwrap();
    assert!(!profile.contains("View activity"));

    let path = format!("/schematics/{id}/download");
    assert_eq!(
        site.get(&path, Some(&viewer)).await.status(),
        StatusCode::OK
    );
    for (query, count) in [
        ("user=Alex&uploader=steve", 1),
        ("user=alex&uploader=steve&show=uploads", 0),
        ("user=alex&uploader=steve&show=downloads", 1),
        ("user=steve&show=downloads", 0),
        ("user=unknown", 0),
        ("uploader=steve", 2),
    ] {
        let log = site
            .get(&format!("/log?{query}"), Some(&viewer))
            .await
            .text()
            .await
            .unwrap();
        assert!(log.contains(&format!("{count} matching event")), "{query}");
        assert_eq!(log.contains(&id), count > 0, "{query}");
    }
    let log = site
        .get("/log?show=downloads", Some(&viewer))
        .await
        .text()
        .await
        .unwrap();
    assert!(log.contains("/log?user=alex&amp;show=downloads"));
    assert!(
        log.contains(
            r##"fx-action="/log?show=uploads" fx-target="#activity""##
        )
    );
    let response = site
        .client
        .get(format!("{}/log?show=downloads&user=alex&from=", site.base))
        .header(header::COOKIE, &viewer)
        .header("FX-Request", "true")
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.headers()["FX-Replace-Url"],
        "/log?user=alex&show=downloads"
    );
    let panel = response.text().await.unwrap();
    assert!(panel.starts_with(r#"<div id="activity">"#));
    assert!(panel.contains(r##"fx-action="/log" fx-target="#activity""##));
    assert!(panel.contains("1 matching event"));
    assert!(!panel.contains("<html"));
    for bad in ["from=2026-02-29", "from=2026-12-14&to=2026-12-13"] {
        let response = site.get(&format!("/log?{bad}"), Some(&viewer)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}

#[tokio::test]
async fn dated_log_pages_keep_the_total_and_every_edit_in_a_batch() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let actor = common::sign_in(&site.db, "2", "alex").await;
    User::set_role(&site.db, actor.id, Role::Mod).await.unwrap();
    let viewer = site.session(&actor).await;
    let id = site.adder(&owner).await;
    let mut tx = site.db.begin().await.unwrap();
    for n in 0..104 {
        let at = match n {
            0 => "2026-12-11T23:59:59Z",
            1 => "2026-12-12T00:00:00Z",
            103 => "2026-12-13T00:00:00Z",
            _ => "2026-12-12T23:59:59Z",
        };
        let change = format!(
            r#"[{{"detail":"description","from":"old","to":"batch-{n:03}"}}]"#
        );
        sqlx::query("INSERT INTO edit (build_id, user_id, at, changes) VALUES (?, ?, ?, ?)")
            .bind(&id).bind(actor.id).bind(at).bind(change).execute(&mut *tx).await.unwrap();
    }
    tx.commit().await.unwrap();
    let query = "/log?user=alex&uploader=steve&from=2026-12-12&to=2026-12-12&show=edits";
    let first = site.get(query, Some(&viewer)).await.text().await.unwrap();
    let older = first
        .split("href=\"")
        .filter_map(|s| s.split('"').next())
        .map(|s| s.replace("&amp;", "&"))
        .find(|s| s.contains("before="))
        .unwrap();
    assert!(older.starts_with(query));
    let last = site.get(&older, Some(&viewer)).await.text().await.unwrap();
    for page in [&first, &last] {
        assert!(page.contains("102 matching events"));
        assert!(!page.contains("batch-000"));
        assert!(!page.contains("batch-103"));
    }
    assert_eq!(first.matches("batch-").count(), 100);
    assert_eq!(last.matches("batch-").count(), 2);
    assert!(last.contains("batch-001"));
    assert!(last.contains("batch-002"));
    assert!(!last.contains("before="));
}

#[tokio::test]
async fn signed_in_viewers_can_report_only_public_live_builds() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let viewer = common::sign_in(&site.db, "2", "alex").await;
    let owner_session = site.session(&owner).await;
    let viewer_session = site.session(&viewer).await;
    let id = site.adder(&owner).await;
    let page = format!("/schematics/{id}");
    let path = format!("{page}/report");
    let body = "reason=credit&details=Author+credit+is+missing";

    let signed_out = site.get(&page, None).await.text().await.unwrap();
    assert!(!signed_out.contains("Report build"));
    let refused = site.ask(reqwest::Method::POST, &path, None).await;
    assert_eq!(location(&refused), "/sessions/new");

    let offered = site
        .get(&page, Some(&viewer_session))
        .await
        .text()
        .await
        .unwrap();
    assert!(offered.contains("Report build"));
    assert!(offered.contains(r#"aria-labelledby="report-build-heading""#));
    assert!(!offered.contains("Edit details"));

    for visibility in [Visibility::Unlisted, Visibility::Private] {
        builds::set_visibility(&site.db, &id, visibility)
            .await
            .unwrap();
        let hidden = site
            .get(&page, Some(&owner_session))
            .await
            .text()
            .await
            .unwrap();
        assert!(!hidden.contains("Report build"));
        let response = site.form(&path, &owner_session, body).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    builds::set_visibility(&site.db, &id, Visibility::Public)
        .await
        .unwrap();
    assert!(builds::delete(&site.db, &id, owner.id).await.unwrap());
    let response = site.form(&path, &viewer_session, body).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn build_reports_validate_and_deduplicate_concurrent_submissions() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let viewer = common::sign_in(&site.db, "2", "alex").await;
    let cookie = site.session(&viewer).await;
    let id = site.adder(&owner).await;
    let path = format!("/schematics/{id}/report");
    for (body, message) in [
        ("reason=fake&details=Explain", "Choose a reason"),
        ("reason=other&details=+++", "Enter an explanation"),
        (
            "reason=other&details=Explain&evidence=javascript%3Aalert%281%29",
            "Enter a complete HTTPS or HTTP evidence URL",
        ),
        (
            "reason=other&details=Explain&evidence=https%3A%2F%2Fuser%40example.test",
            "Enter a complete HTTPS or HTTP evidence URL",
        ),
    ] {
        let invalid = site.form(&path, &cookie, body).await;
        assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(invalid.text().await.unwrap().contains(message));
    }
    let body = "reason=metadata&details=+Check+the+width.+&evidence=https%3A%2F%2FEXAMPLE.TEST%2Fbuild";
    let cross_site = site
        .client
        .post(format!("{}{path}", site.base))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header("Sec-Fetch-Site", "cross-site")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(cross_site.status(), StatusCode::FORBIDDEN);

    let send = || {
        site.client
            .post(format!("{}{path}", site.base))
            .header(header::COOKIE, &cookie)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header("FX-Request", "true")
            .body(body)
            .send()
    };
    let (first, second) = tokio::join!(send(), send());
    let mut notices = Vec::new();
    for response in [first.unwrap(), second.unwrap()] {
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        notices
            .push(response.headers()["fx-notice"].to_str().unwrap().to_owned());
    }
    notices.sort();
    assert_eq!(
        notices,
        [
            "Report submitted. A moderator will review it.",
            "You already have an open report for this build.",
        ]
    );
    let saved: Vec<(Uuid, String, String, Option<String>)> = sqlx::query_as(
        "SELECT reporter, reason, details, evidence FROM build_report WHERE build_id = ?",
    )
    .bind(&id)
    .fetch_all(&site.db)
    .await
    .unwrap();
    assert_eq!(
        saved,
        vec![(
            viewer.id,
            "metadata".to_owned(),
            "Check the width.".to_owned(),
            Some("https://example.test/build".to_owned()),
        )]
    );
}

#[tokio::test]
async fn report_rate_limit_is_per_account_and_expires() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let viewer = common::sign_in(&site.db, "2", "alex").await;
    let id = site.adder(&owner).await;
    let path = format!("/schematics/{id}/report");
    let body = "reason=evaluation&details=The+outputs+look+wrong.";
    let viewer_session = site.session(&viewer).await;
    let owner_session = site.session(&owner).await;
    for _ in 0..5 {
        sqlx::query(
            "INSERT INTO build_report (build_id, reporter, reason, details, status)
             VALUES (?, ?, 'other', 'Previously reviewed', 'dismissed')",
        )
        .bind(&id)
        .bind(viewer.id)
        .execute(&site.db)
        .await
        .unwrap();
    }
    let limited = site.form(&path, &viewer_session, body).await;
    assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(
        limited
            .text()
            .await
            .unwrap()
            .contains("five reports in 24 hours")
    );
    let independent = site.form(&path, &owner_session, body).await;
    assert_eq!(independent.status(), StatusCode::OK);
    assert!(
        independent
            .text()
            .await
            .unwrap()
            .contains("Report submitted")
    );

    sqlx::query("UPDATE build_report SET created_at = '2020-01-01T00:00:00Z' WHERE id = 1")
        .execute(&site.db)
        .await
        .unwrap();
    let recovered = site.form(&path, &viewer_session, body).await;
    assert_eq!(recovered.status(), StatusCode::OK);
    assert!(recovered.text().await.unwrap().contains("Report submitted"));
}

#[tokio::test]
async fn build_records_follow_ties_stacks_and_public_participation() {
    let site = Site::start().await;
    let db = &site.db;
    // Give the fixtures controlled measurements for a shared size record
    // and a speed record held by eight copies of the last build.
    let mut ids = Vec::new();
    for (name, width, size) in [
        ("alpha-rca", 8, 10),
        ("rca-1-repeater-c", 8, 10),
        ("rca-1-5-wide", 8, 20),
        ("adder-8-date-signs", 8, 30),
        ("alpha-rca-slice", 1, 40),
    ] {
        let given = Details {
            category: "adder".into(),
            ..Details::default()
        };
        let id = common::store(db, name, given, None).await;
        sqlx::query(
            "UPDATE build SET unverified=NULL, unverified_wrong=0, width=?,
                orientation='horz', size_x=?, size_y=5, size_z=5, latency=6
             WHERE id=?",
        )
        .bind(width)
        .bind(size)
        .bind(&id)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO credit(build_id, role, name, position)
             VALUES(?, 'author', ?, 0)",
        )
        .bind(&id)
        .bind(format!("author{}", ids.len()))
        .execute(db)
        .await
        .unwrap();
        ids.push(id);
    }
    let slice = &ids[4];
    {
        let mut conn = db.acquire().await.unwrap();
        builds::set_stacking(&mut conn, slice, &["west=2".parse().unwrap()])
            .await
            .unwrap();
        builds::set_widened(
            &mut conn,
            slice,
            &[app::build::Widened {
                width: 8,
                copies: 8,
                latency: Some(4),
                synchronized: None,
                throughput: None,
            }],
        )
        .await
        .unwrap();
    }
    let path = |i: usize| format!("/schematics/{}", ids[i]);
    let page = site.get(&path(1), None).await.text().await.unwrap();
    assert!(page.contains("Records held"));
    assert!(page.contains("Smallest 8-bit adder"));
    assert!(page.contains("250 blocks · 2 tied"));
    assert!(page.contains(r#"href="/leaderboards/adder?"#));
    let fragment = || {
        site.client
            .get(format!("{}{}?panel=info", site.base, path(4)))
            .header("FX-Request", "true")
    };
    let page = fragment().send().await.unwrap().text().await.unwrap();
    assert!(page.contains("Fastest 8-bit adder"));
    assert!(page.contains("4 ticks · Stacked from 1 bit"));
    let board = site
        .get("/leaderboards/adder?width=8", None)
        .await
        .text()
        .await
        .unwrap();
    // The first copy spans 40 blocks, the remaining seven add two each.
    assert!(board.contains("1350 blocks"));
    assert!(!board.contains("blocks per copy"));
    let page = site.get(&path(3), None).await.text().await.unwrap();
    assert!(!page.contains("Records held"));
    builds::set_visibility(db, &ids[3], Visibility::Unlisted)
        .await
        .unwrap();
    let page = fragment().send().await.unwrap().text().await.unwrap();
    assert!(!page.contains("Records held"));
}

#[tokio::test]
async fn bedrock_upload_stays_original_and_untested() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let cookie = site.session(&owner).await;
    let source = include_bytes!("fixtures/alpha-rca.schem");
    let mut body = b"--test\r\nContent-Disposition: form-data; name=\"bedrock\"\r\n\r\nyes\r\n--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"adder.schem\"\r\n\r\n".to_vec();
    body.extend_from_slice(source);
    body.extend_from_slice(b"\r\n--test--\r\n");
    let preview = site
        .client
        .post(format!("{}/upload/preview", site.base))
        .header(header::COOKIE, &cookie)
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=test")
        .body(body)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(preview.contains(r#"name="bedrock" value="yes""#));
    assert!(!preview.contains("data-simulate="));
    let data = STANDARD.encode(source);
    assert!(preview.contains(&data));
    let fields = [
        ("category", "adder"),
        ("orientation", "horz"),
        ("visibility", "public"),
        ("width", "8"),
    ];
    let mut upload = fields.to_vec();
    upload.extend([
        ("data", data.as_str()),
        ("bedrock", "yes"),
        ("swap", "hopper"),
    ]);
    let response = site.multipart("/upload", &cookie, &upload).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    let path = response.headers()[header::LOCATION].to_str().unwrap();
    let id = path.strip_prefix("/schematics/").unwrap();
    let saved = builds::get(&site.db, id).await.unwrap().unwrap();
    assert!(saved.file.bedrock && saved.untested() && !saved.ranks());
    assert!(saved.file.works_from.is_none());
    assert_eq!(
        site.multipart(&format!("{path}/edit"), &cookie, &fields)
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    assert!(
        app::ingest::results::refresh(&site.db, id, true)
            .await
            .unwrap()
            .is_none()
    );
    let saved = builds::get(&site.db, id).await.unwrap().unwrap();
    assert!(saved.untested());
    let download = site
        .get(&format!("{path}/download"), Some(&cookie))
        .await
        .bytes()
        .await
        .unwrap();
    assert_eq!(download.as_ref(), source);

    let next = include_bytes!("fixtures/alpha-cla.schem");
    let encoded = STANDARD.encode(next);
    let mut replacement = fields.to_vec();
    replacement.push(("data", &encoded));
    assert_eq!(
        site.multipart(&format!("{path}/edit"), &cookie, &replacement)
            .await
            .status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        versions::data(&site.db, id, 2).await.unwrap().unwrap(),
        next
    );
    let restored = site
        .ask(
            reqwest::Method::POST,
            &format!("{path}/versions/1/restore"),
            Some(&cookie),
        )
        .await;
    assert_eq!(restored.status(), StatusCode::SEE_OTHER);
    assert_eq!(
        versions::data(&site.db, id, 3).await.unwrap().unwrap(),
        source
    );
    let saved = builds::get(&site.db, id).await.unwrap().unwrap();
    assert!(saved.file.bedrock && saved.untested());
}

#[tokio::test]
async fn downloads_and_viewer_copies_have_allowances_of_their_own() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let cookie = site.session(&owner).await;
    let id = site.adder(&owner).await;
    app::ingest::jobs::complete(&site.db, &id).await.unwrap();

    // An account gets sixty files at once, then waits.
    let download = format!("/schematics/{id}/download");
    for _ in 0..60 {
        let ok = site.get(&download, Some(&cookie)).await;
        assert_eq!(ok.status(), StatusCode::OK);
    }
    let refused = site.get(&download, Some(&cookie)).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.headers().contains_key(header::RETRY_AFTER));

    // The viewer's copy, signed out, is limited by network: two addresses
    // of one /24 share thirty, and another network has its own.
    let preview = |ip: &'static str| {
        site.client
            .get(format!(
                "{}/schematics/{id}/download?preview=yes",
                site.base
            ))
            .header("x-forwarded-for", ip)
            .send()
    };
    for n in 0..30 {
        let ip = if n % 2 == 0 {
            "198.51.100.7"
        } else {
            "198.51.100.8"
        };
        assert_eq!(preview(ip).await.unwrap().status(), StatusCode::OK);
    }
    assert_eq!(
        preview("198.51.100.9").await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        preview("203.0.113.7").await.unwrap().status(),
        StatusCode::OK
    );
}

/// Someone signed out sees in 3D only a category's first few builds; any
/// other's page pictures it, and its file is refused, an earlier version's
/// too, until they sign in.
#[tokio::test]
async fn a_build_not_open_is_seen_in_3d_only_signed_in() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    // One of no listed category is open to no one signed out.
    let id = site.adder(&owner).await;
    second_version(&site.db, &id).await;
    sqlx::query("UPDATE build SET category = 'other' WHERE id = ?")
        .bind(&id)
        .execute(&site.db)
        .await
        .unwrap();
    let cookie = site.session(&owner).await;
    let build = format!("/schematics/{id}");
    for page in [build.clone(), format!("{build}/diff")] {
        let locked = site.get(&page, None).await.text().await.unwrap();
        assert!(locked.contains("Sign in to view in 3D"), "{page}");
        assert!(!locked.contains("preview=yes"), "{page}");
        let shown = site.get(&page, Some(&cookie)).await;
        let shown = shown.text().await.unwrap();
        assert!(!shown.contains("Sign in to view in 3D"), "{page}");
        assert!(shown.contains("preview=yes"), "{page}");
    }
    for file in [
        format!("{build}/download?preview=yes"),
        format!("{build}/diff/before?from=1&to=2&preview=yes"),
    ] {
        let refused = site.get(&file, None).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{file}");
        let why = refused.text().await.unwrap();
        assert!(why.contains("/about/scraping"), "{why}");
        let given = site.get(&file, Some(&cookie)).await;
        assert_eq!(given.status(), StatusCode::OK, "{file}");
    }
}

/// Every address a page links to, of those on the site with a query.
fn queried_links(page: &str) -> Vec<String> {
    page.split(" href=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .filter(|href| href.starts_with('/') && href.contains('?'))
        .map(|href| href.replace("&amp;", "&"))
        .collect()
}

/// A crawler following links reaches only so many lists: what narrows one,
/// of which there are endless combinations, is a button. The links left with
/// a query are a build's tags and authors, each naming one search.
#[tokio::test]
async fn filters_are_no_links_to_follow() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    app::ingest::jobs::complete(&site.db, &id).await.unwrap();
    for path in ["/builds", "/builds/adder", "/?category=adder&width=8"] {
        let page = site.get(path, None).await.text().await.unwrap();
        assert!(page.contains(&id), "{path}");
        assert!(page.contains(r#"formaction="/"#), "{path}");
        for link in queried_links(&page) {
            // Versioned pictures and styles, and the narrower page's ways
            // back out of what it is narrowed to.
            if link.starts_with("/static") || !link.starts_with("/?") {
                continue;
            }
            let given = link.matches('=').count();
            assert!(given <= 2, "{path} links to {link}");
            assert!(
                path.contains('?') || !link.contains("status="),
                "{path} links to {link}"
            );
        }
    }
    let board = site.get("/leaderboards/adder", None).await;
    let board = board.text().await.unwrap();
    assert!(board.contains(r#"formaction="/leaderboards/adder"#));
    assert!(
        !queried_links(&board)
            .iter()
            .any(|link| link.starts_with("/leaderboards/"))
    );
    // Sent without scripts, a choice leads to the list it names.
    for to in ["/?category=adder&width=8", "/leaderboards/adder?width=8"] {
        let sent = site.ask(reqwest::Method::POST, to, None).await;
        assert_eq!(sent.status(), StatusCode::SEE_OTHER);
        assert_eq!(location(&sent), to);
    }
}

/// Each category has a page without a query, which its old address leads
/// to and the sitemap names.
#[tokio::test]
async fn a_category_has_a_page_of_its_own() {
    let site = Site::start().await;
    let page = site.get("/builds/adder", None).await;
    assert_eq!(page.status(), StatusCode::OK);
    let page = page.text().await.unwrap();
    assert!(
        page.contains("<title>Adders · RedstoneDB</title>"),
        "{page}"
    );
    let old = site.get("/?category=adder", None).await;
    assert_eq!(old.status(), StatusCode::PERMANENT_REDIRECT);
    assert_eq!(location(&old), "/builds/adder");
    let narrowed = site.get("/builds/adder?width=8", None).await;
    assert_eq!(location(&narrowed), "/?category=adder&width=8");
    for path in ["/builds/no_such_gate", "/builds/adder,subtractor"] {
        let missing = site.get(path, None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{path}");
    }
    let sitemap = site.get("/sitemap.xml", None).await.text().await.unwrap();
    assert!(sitemap.contains("<loc>https://redstonedb.com/builds/adder</loc>"));
    assert!(sitemap.trim_end().ends_with("</urlset>"));
}

/// The builds kept loaded for lists are shared while nothing changes, and
/// loaded again after any write.
#[tokio::test]
async fn listed_builds_follow_every_write() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let listed = builds::Listed::default();
    let ids = async || -> Vec<String> {
        let all = listed.public(&site.db).await.unwrap();
        all.iter().map(|s| s.id.clone()).collect()
    };
    assert!(ids().await.is_empty());
    let id = site.adder(&owner).await;
    assert_eq!(ids().await, std::slice::from_ref(&id));
    let (first, again) = (
        listed.public(&site.db).await.unwrap(),
        listed.public(&site.db).await.unwrap(),
    );
    assert!(Arc::ptr_eq(&first, &again));
    builds::set_visibility(&site.db, &id, Visibility::Private)
        .await
        .unwrap();
    assert!(ids().await.is_empty());
}

/// Someone, or an agent, after many builds is told whom to ask wherever
/// they are likely to look.
#[tokio::test]
async fn scrapers_are_told_whom_to_ask() {
    let site = Site::start().await;
    for path in ["/robots.txt", "/sitemap.xml", "/builds", "/about"] {
        let response = site.get(path, None).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let text = response.text().await.unwrap();
        assert!(text.contains("/llms.txt"), "{path}");
    }
    for path in ["/robots.txt", "/llms.txt", "/about/scraping"] {
        let response = site.get(path, None).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let text = response.text().await.unwrap();
        assert!(text.contains("@embizone"), "{path}");
        assert!(text.contains("/about/scraping"), "{path}");
    }
}

/// Gives `user` `count` builds as downloaded or seen `ago`, such as
/// `-1 hour`, each a copy of build `like`, uploaded by no one.
async fn taken(
    db: &SqlitePool,
    user: &User,
    like: &str,
    table: &str,
    count: usize,
    ago: &str,
) {
    let columns: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM pragma_table_xinfo('build')
         WHERE hidden = 0 AND name NOT IN ('id', 'uploaded_by')",
    )
    .fetch_all(db)
    .await
    .unwrap();
    let columns = columns.join(", ");
    for _ in 0..count {
        let id = Uuid::new_v4().simple().to_string();
        sqlx::query(&format!(
            "INSERT INTO build (id, {columns})
             SELECT ?, {columns} FROM build WHERE id = ?"
        ))
        .bind(&id)
        .bind(like)
        .execute(db)
        .await
        .unwrap();
        let versions: Vec<String> = sqlx::query_scalar(
            "SELECT name FROM pragma_table_xinfo('build_version')
             WHERE hidden = 0 AND name <> 'build_id'",
        )
        .fetch_all(db)
        .await
        .unwrap();
        let versions = versions.join(", ");
        sqlx::query(&format!(
            "INSERT INTO build_version (build_id, {versions})
             SELECT ?, {versions} FROM build_version WHERE build_id = ?"
        ))
        .bind(&id)
        .bind(like)
        .execute(db)
        .await
        .unwrap();
        let (extra, values) = if table == "download" {
            (", version, kind", ", 1, 'file'")
        } else {
            ("", "")
        };
        sqlx::query(&format!(
            "INSERT INTO {table} (build_id, user_id, at{extra})
             VALUES (?, ?, strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?){values})"
        ))
        .bind(&id)
        .bind(user.id)
        .bind(ago)
        .execute(db)
        .await
        .unwrap();
    }
}

async fn alerts(db: &SqlitePool) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM moderation_notice WHERE kind = 'many_builds'",
    )
    .fetch_one(db)
    .await
    .unwrap()
}

/// An account takes so many different builds a day, then is told why and
/// whom to ask; taking one again costs nothing, admins hear of it once,
/// and an admin can raise it to a mod's.
#[tokio::test]
async fn an_account_downloads_so_many_different_builds_a_day() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let admin = common::sign_in(&site.db, "2", "admin").await;
    User::set_role(&site.db, admin.id, Role::Admin)
        .await
        .unwrap();
    let alex = common::sign_in(&site.db, "3", "alex").await;
    let cookie = site.session(&alex).await;
    let id = site.adder(&owner).await;
    let file = format!("/schematics/{id}/download");

    taken(&site.db, &alex, &id, "download", 49, "-1 hour").await;
    assert_eq!(alerts(&site.db).await, 0);
    for _ in 0..2 {
        let given = site.get(&file, Some(&cookie)).await;
        assert_eq!(given.status(), StatusCode::OK);
    }
    assert_eq!(alerts(&site.db).await, 1);
    let admins = site.session(&admin).await;
    let inbox = site.get("/notices", Some(&admins)).await;
    let inbox = inbox.text().await.unwrap();
    assert!(inbox.contains("downloaded 50 different builds"), "{inbox}");
    assert!(inbox.contains("/users/alex"), "{inbox}");

    let spare = common::sign_in(&site.db, "4", "spare").await;
    taken(&site.db, &spare, &id, "download", 1, "-1 hour").await;
    let new: String =
        sqlx::query_scalar("SELECT build_id FROM download WHERE user_id = ?")
            .bind(spare.id)
            .fetch_one(&site.db)
            .await
            .unwrap();
    let new = format!("/schematics/{new}/download");
    let refused = site.get(&new, Some(&cookie)).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.headers().contains_key(header::RETRY_AFTER));
    let page = refused.text().await.unwrap();
    assert!(page.contains("50 different builds a day"), "{page}");
    assert!(page.contains("@embizone"), "{page}");

    User::set_higher_limits(&site.db, alex.id, true)
        .await
        .unwrap();
    let given = site.get(&new, Some(&cookie)).await;
    assert_eq!(given.status(), StatusCode::OK);
}

/// Seeing builds in 3D has a quota of its own, less for an account Discord
/// made lately, though not for the account's own uploads.
#[tokio::test]
async fn an_account_sees_so_many_different_builds_in_3d_a_day() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let id = site.adder(&owner).await;
    let made = time::OffsetDateTime::now_utc().unix_timestamp() - 60 * 60;
    let snowflake = (made * 1000 - 1_420_070_400_000) << 22;
    let new = common::sign_in(&site.db, &snowflake.to_string(), "new").await;
    let old = common::sign_in(&site.db, "2", "old").await;
    let file = format!("/schematics/{id}/download?preview=yes");
    for (user, status) in [
        (&new, StatusCode::TOO_MANY_REQUESTS),
        (&old, StatusCode::OK),
        (&owner, StatusCode::OK),
    ] {
        let count = if user.id == owner.id { 60 } else { 20 };
        taken(&site.db, user, &id, "build_view", count, "-1 hour").await;
        let cookie = site.session(user).await;
        let answer = site.get(&file, Some(&cookie)).await;
        assert_eq!(answer.status(), status, "{}", user.username);
        if status == StatusCode::TOO_MANY_REQUESTS {
            let why = answer.text().await.unwrap();
            assert!(why.starts_with("Your account can see in 3D"), "{why}");
        }
    }
}

/// Downloads started together are counted one by one.
#[tokio::test]
async fn downloads_at_once_do_not_pass_the_quota() {
    let site = Site::start().await;
    let owner = common::sign_in(&site.db, "1", "steve").await;
    let alex = common::sign_in(&site.db, "2", "alex").await;
    let spare = common::sign_in(&site.db, "3", "spare").await;
    let id = site.adder(&owner).await;
    taken(&site.db, &alex, &id, "download", 45, "-1 hour").await;
    taken(&site.db, &spare, &id, "download", 12, "-1 hour").await;
    let ids: Vec<String> =
        sqlx::query_scalar("SELECT build_id FROM download WHERE user_id = ?")
            .bind(spare.id)
            .fetch_all(&site.db)
            .await
            .unwrap();
    let cookie = site.session(&alex).await;
    let site = Arc::new(site);
    let asks: Vec<_> = ids
        .into_iter()
        .map(|id| {
            let (site, cookie) = (Arc::clone(&site), cookie.clone());
            tokio::spawn(async move {
                let file = format!("/schematics/{id}/download");
                site.get(&file, Some(&cookie)).await.status()
            })
        })
        .collect();
    let mut given = 0;
    for ask in asks {
        given += usize::from(ask.await.unwrap() == StatusCode::OK);
    }
    assert_eq!(given, 5);
}

const API_KEY: &str = "a-test-key-long-enough-for-the-build-api";

async fn api_json(request: reqwest::RequestBuilder) -> serde_json::Value {
    request
        .bearer_auth(API_KEY)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap()
}

#[tokio::test]
async fn api_requires_a_configured_key_and_only_accepts_a_bearer() {
    for key in [None, Some(""), Some("short")] {
        let site = Site::with_key(key.map(str::to_owned)).await;
        let response = site
            .client
            .get(format!("{}/api/builds", site.base))
            .bearer_auth(API_KEY)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
    let site = Site::with_key(Some(API_KEY.into())).await;
    let owner = common::sign_in(&site.db, "1", "owner").await;
    let cookie = site.session(&owner).await;
    let url = format!("{}/api/builds", site.base);
    for auth in [
        "Bearer wrong",
        &format!("Bearer {}", "x".repeat(API_KEY.len())),
        &format!("Basic {API_KEY}"),
        &format!("Bearer {API_KEY}x"),
    ] {
        let response = site
            .client
            .get(&url)
            .header(header::AUTHORIZATION, auth)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
    }
    for path in [
        "/api/builds",
        "/api/builds/x",
        "/api/builds/x/schem",
        "/api/builds/x/original",
        "/api/builds/x/refresh",
    ] {
        let method = if path.ends_with("/refresh") {
            reqwest::Method::POST
        } else {
            reqwest::Method::GET
        };
        let response = site.ask(method, path, Some(&cookie)).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn api_search_files_and_refresh_use_the_current_public_build() {
    let site = Site::with_key(Some(API_KEY.into())).await;
    let owner = common::sign_in(&site.db, "1", "owner").await;
    let id = site.adder(&owner).await;
    let url = format!("{}/api/builds", site.base);
    let build = format!("{url}/{id}");
    let list = api_json(site.client.get(format!("{url}?q=adder"))).await;
    assert_eq!(list[0]["id"], id);
    let empty = api_json(site.client.get(format!("{url}?q=multiplier"))).await;
    assert_eq!(empty, serde_json::json!([]));
    let stored = versions::data(&site.db, &id, 1).await.unwrap().unwrap();
    let uploaded = versions::uploaded(&site.db, &id, 1).await.unwrap().unwrap();
    for (path, data) in [("schem", stored), ("original", uploaded)] {
        let response = site
            .client
            .get(format!("{build}/{path}"))
            .bearer_auth(API_KEY)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/octet-stream"
        );
        assert_eq!(response.bytes().await.unwrap(), data);
    }
    app::store::results::clear(&site.db, &id).await.unwrap();
    let refresh = format!("{build}/refresh");
    assert_eq!(
        site.client
            .get(&refresh)
            .bearer_auth(API_KEY)
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
    let before = api_json(site.client.get(&build)).await;
    assert!(before["report"].is_null());
    let updated = api_json(site.client.post(&refresh)).await;
    assert_eq!(updated["id"], id);
    assert_eq!(updated["version"], 1);
    assert_eq!(updated["report"]["outcome"], "ran");
    let saved = api_json(site.client.get(&build)).await;
    assert_eq!(updated, saved);
}

#[tokio::test]
async fn api_hides_private_and_unlisted_builds_even_with_a_key() {
    let site = Site::with_key(Some(API_KEY.into())).await;
    let owner = common::sign_in(&site.db, "1", "owner").await;
    let id = site.adder(&owner).await;
    let url = format!("{}/api/builds", site.base);
    for visibility in [Visibility::Private, Visibility::Unlisted] {
        builds::set_visibility(&site.db, &id, visibility)
            .await
            .unwrap();
        let list = api_json(site.client.get(&url)).await;
        assert_eq!(list, serde_json::json!([]));
        for suffix in ["", "/schem", "/original", "/refresh"] {
            let path = format!("{url}/{id}{suffix}");
            let request = if suffix == "/refresh" {
                site.client.post(path)
            } else {
                site.client.get(path)
            };
            let response = request.bearer_auth(API_KEY).send().await.unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND);
        }
    }
}
