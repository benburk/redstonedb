//! A build's entry on the site.

/// A build's entry on the site: who added it and when, how it has been
/// received, and who sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// The username of the account that uploaded it through the site.
    pub uploader: Option<String>,
    /// That account as people know it: its Minecraft name, else its
    /// username.
    pub uploader_name: Option<String>,
    /// The in-game name of whoever imported the build.
    pub imported_by: Option<String>,
    pub added_at: String,
    /// When a person last changed its details; `None` if never.
    pub edited_at: Option<String>,
    /// How many times it has been downloaded.
    pub downloads: i64,
    /// How many people have favourited it.
    pub favorites: i64,
    pub visibility: Visibility,
    /// Whether staff require an admin to release the visibility setting.
    pub visibility_held: bool,
    /// Whether it was deleted, kept for an admin to restore; only the
    /// moderation log loads one.
    pub deleted: bool,
}

/// How people can find and open a build.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "TEXT", rename_all = "lowercase")]
pub enum Visibility {
    /// Listed for everyone.
    #[default]
    Public,
    /// Anyone with the link can open it.
    Unlisted,
    /// Only the uploader and administrators can open it.
    Private,
}

impl Visibility {
    pub const ALL: [Self; 3] = [Self::Public, Self::Unlisted, Self::Private];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Unlisted => "unlisted",
            Self::Private => "private",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Public => "Public",
            Self::Unlisted => "Unlisted",
            Self::Private => "Private",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.name() == name)
    }
}
