//! Accounts, made at a person's first Discord login, each with a role, and
//! the Minecraft name they give on their profile. One name belongs to one
//! account, whatever its capitals; once an admin confirms it, the account
//! may edit the builds crediting it as author.

use uuid::Uuid;

use crate::build::{Build, Visibility};

/// The account of `RedstoneDB` itself, the author of the versions the site
/// makes, as when it takes out a build's unused blocks. No one signs in as
/// it, and it is listed among no accounts.
pub const REDSTONEDB: Uuid = Uuid::from_u128(0xdb);

/// What an account may do. Each role can do everything the ones before it
/// can.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    /// Uploads builds.
    User,
    /// Also edits, merges, and deletes public builds, makes new tags, and
    /// manages upload restrictions for users.
    Mod,
    /// Also manages hidden builds, sets roles, and restores deleted builds
    /// from the moderation log.
    Admin,
}

impl Role {
    pub const ALL: [Role; 3] = [Role::User, Role::Mod, Role::Admin];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Mod => "mod",
            Role::Admin => "admin",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Role::ALL.into_iter().find(|role| role.as_str() == text)
    }
}

#[derive(Debug, Clone)]
pub struct User {
    pub id: Uuid,
    pub discord_id: String,
    /// The Discord username, refreshed at each login.
    pub username: String,
    pub display_name: Option<String>,
    /// The Discord avatar's hash.
    pub avatar: Option<String>,
    pub role: Role,
    /// The reason staff restricted this account from uploading, if active.
    pub upload_restriction: Option<String>,
    pub unread_notices: bool,
    /// Whether an admin gave the account a mod's limits on taking builds.
    pub higher_limits: bool,
    /// The in-game name the person gave, if any.
    pub minecraft_name: Option<String>,
    /// Whether an admin has confirmed the Minecraft name is the person's.
    pub minecraft_verified: bool,
    /// The player behind the Minecraft name, as Mojang knows them.
    pub minecraft_uuid: Option<String>,
    /// When the account joined: its first login, or a best guess for one
    /// from before join dates were kept.
    pub created_at: String,
}

/// What is known of an account's Schemati session, from Schemati's last
/// answer with it, so it can be shown without asking again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchematiLink {
    /// The player whose folder it opened, once Schemati has said.
    pub player: Option<String>,
    /// When Schemati last answered with it, in seconds since 1970; `None`
    /// for a session given before this was kept, until it next answers.
    pub checked: Option<i64>,
    /// Whether Schemati has said it no longer knows the session.
    pub expired: bool,
}

impl User {
    /// Whether the account may submit builds and versions.
    pub fn can_upload(&self) -> bool {
        self.upload_restriction.is_none()
    }

    /// Staff manage upload restrictions for accounts below their role.
    pub fn may_restrict_uploads(&self, account: &User) -> bool {
        self.role > account.role && account.id != REDSTONEDB
    }

    /// Whether the account may take more builds, and faster, than most:
    /// staff, and those an admin trusts to.
    pub fn has_higher_limits(&self) -> bool {
        self.higher_limits || self.role >= Role::Mod
    }

    /// Whether the account may edit any public build's details and tags.
    pub fn can_edit(&self) -> bool {
        self.role >= Role::Mod
    }

    /// An uploader or admin can manage a hidden build. Public builds
    /// can also be edited by a mod or an author with a confirmed name.
    pub fn may_edit(&self, s: &Build) -> bool {
        self.manages_hidden(s)
            || (s.entry.visibility == Visibility::Public
                && (self.can_edit() || self.built(s)))
    }

    /// Whether the account may restore an earlier version of the build:
    /// its uploader, an admin, or a mod for a public build.
    pub fn may_restore(&self, s: &Build) -> bool {
        self.can_upload()
            && (self.manages_hidden(s)
                || (s.entry.visibility == Visibility::Public
                    && self.can_delete()))
    }

    /// Whether the account uploaded the build through the site.
    pub fn uploaded(&self, s: &Build) -> bool {
        s.entry.uploader.as_deref() == Some(self.username.as_str())
    }

    /// Whether the build credits the account's confirmed Minecraft name as
    /// an author.
    pub fn built(&self, s: &Build) -> bool {
        self.minecraft_verified
            && self.minecraft_name.as_deref().is_some_and(|own| {
                s.credits
                    .authors
                    .iter()
                    .any(|name| name.eq_ignore_ascii_case(own))
            })
    }

    /// Whether acting on this build is a staff action on someone's upload
    /// or on an imported build.
    pub fn moderates(&self, s: &Build) -> bool {
        self.can_edit() && !self.uploaded(s)
    }

    /// Whether the account may delete any public build.
    pub fn can_delete(&self) -> bool {
        self.role >= Role::Mod
    }

    /// Whether the account may make a tag not yet on the list: a mod's or
    /// admin's.
    pub fn can_create_tags(&self) -> bool {
        self.role >= Role::Mod
    }

    /// Whether the account may delete this build: its uploader, an admin,
    /// or a mod for a public build.
    pub fn may_delete(&self, s: &Build) -> bool {
        (self.moderates(s) || !s.entry.visibility_held)
            && (self.manages_hidden(s)
                || (s.entry.visibility == Visibility::Public
                    && self.can_delete()))
    }

    /// Whether the account may discover and manage a non-public build.
    pub fn manages_hidden(&self, s: &Build) -> bool {
        self.is_admin() || self.uploaded(s)
    }

    /// Whether the account can change this build to `visibility`.
    pub fn may_set_visibility(
        &self,
        s: &Build,
        visibility: Visibility,
    ) -> bool {
        self.may_edit(s)
            && (self.moderates(s)
                || !s.entry.visibility_held
                || s.entry.visibility == visibility)
            && (self.can_upload()
                || s.entry.visibility == Visibility::Public
                || s.entry.visibility == visibility
                || visibility == Visibility::Private)
    }

    pub fn is_admin(&self) -> bool {
        self.role == Role::Admin
    }

    /// The name to show: the Minecraft name, as players know each other,
    /// else the Discord display name, else the username.
    pub fn name(&self) -> &str {
        self.minecraft_name
            .as_deref()
            .or(self.display_name.as_deref())
            .unwrap_or(&self.username)
    }

    /// The Discord avatar's image address, when the account has one.
    pub fn avatar_url(&self) -> Option<String> {
        self.avatar.as_ref().map(|hash| {
            format!(
                "https://cdn.discordapp.com/avatars/{}/{hash}.png?size=64",
                self.discord_id
            )
        })
    }
}

/// Whether `viewer` can open build `s` from a link.
pub fn can_view(viewer: Option<&User>, s: &Build) -> bool {
    s.entry.visibility != Visibility::Private
        || viewer.is_some_and(|user| user.manages_hidden(s))
}
