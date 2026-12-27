use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use sha2::{Digest as _, Sha256};
use tokio::time::Instant;

use crate::{LoginLimits, UserId};

/// How often a user can set a postal code. An answer about the weather is faster if somebody else has just looked at a
/// home in the same place, so without a limit one could try all places around a home that is shared.
const POSTAL_CODES: usize = 10;
const POSTAL_CODE_PERIOD: Duration = Duration::from_secs(24 * 60 * 60);

/// What failures are counted for. Mostly a user name as it was typed, whether it exists or not. Only its
/// hash is kept, because people type passwords into the wrong field, and because names can be long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Name([u8; 32]);

impl Name {
    /// Exactly as it was typed. Each spelling has attempts of its own, but only one of them can be that of a
    /// user, so nobody gets more attempts for an account in this way.
    pub fn new(typed: &str) -> Self {
        Self(Sha256::digest(typed).into())
    }

    /// For a user who is logged in. Only for [`Attempts`] of their own, not for those of the names that are
    /// typed: whoever fails there must not keep this user from anything, nor the other way round.
    pub fn of(user: UserId) -> Self {
        Self(Sha256::digest(user.0.to_be_bytes()).into())
    }

    /// For whoever is at an address. Only for [`Attempts::of_addresses`].
    pub fn at(address: IpAddr) -> Self {
        Self(Sha256::digest(address.to_string()).into())
    }
}

/// No more attempts for now. The next one is possible after this time.
#[derive(Debug, PartialEq, Eq)]
pub struct TooMany(pub Duration);

/// Counts wrong passwords for each user name or address, so that nobody can try many of them.
///
/// An attempt counts as failed from its beginning until it succeeds, so that many at the same time
/// cannot get past the limit.
///
/// # When the memory is full
///
/// With one failure for each of very many names, an attacker could push out the name that they are
/// after. So the name with the fewest failures goes first, which costs that attacker as many
/// failures for all other names as they want back for one: with the usual limits, 10,000 attempts
/// for each additional one. A name that has reached the limit is never forgotten. If there are only
/// such names, all other names have to wait. An attacker who can do that could keep everybody from
/// logging in anyway, by using up the time for calculating hashes.
pub struct Attempts {
    limits: LoginLimits,
    /// The times of the failures, the oldest first. Those that do not count any more are removed
    /// when somebody needs the space.
    failures: Mutex<HashMap<Name, Vec<Instant>>>,
}

impl Attempts {
    pub fn new(limits: LoginLimits) -> Self {
        Self {
            limits,
            failures: Mutex::default(),
        }
    }

    /// Counts by the address from which the passwords come, whatever the name. Otherwise somebody could try a
    /// few common passwords with each of many names.
    pub fn of_addresses(limits: LoginLimits) -> Self {
        Self::new(LoginLimits {
            failures: limits.failures_per_address,
            ..limits
        })
    }

    /// Counts how often a user sets a postal code. All of them count, whether they are known or not.
    pub fn of_postal_codes(limits: LoginLimits) -> Self {
        Self::new(LoginLimits {
            failures: POSTAL_CODES,
            period: POSTAL_CODE_PERIOD,
            ..limits
        })
    }

    /// Whether [`begin`](Self::begin) would refuse the name, to find out before any work is done.
    pub fn check(&self, name: Name) -> Result<(), TooMany> {
        match self.lock().get(&name) {
            Some(failures) => self.check_recent(self.recent(failures)),
            None => Ok(()),
        }
    }

    /// Counts an attempt as failed, unless there are too many already. To be called only once
    /// nothing but the calculation of the hash is left to do, so that names cannot be added faster
    /// than hashes are calculated.
    pub fn begin(&self, name: Name) -> Result<(), TooMany> {
        let mut names = self.lock();
        if !names.contains_key(&name) && names.len() >= self.limits.names {
            self.make_room(&mut names)?;
        }
        let failures = names.entry(name).or_default();
        *failures = self.recent(failures).to_vec();
        self.check_recent(failures)?;
        failures.push(Instant::now());
        Ok(())
    }

    /// Forgets the failures of a name after the right password.
    pub fn succeeded(&self, name: Name) {
        self.lock().remove(&name);
    }

    /// Does not count the last attempt, and leaves the failures before it. For addresses: who knows one password
    /// could otherwise try others for ever, by logging in with their own now and then.
    pub fn take_back(&self, name: Name) {
        let mut names = self.lock();
        if let Some(failures) = names.get_mut(&name) {
            failures.pop();
            if failures.is_empty() {
                names.remove(&name);
            }
        }
    }

    fn make_room(&self, names: &mut HashMap<Name, Vec<Instant>>) -> Result<(), TooMany> {
        names.retain(|_, failures| {
            *failures = self.recent(failures).to_vec();
            !failures.is_empty()
        });
        if names.len() < self.limits.names {
            return Ok(());
        }
        let fewest = names
            .iter()
            .min_by_key(|(_, failures)| (failures.len(), failures[0]))
            .map(|(name, failures)| (*name, self.check_recent(failures)));
        if let Some((name, may_go)) = fewest {
            may_go?;
            names.remove(&name);
        }
        Ok(())
    }

    /// The failures that still count.
    fn recent<'a>(&self, failures: &'a [Instant]) -> &'a [Instant] {
        let expired = failures.partition_point(|time| time.elapsed() >= self.limits.period);
        &failures[expired..]
    }

    fn check_recent(&self, recent: &[Instant]) -> Result<(), TooMany> {
        match recent.first() {
            Some(oldest) if recent.len() >= self.limits.failures => {
                Err(TooMany(self.limits.period.saturating_sub(oldest.elapsed())))
            }
            _ => Ok(()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Name, Vec<Instant>>> {
        self.failures.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn attempts(names: usize) -> Attempts {
        Attempts::new(LoginLimits {
            failures: 3,
            period: 15 * MINUTE,
            names,
            ..LoginLimits::default()
        })
    }

    fn fail(attempts: &Attempts, name: &str, times: usize) {
        for _ in 0..times {
            assert_eq!(attempts.begin(Name::new(name)), Ok(()));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn failures_count_for_a_while() {
        let attempts = attempts(100);
        let alice = Name::new("alice");
        fail(&attempts, "alice", 1);
        advance(5 * MINUTE).await;
        fail(&attempts, "alice", 2);
        for _ in 0..2 {
            assert_eq!(attempts.check(alice), Err(TooMany(10 * MINUTE)));
            assert_eq!(attempts.begin(alice), Err(TooMany(10 * MINUTE)));
        }
        assert_eq!(
            attempts.check(Name::new("bob")),
            Ok(()),
            "nobody else waits"
        );

        // The first failure is over, but the two later ones are not.
        advance(10 * MINUTE).await;
        assert_eq!(attempts.check(alice), Ok(()));
        fail(&attempts, "alice", 1);
        assert_eq!(attempts.begin(alice), Err(TooMany(5 * MINUTE)));
        advance(15 * MINUTE).await;
        fail(&attempts, "alice", 3);
    }

    #[tokio::test(start_paused = true)]
    async fn ten_postal_codes_can_be_set_in_a_day() {
        let attempts = Attempts::of_postal_codes(LoginLimits::default());
        fail(&attempts, "alice", 10);
        advance(23 * 60 * MINUTE).await;
        let alice = Name::new("alice");
        assert_eq!(attempts.begin(alice), Err(TooMany(60 * MINUTE)));
        advance(60 * MINUTE).await;
        assert_eq!(attempts.begin(alice), Ok(()));
    }

    #[tokio::test(start_paused = true)]
    async fn a_success_clears_only_its_own_name() {
        let attempts = attempts(100);
        fail(&attempts, "alice", 3);
        fail(&attempts, "bob", 3);
        attempts.succeeded(Name::new("alice"));
        assert_eq!(attempts.check(Name::new("alice")), Ok(()));
        assert!(attempts.check(Name::new("bob")).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn an_attempt_that_is_taken_back_leaves_the_failures_before_it() {
        let attempts = attempts(100);
        let address = Name::at("192.0.2.1".parse().unwrap());
        for _ in 0..2 {
            assert_eq!(attempts.begin(address), Ok(()));
        }
        for _ in 0..5 {
            advance(MINUTE).await;
            assert_eq!(attempts.begin(address), Ok(()));
            attempts.take_back(address);
        }
        assert_eq!(attempts.begin(address), Ok(()));
        assert_eq!(attempts.begin(address), Err(TooMany(10 * MINUTE)));

        // Nothing is left behind for one that has never failed.
        attempts.begin(Name::new("alice")).unwrap();
        attempts.take_back(Name::new("alice"));
        attempts.take_back(Name::new("alice"));
        assert_eq!(attempts.lock().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn new_names_do_not_push_out_those_with_more_failures() {
        let attempts = attempts(10);
        fail(&attempts, "blocked", 3);
        fail(&attempts, "alice", 2);
        for i in 0..1000 {
            fail(&attempts, &format!("name {i}"), 1);
            advance(Duration::from_millis(1)).await;
        }
        assert_eq!(attempts.lock().len(), 10);
        assert!(attempts.check(Name::new("blocked")).is_err());
        fail(&attempts, "alice", 1);
        assert!(attempts.check(Name::new("alice")).is_err());
        // Of those with one failure, the last ones are still there.
        assert!(attempts.lock().contains_key(&Name::new("name 999")));
        assert!(!attempts.lock().contains_key(&Name::new("name 0")));
    }

    #[tokio::test(start_paused = true)]
    async fn the_usual_memory_has_an_end() {
        let attempts = Attempts::new(LoginLimits::default());
        for i in 0..10_010 {
            fail(&attempts, &format!("name {i}"), 1);
        }
        assert_eq!(attempts.lock().len(), 10_000);
    }

    #[tokio::test(start_paused = true)]
    async fn names_at_the_limit_are_never_forgotten() {
        let attempts = attempts(4);
        for i in 0..4 {
            fail(&attempts, &format!("name {i}"), 3);
            advance(MINUTE).await;
        }
        let new = Name::new("new");
        assert_eq!(attempts.begin(new), Err(TooMany(11 * MINUTE)));
        for i in 0..4 {
            assert!(attempts.check(Name::new(&format!("name {i}"))).is_err());
        }
        // As soon as the first one may try again, there is room.
        advance(11 * MINUTE).await;
        assert_eq!(attempts.begin(new), Ok(()));
        assert_eq!(attempts.lock().len(), 4);
    }
}
