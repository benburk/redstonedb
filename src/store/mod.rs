//! The database: every query, one module for each table or group of
//! tables. What the rows mean lives with the types they fill.

pub mod activity;
pub mod builds;
pub mod notices;
pub mod players;
pub mod quota;
pub mod reports;
pub mod results;
pub mod sessions;
pub mod similarity;
pub mod tags;
pub mod users;
pub mod versions;
