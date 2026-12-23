//! How many streams each user has open.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::timeout,
};

use crate::UserId;

/// How long a new stream waits for another one to end. When a page is loaded again, the server can
/// hear of the new stream before it notices the end of the old one.
const PATIENCE: Duration = Duration::from_secs(1);

/// Limits the streams of each user.
///
/// Each of them keeps a connection for minutes. Without a limit, one user could take all the file
/// descriptors of the server, and then no collector could connect any more.
#[derive(Debug)]
pub struct Streams {
    limit: usize,
    /// Never removed. There are only as many as users.
    free: Mutex<HashMap<UserId, Arc<Semaphore>>>,
}

/// The place of one stream, free again when this is dropped.
#[derive(Debug)]
#[must_use = "the place is free again when this is dropped"]
pub struct Place {
    _permit: OwnedSemaphorePermit,
}

impl Streams {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            free: Mutex::default(),
        }
    }

    /// `None` if the user has too many.
    pub async fn place(&self, user: UserId) -> Option<Place> {
        let free = {
            let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
            let new = || Arc::new(Semaphore::new(self.limit));
            free.entry(user).or_insert_with(new).clone()
        };
        let permit = timeout(PATIENCE, free.acquire_owned()).await.ok()?;
        // Never closed.
        permit.ok().map(|permit| Place { _permit: permit })
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::{Instant, sleep};

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn each_user_has_a_limit() {
        let streams = Streams::new(2);
        let (alice, bob) = (UserId(1), UserId(2));
        let first = streams.place(alice).await.unwrap();
        let _second = streams.place(alice).await.unwrap();
        let _other = streams.place(bob).await.unwrap();
        let started = Instant::now();
        assert!(streams.place(alice).await.is_none());
        assert_eq!(started.elapsed(), PATIENCE);
        drop(first);
        assert!(streams.place(alice).await.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn a_stream_that_is_just_ending_makes_place_for_the_next() {
        let streams = Streams::new(1);
        let old = streams.place(UserId(1)).await.unwrap();
        let end = async {
            sleep(PATIENCE / 2).await;
            drop(old);
        };
        let (new, ()) = tokio::join!(streams.place(UserId(1)), end);
        assert!(new.is_some());
    }
}
