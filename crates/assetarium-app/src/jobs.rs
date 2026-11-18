//! Background jobs (§19.5.8): `analyze` and `thumbs` from `asset_catalog`, one at a time each,
//! budget-free, cancellable between files, emitting `JobProgress` at most 4 times a second and a
//! `CatalogChanged` when the index generation moves. Owner: WP-61.

use crate::dto::JobStatus;

pub struct Jobs {
    _private: (),
}

impl Jobs {
    pub fn status(&self) -> Vec<JobStatus> {
        todo!("WP-61")
    }
}
