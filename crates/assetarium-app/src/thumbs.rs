//! Thumbnail worker pool (§19.5.5): Iconarium's priority queue reduced to two lanes (visible,
//! nearby) plus waiters per (asset, size); N = max(1, cores - 1) workers, each with a 16 MiB
//! stack. A request for something already queued joins its waiters. Owner: WP-61.

use asset_catalog::preview::Thumb;

pub type Waiter = Box<dyn FnOnce(Result<Thumb, String>) + Send>;

pub struct ThumbPool {
    _private: (),
}

impl ThumbPool {
    pub fn request(&self, asset: &str, size: u32, waiter: Waiter) {
        let _ = (asset, size, waiter);
        todo!("WP-61")
    }

    pub fn set_viewport(&self, visible: &[String], nearby: &[String]) {
        let _ = (visible, nearby);
        todo!("WP-61")
    }

    pub fn shutdown(&self) {
        todo!("WP-61")
    }
}
