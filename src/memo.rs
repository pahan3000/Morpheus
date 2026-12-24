//! Short-lived cache for the questions a screen asks while it is drawn (is a tool installed, what is in a
//! folder). A screen is drawn many times a second; the disk must not be asked every time.

use std::any::Any;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

type Store = HashMap<String, (Instant, Box<dyn Any + Send>)>;
static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// The value under `key` if it is younger than `ttl`, else `make()`. The lock is not held while making it.
pub fn get<T: Clone + Send + 'static>(key: &str, ttl: Duration, make: impl FnOnce() -> T) -> T {
    // tests change the disk and expect to see it at once
    if cfg!(test) {
        return make();
    }
    if let Some((t, v)) = STORE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Store::new).get(key)
        && t.elapsed() < ttl
        && let Some(v) = v.downcast_ref::<T>()
    {
        return v.clone();
    }
    let v = make();
    STORE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Store::new).insert(key.to_string(), (Instant::now(), Box::new(v.clone())));
    v
}

/// Forget everything, after something was changed by hand.
pub fn clear() {
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
