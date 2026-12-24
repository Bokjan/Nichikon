use std::sync::Arc;

use anyhow::anyhow;
use argon2::{Argon2, PasswordVerifier as _, password_hash};
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    task::spawn_blocking,
    time::timeout,
};

use crate::{
    LoginLimits,
    accounts::{self, MAX_PASSWORD_BYTES},
};

/// Compared with the password if there is no user with the given name, so that the time for the
/// answer does not tell which names exist. It has the parameters of the hashes of real users and
/// fits no known password.
const NOBODY: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA\
                      $AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

/// Calculates the hashes of passwords, a few at a time: each takes a lot of memory and a processor, on purpose.
#[derive(Clone)]
pub struct Passwords {
    turns: Arc<Semaphore>,
    limits: LoginLimits,
}

/// The right to calculate hashes, one after the other.
pub struct Turn(OwnedSemaphorePermit);

impl Passwords {
    pub fn new(limits: LoginLimits) -> Self {
        Self {
            turns: Arc::new(Semaphore::new(limits.hashes)),
            limits,
        }
    }

    /// Waits until a hash may be calculated. `None` if that takes too long.
    pub async fn turn(&self) -> Option<Turn> {
        let turn = Arc::clone(&self.turns).acquire_owned();
        let turn = timeout(self.limits.hash_wait, turn).await.ok()?;
        turn.ok().map(Turn)
    }
}

impl Turn {
    /// Whether the password belongs to the hash. Takes the same time without a hash, and for a
    /// password that is too long to be right.
    pub async fn verify(self, password: String, hash: Option<String>) -> anyhow::Result<bool> {
        self.calculate(move || verify(&password, hash.as_deref()))
            .await
    }

    /// The hash of a new password.
    pub async fn hash(self, password: String) -> anyhow::Result<String> {
        self.calculate(move || accounts::hash_password(&password))
            .await
    }

    /// The hash of a new password if the present one belongs to `hash`, and otherwise `None`.
    pub async fn replace(
        self,
        present: String,
        hash: Option<String>,
        new: String,
    ) -> anyhow::Result<Option<String>> {
        self.calculate(move || {
            let is_right = verify(&present, hash.as_deref())?;
            is_right.then(|| accounts::hash_password(&new)).transpose()
        })
        .await
    }

    async fn calculate<T: Send + 'static>(
        self,
        calculation: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
    ) -> anyhow::Result<T> {
        spawn_blocking(move || {
            // Held until the calculation ends, even if the client does not wait for it.
            let _turn = self.0;
            calculation()
        })
        .await?
    }
}

fn verify(password: &str, hash: Option<&str>) -> anyhow::Result<bool> {
    let possible = hash.is_some() && password.len() <= MAX_PASSWORD_BYTES;
    let password = if password.len() <= MAX_PASSWORD_BYTES {
        password.as_bytes()
    } else {
        &[]
    };
    match Argon2::default().verify_password(password, hash.unwrap_or(NOBODY)) {
        Ok(()) => Ok(possible),
        Err(password_hash::Error::PasswordInvalid) => Ok(false),
        Err(error) => Err(anyhow!("cannot check a password: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use argon2::PasswordHash;

    use super::*;

    fn hash(password: &str) -> String {
        accounts::hash_password(password).unwrap()
    }

    async fn verify(password: &str, hash: Option<String>) -> bool {
        let turn = Passwords::new(LoginLimits::default()).turn().await;
        turn.unwrap().verify(password.into(), hash).await.unwrap()
    }

    #[tokio::test]
    async fn only_the_right_password_is_accepted() {
        let real = hash("made up password");
        assert!(verify("made up password", Some(real.clone())).await);
        assert!(!verify("made up Password", Some(real)).await);
        assert!(!verify("made up password", None).await);
        // One that nobody can have, because it is too long. It is not hashed.
        let long = "x".repeat(MAX_PASSWORD_BYTES + 1);
        assert!(!verify(&long, Some(hash(&long))).await);
        assert!(!verify(&long, Some(hash(""))).await);
    }

    #[tokio::test]
    async fn a_password_is_replaced_only_by_somebody_who_knows_it() {
        let passwords = Passwords::new(LoginLimits::default());
        let replace = async |present: &str, hash: Option<String>| {
            let turn = passwords.turn().await.unwrap();
            let new = turn.replace(present.into(), hash, "another password".into());
            new.await.unwrap()
        };
        let real = hash("made up password");
        let new = replace("made up password", Some(real.clone())).await;
        assert!(verify("another password", new).await);
        assert_eq!(replace("wrong password", Some(real)).await, None);
        assert_eq!(replace("made up password", None).await, None);
    }

    #[tokio::test]
    async fn a_broken_hash_is_an_error() {
        let turn = Passwords::new(LoginLimits::default()).turn().await.unwrap();
        assert!(
            turn.verify("x".into(), Some("broken".into()))
                .await
                .is_err()
        );
    }

    #[test]
    fn an_unknown_user_takes_the_same_work() {
        let real = hash("made up password");
        let real = PasswordHash::new(&real).unwrap();
        let nobody = PasswordHash::new(NOBODY).unwrap();
        assert_eq!(nobody.algorithm, real.algorithm);
        assert_eq!(nobody.version, real.version);
        assert_eq!(nobody.params, real.params);
        let length = |hash: &PasswordHash| {
            (
                hash.salt.as_ref().unwrap().as_ref().len(),
                hash.hash.as_ref().unwrap().as_bytes().len(),
            )
        };
        assert_eq!(length(&nobody), length(&real));
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_a_turn_has_an_end() {
        let passwords = Passwords::new(LoginLimits::default());
        let (first, second) = (passwords.turn().await, passwords.turn().await);
        assert!(first.is_some() && second.is_some());
        let started = tokio::time::Instant::now();
        assert!(passwords.turn().await.is_none(), "two at a time");
        assert_eq!(started.elapsed(), Duration::from_secs(5));
        drop(first);
        assert!(passwords.turn().await.is_some());
    }

    #[tokio::test]
    async fn a_turn_lasts_until_the_calculation_ends() {
        let passwords = Passwords::new(LoginLimits {
            hashes: 1,
            ..LoginLimits::default()
        });
        let turn = passwords.turn().await.unwrap();
        let mut check = Box::pin(turn.verify("x".into(), None));
        // Starts the calculation, and then nobody waits for it any more.
        assert!(futures_util::poll!(&mut check).is_pending());
        drop(check);
        assert_eq!(passwords.turns.available_permits(), 0);
        assert!(passwords.turn().await.is_some());
    }
}
