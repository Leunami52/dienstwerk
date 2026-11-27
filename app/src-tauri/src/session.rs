//! The open data set: one store, held for as long as the window is open (it also holds the file lock, so the
//! 1.x program and a second window can't write at the same time).

use std::sync::{Mutex, MutexGuard};

use dienstwerk_core::config;
use dienstwerk_core::sync::store::Store;

use crate::error::{ApiError, ApiResult};

/// Why no data set is open.
#[derive(Debug, Clone)]
pub enum Closed {
    /// Not set up on this device yet (first-run wizard, C2).
    NotConfigured,
    /// Opening failed (message for the user).
    Failed(String),
}

#[derive(Debug)]
pub struct Session {
    pub store: Result<Store, Closed>,
}

impl Session {
    /// Open the data set configured on this device.
    pub fn open_configured() -> Session {
        Session { store: open() }
    }

    pub fn closed() -> Session {
        Session {
            store: Err(Closed::NotConfigured),
        }
    }
}

fn open() -> Result<Store, Closed> {
    let fail = |e: &dyn std::fmt::Display| Closed::Failed(e.to_string());
    let cfg = config::load_config().map_err(|e| fail(&e))?;
    let Some(data_dir) = cfg.data_dir else {
        return Err(Closed::NotConfigured);
    };
    let state_dir = config::state_dir().map_err(|e| fail(&e))?;
    let device = config::load_or_create_device(&state_dir, None).map_err(|e| fail(&e))?;
    let mut store = Store::new(data_dir, state_dir, device).map_err(|e| fail(&e))?;
    store.open().map_err(|e| fail(&e))?;
    Ok(store)
}

/// The app's state: the session behind a lock (commands run on several threads).
#[derive(Debug)]
pub struct AppState(pub Mutex<Session>);

impl AppState {
    pub fn lock(&self) -> MutexGuard<'_, Session> {
        // A poisoned lock means a command panicked while holding it; the session itself is still usable.
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Run `f` with the open store.
    pub fn with_store<T>(&self, f: impl FnOnce(&mut Store) -> ApiResult<T>) -> ApiResult<T> {
        let mut session = self.lock();
        match &mut session.store {
            Ok(store) => f(store),
            Err(Closed::NotConfigured) => Err(ApiError::new("Noch kein Datenbestand eingerichtet.")),
            Err(Closed::Failed(message)) => Err(ApiError::new(message.clone())),
        }
    }

    /// Publish pending changes and release the data set (when the window closes).
    pub fn close(&self) {
        let mut session = self.lock();
        if let Ok(store) = &mut session.store {
            if let Err(e) = store.sync() {
                log::warn!("Beim Schließen nicht übertragen: {e}");
            }
            for message in store.messages.drain(..) {
                log::info!("Hinweis: {message}");
            }
        }
        *session = Session::closed();
    }
}
