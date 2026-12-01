//! Process-wide state per `session` key, for the stateful crates.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One state of type `T` per session key.
pub struct Registry<T> {
    cell: OnceLock<Mutex<HashMap<String, T>>>,
}

impl<T: Send + 'static> Registry<T> {
    pub const fn new() -> Self {
        Registry { cell: OnceLock::new() }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, T>> {
        // A panic inside a command poisons the lock; the state itself stays usable.
        self.cell.get_or_init(|| Mutex::new(HashMap::new())).lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs `f` on the session's state, made by `make` when absent.
    pub fn with<R>(&self, session: &str, make: impl FnOnce() -> T, f: impl FnOnce(&mut T) -> R) -> R {
        let mut map = self.lock();
        let state = map.entry(session.to_string()).or_insert_with(make);
        f(state)
    }

    /// Runs `f` on the session's state when there is one.
    pub fn get<R>(&self, session: &str, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        let mut map = self.lock();
        map.get_mut(session).map(f)
    }

    /// Replaces the session's state.
    pub fn put(&self, session: &str, state: T) {
        self.lock().insert(session.to_string(), state);
    }

    pub fn remove(&self, session: &str) -> bool {
        self.lock().remove(session).is_some()
    }

    pub fn clear(&self) -> usize {
        let mut map = self.lock();
        let n = map.len();
        map.clear();
        n
    }
}
