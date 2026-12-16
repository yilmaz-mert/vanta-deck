//! Stopping a backup that runs.
//!
//! # Interface
//! - [`CancelToken`]: one switch, off until [`CancelToken::cancel`]. Clones are
//!   the same switch; it never goes back. The default one is never cancelled.
//! - [`CancelToken::child`]: a switch of its own that is also on when its
//!   parent is ("back up all" and the game it is at).
//! - [`CancelToken::check`] for blocking loops; [`CancelToken::run`] for
//!   network waits, which it drops on the spot.
//!
//! Both answer with `AppError::Cancelled`, which is an outcome the user chose
//! and not a failure: nothing is recorded or announced as one.
//!
//! [`CancelToken::run`] must not wrap work that goes on after its future is
//! dropped and still matters (a blocking task writing the temporary archive):
//! that kind asks [`CancelToken::check`] itself and is waited for.

use std::future::Future;
use std::sync::Arc;

use tokio::sync::watch;

use crate::core::error::{AppError, AppResult};

#[derive(Debug, Clone)]
pub struct CancelToken {
    own: Arc<watch::Sender<bool>>,
    above: Option<Arc<watch::Sender<bool>>>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self { own: Arc::new(watch::Sender::new(false)), above: None }
    }
}

/// Ends once `switch` is on. Its sender is held by the caller's token, so the
/// wait cannot end any other way.
async fn on(switch: &watch::Sender<bool>) {
    let _ = switch.subscribe().wait_for(|on| *on).await;
}

impl CancelToken {
    /// Cancelled on its own, or together with `self`.
    pub fn child(&self) -> Self {
        Self { own: Arc::new(watch::Sender::new(false)), above: Some(self.own.clone()) }
    }

    pub fn cancel(&self) {
        self.own.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.own.borrow() || self.above.as_ref().is_some_and(|above| *above.borrow())
    }

    pub fn check(&self) -> AppResult<()> {
        if self.is_cancelled() { Err(AppError::Cancelled) } else { Ok(()) }
    }

    /// Resolves once cancelled; also when that happened before.
    pub async fn cancelled(&self) {
        match &self.above {
            None => on(&self.own).await,
            Some(above) => tokio::select! {
                () = on(&self.own) => {}
                () = on(above) => {}
            },
        }
    }

    /// `work`, or `Cancelled` as soon as the switch is on. Work that is done
    /// counts even if the switch went on in the same moment.
    pub async fn run<T>(&self, work: impl Future<Output = AppResult<T>>) -> AppResult<T> {
        self.check()?;
        tokio::select! {
            biased;
            done = work => done,
            () = self.cancelled() => Err(AppError::Cancelled),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn a_wait_ends_the_moment_it_is_cancelled() {
        let token = CancelToken::default();
        let same = token.clone();
        let waiting = tokio::spawn(async move {
            same.run(async {
                tokio::time::sleep(Duration::from_secs(60)).await;
                Ok(())
            })
            .await
        });
        tokio::task::yield_now().await;
        token.cancel();
        let ended = tokio::time::timeout(Duration::from_secs(5), waiting).await;
        assert!(matches!(ended, Ok(Ok(Err(AppError::Cancelled)))));
    }

    #[tokio::test]
    async fn cancelled_before_it_began_never_begins() {
        let token = CancelToken::default();
        token.cancel();
        let mut began = false;
        let result = token
            .run(async {
                began = true;
                Ok(())
            })
            .await;
        assert!(matches!(result, Err(AppError::Cancelled)));
        assert!(!began);
        // A late listener is told too.
        assert!(tokio::time::timeout(Duration::from_secs(5), token.cancelled()).await.is_ok());
    }

    #[tokio::test]
    async fn finished_work_is_not_thrown_away() {
        let token = CancelToken::default();
        let inner = token.clone();
        let result = token
            .run(async move {
                inner.cancel();
                Ok(7)
            })
            .await;
        assert!(matches!(result, Ok(7)));
    }

    #[tokio::test]
    async fn a_child_follows_its_parent_but_not_the_other_way_round() {
        let all = CancelToken::default();
        let (first, second) = (all.child(), all.child());
        first.cancel();
        assert!(first.is_cancelled() && !second.is_cancelled() && !all.is_cancelled());
        all.cancel();
        assert!(second.is_cancelled() && all.child().is_cancelled(), "one made afterwards is cancelled too");
        assert!(tokio::time::timeout(Duration::from_secs(5), second.cancelled()).await.is_ok());
    }
}
