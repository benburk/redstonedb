//! Stored builds, loaded together with everything that hangs off them, and
//! the writes that change them. What a build is lives in [`crate::build`];
//! its files live in its versions.

mod listed;
mod load;
mod write;

pub(crate) use load::{get_in, get_many_in, get_with_deleted_in};
pub(crate) use write::hide;

pub use listed::Listed;
pub use load::{
    all, all_people, descriptions, get, get_many, get_many_with_deleted,
    get_viewable, hidden_uploads, ids_with_prefix, public, public_category,
};
pub(crate) use write::set_details_in;
pub use write::{
    DownloadKind, New, count_download, delete, favorite_count, favorited,
    favorites, insert, log_download, purge, restore, set_details, set_favorite,
    set_flags, set_import_details, set_specs, set_stacking, set_visibility,
    set_widened, undelete,
};
