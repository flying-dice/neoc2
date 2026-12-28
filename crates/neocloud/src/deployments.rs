//! What operators do with apps. It keeps them in a [`Store`], so that they are there again after a restart.

use std::{
    future::Future,
    io::{self, Write},
    sync::Arc,
};

use tokio::{sync::Mutex, task::spawn_blocking};

use crate::{
    app::{App, Name},
    apps::{AnyError, Apps, NotStarted, State},
    body::Body,
};

/// What went wrong with a change of a [`Store`].
pub enum NotStored {
    /// It has changed nothing.
    Failed(AnyError),
    /// The store has not answered whether it has made the change.
    Unsure(AnyError),
}

/// Where deployed apps are kept. Each change is made as a whole or not at all, and none takes for ever.
pub trait Store: Send + Sync + 'static {
    /// In place of an earlier one with this name.
    fn save(&self, app: &App) -> impl Future<Output = Result<(), NotStored>> + Send;
    fn all(&self) -> impl Future<Output = Result<Vec<App>, AnyError>> + Send;
    /// Nothing happens if there is none.
    fn remove(&self, name: &Name) -> impl Future<Output = Result<(), NotStored>> + Send;
}

pub struct Deployments<S> {
    pub apps: Arc<Apps>,
    store: S,
    /// Held by each change, so that the store and the running apps get changes in the same order.
    changing: Mutex<()>,
}

pub enum NotDeployed {
    /// With what is wrong with the app.
    DoesNotRun(String),
    NotStored(NotStored),
}

impl<S: Store> Deployments<S> {
    pub fn new(apps: Arc<Apps>, store: S) -> Self {
        Self {
            apps,
            store,
            changing: Mutex::default(),
        }
    }

    /// Starts all apps that are kept. This returns before they run, and requests for an app wait until it has started.
    pub async fn restore(self: &Arc<Self>) -> Result<(), AnyError> {
        let apps = self.store.all().await?;
        for app in &apps {
            self.apps.set(app.name.clone(), State::Starting);
        }
        let this = self.clone();
        tokio::spawn(async move {
            // One after the other, because each uses all cores while it starts, and has a limit for its time.
            for app in apps {
                this.start_again(app).await;
            }
        });
        Ok(())
    }

    async fn start_again(&self, app: App) {
        let _changing = self.changing.lock().await;
        let name = app.name.clone();
        if !matches!(self.apps.get(&name), Some(State::Starting)) {
            // An operator was faster.
            return;
        }
        let state = self.apps.start(Arc::new(app)).await;
        let state = state.unwrap_or_else(|problem| {
            // Goes on if nobody can read it.
            let _ = writeln!(io::stderr(), "{problem}");
            State::Failed
        });
        self.apps.set(name, state);
    }

    /// Returns once the app gets the requests for its URL. `archive` is the one of [`App::from_archive`].
    pub async fn deploy(&self, name: Name, archive: Body) -> Result<(), NotDeployed> {
        // While others wait here, they hold no more than their archives, which have a limit.
        let _changing = self.changing.lock().await;
        let unpacked = spawn_blocking(move || App::from_archive(name, archive.as_ref())).await;
        let app = unpacked.unwrap_or_else(|error| Err(error.to_string()));
        let app = Arc::new(app.map_err(NotDeployed::DoesNotRun)?);
        let started = self.apps.start(app.clone()).await;
        let started = started.map_err(|problem| match problem {
            NotStarted::App(problem) => NotDeployed::DoesNotRun(problem),
            NotStarted::Database(_, error) => NotDeployed::NotStored(NotStored::Failed(error)),
        })?;
        let saved = self.store.save(&app).await;
        saved.map_err(NotDeployed::NotStored)?;
        self.apps.set(app.name.clone(), started);
        Ok(())
    }

    /// `false` if there is none.
    pub async fn remove(&self, name: &Name) -> Result<bool, NotStored> {
        let _changing = self.changing.lock().await;
        self.store.remove(name).await?;
        Ok(self.apps.remove(name))
    }
}
