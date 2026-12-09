//! The open data set: one store, held for as long as the window shows it (it also holds the file lock, so the
//! 1.x program and a second window can't write at the same time). Which data sets exist is in the list of
//! data sets (`core::datasets`); the most recently used one opens on start.

use std::sync::{Mutex, MutexGuard};

use dienstwerk_core::config;
use dienstwerk_core::datasets::{self, Registry};
use dienstwerk_core::sync::store::Store;

use crate::error::{ApiError, ApiResult};

/// Why no data set is open.
#[derive(Debug, Clone)]
pub enum Closed {
    /// Not set up on this device yet (first-run wizard).
    NotConfigured,
    /// Opening failed (message for the user).
    Failed(String),
}

#[derive(Debug)]
pub struct Session {
    pub store: Result<Store, Closed>,
    /// Key of the open data set in the list of data sets.
    pub key: Option<String>,
}

impl Session {
    pub fn closed() -> Session {
        Session {
            store: Err(Closed::NotConfigured),
            key: None,
        }
    }

    /// Open the most recently used data set (the main one on first start of 2.0).
    pub fn open_recent() -> Session {
        let registry = match Registry::load() {
            Ok(r) => r,
            Err(e) => {
                return Session {
                    store: Err(Closed::Failed(e.to_string())),
                    key: None,
                };
            }
        };
        match registry.most_recent() {
            Some(entry) => Session::open_key(&entry.key.clone()),
            None => Session::closed(),
        }
    }

    /// Open a data set of the list and remember it as the most recently used.
    pub fn open_key(key: &str) -> Session {
        let store = open(key).map_err(Closed::Failed);
        Session {
            store,
            key: Some(key.to_owned()),
        }
    }

    /// An already opened store (after setting it up).
    pub fn with(store: Store, key: &str) -> Session {
        remember(key);
        Session {
            store: Ok(store),
            key: Some(key.to_owned()),
        }
    }
}

fn remember(key: &str) {
    let result = Registry::load().and_then(|mut r| {
        r.touch(key);
        r.save()
    });
    if let Err(e) = result {
        log::warn!("Liste der Datenbestände nicht gespeichert: {e}");
    }
}

fn open(key: &str) -> Result<Store, String> {
    let text = |e: &dyn std::fmt::Display| e.to_string();
    let registry = Registry::load().map_err(|e| text(&e))?;
    let entry = registry
        .get(key)
        .ok_or_else(|| "Diesen Datenbestand gibt es nicht mehr in der Liste.".to_owned())?;
    let device =
        config::load_or_create_device(&config::state_dir().map_err(|e| text(&e))?, None).map_err(|e| text(&e))?;
    let state_dir = datasets::state_dir_for(key).map_err(|e| text(&e))?;
    let mut store = Store::new(&entry.data_dir, state_dir, device).map_err(|e| text(&e))?;
    store.open().map_err(|e| text(&e))?;
    remember(key);
    log::info!("Datenbestand „{}“ geöffnet: {}", entry.label, entry.data_dir.display());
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

    /// The key of the open data set (in the list of data sets).
    pub fn key(&self) -> Option<String> {
        self.lock().key.clone()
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

    /// Publish pending changes and release the data set (closing the window or switching data sets).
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

    /// Switch to another data set of the list.
    pub fn switch(&self, key: &str) {
        self.close();
        *self.lock() = Session::open_key(key);
    }
}
