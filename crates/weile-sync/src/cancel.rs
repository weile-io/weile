//! Geordneter Abbruch einer Kopplung oder eines Beitritts.

use std::sync::Arc;

use tokio::sync::watch;

use crate::{Result, SyncError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Cancelled,
    /// Es gibt kein Zurück mehr.
    Closed,
}

/// Bricht eine Kopplung oder einen Beitritt ab. Anders als beim Fallenlassen des Futures endet der
/// Ablauf so, dass das andere Gerät dieses nicht gekoppelt behält; das dauert höchstens ein paar
/// Sekunden, und erst sein Ergebnis sagt, was daraus wurde. Je Versuch ein neuer; Klone gehören
/// zusammen.
#[derive(Debug, Clone)]
pub struct Cancel(Arc<watch::Sender<State>>);

impl Default for Cancel {
    fn default() -> Self {
        Self(Arc::new(watch::channel(State::Open).0))
    }
}

impl Cancel {
    /// `false`: Es ist zu spät (beim Beitritt ab [`crate::JoinPhase::Replacing`]).
    pub fn cancel(&self) -> bool {
        self.go(State::Cancelled)
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow() == State::Cancelled
    }

    /// Ab jetzt wird nicht mehr abgebrochen. `false`: Es ist schon geschehen.
    pub(crate) fn close(&self) -> bool {
        self.go(State::Closed)
    }

    /// Entweder abbrechen oder schließen, was zuerst kommt.
    fn go(&self, to: State) -> bool {
        self.0.send_if_modified(|s| {
            let open = *s == State::Open;
            if open {
                *s = to;
            }
            open
        });
        *self.0.borrow() == to
    }

    /// Kehrt mit dem Abbruch zurück, sonst nie.
    pub async fn cancelled(&self) {
        let mut state = self.0.subscribe();
        if state.wait_for(|s| *s == State::Cancelled).await.is_err() {
            std::future::pending::<()>().await;
        }
    }

    /// `work`, bis abgebrochen wird; dann wird es fallen gelassen.
    pub(crate) async fn or<T>(
        &self,
        work: impl std::future::Future<Output = Result<T>>,
    ) -> Result<T> {
        tokio::select! {
            biased;
            _ = self.cancelled() => Err(SyncError::Cancelled),
            r = work => r,
        }
    }
}
