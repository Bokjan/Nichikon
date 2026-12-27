use std::{net::SocketAddr, sync::Arc, time::Duration};

use anyhow::ensure;
use jiff::{SignedDuration, Timestamp};
use nichikon_protocol::{LIVE_INTERVAL, LIVE_RENEWAL, LIVE_TTL, MAX_BACKFILL, MAX_RECONNECT_PAUSE};

use crate::{
    Network,
    api::TOLERANCE,
    push::{PushServices, VapidKey},
    weather::WeatherService,
};

/// Everything that can be set when starting a [`Server`](crate::Server).
///
/// Does not implement `Debug`, because the database URL can contain a password.
#[derive(Clone)]
pub struct ServerConfig {
    /// Address to listen on.
    pub listen: SocketAddr,
    /// Proxies whose `X-Forwarded-For` tells the address of a client.
    pub trusted_proxies: Vec<Network>,
    /// URL of the PostgreSQL database.
    pub database_url: String,
    /// How long data is kept.
    pub retention: Retention,
    /// Limits for connections from collectors.
    pub limits: ConnectionLimits,
    /// Timing of live mode.
    pub live: LiveTiming,
    /// Limits for guessing passwords.
    pub login: LoginLimits,
    /// Lets browsers send the session cookie over plain HTTP. For development only.
    pub insecure_cookies: bool,
    /// Has browsers remove the service worker that they have, in case something is wrong with it.
    pub no_service_worker: bool,
    /// Signs notifications. Without it, there are none.
    pub push_key: Option<Arc<VapidKey>>,
    /// Where notifications may be sent. Nowhere unless it is set, so that no test can send any by accident.
    pub push_services: PushServices,
    /// When notifications are sent.
    pub notifications: NotificationTiming,
    /// Where the weather comes from. From nowhere unless it is set, as for the notifications.
    pub weather_service: WeatherService,
    /// How often the weather is asked for.
    pub weather: WeatherTiming,
    /// Source of the current time.
    pub clock: Clock,
    /// Time between two runs of the job that stores the average power of the minutes that are over, and
    /// then calculates the rollups.
    pub rollup_interval: Duration,
    /// Time between two runs of the job that creates and drops partitions and deletes
    /// expired sessions and links.
    pub maintenance_interval: Duration,
    /// Time between two checks for revoked tokens. Revocations are announced at once, so this is
    /// only for the case that an announcement got lost.
    pub revocation_check_interval: Duration,
    /// Time between two runs of the job that records when homes are offline or their device is missing.
    pub event_interval: Duration,
    /// Time for which that has to last to be recorded.
    pub event_tolerance: Duration,
    /// Time for everything that is still to be finished when the server is stopped. Docker kills a
    /// container 10 seconds after asking it to stop, so it has to be less than that.
    pub shutdown_timeout: Duration,
}

impl ServerConfig {
    /// A configuration with the usual values.
    pub fn new(listen: SocketAddr, database_url: String) -> Self {
        Self {
            listen,
            trusted_proxies: Vec::new(),
            database_url,
            retention: Retention::default(),
            limits: ConnectionLimits::default(),
            live: LiveTiming::default(),
            login: LoginLimits::default(),
            insecure_cookies: false,
            no_service_worker: false,
            push_key: None,
            push_services: PushServices::default(),
            notifications: NotificationTiming::default(),
            weather_service: WeatherService::default(),
            weather: WeatherTiming::default(),
            clock: Clock::default(),
            rollup_interval: Duration::from_secs(5),
            maintenance_interval: Duration::from_secs(60 * 60),
            revocation_check_interval: Duration::from_secs(60),
            event_interval: Duration::from_secs(5),
            event_tolerance: TOLERANCE.unsigned_abs(),
            shutdown_timeout: Duration::from_secs(8),
        }
    }
}

/// Days for which data is kept. Hourly and daily rollups are kept for ever.
///
/// Data is dropped by whole months, so it stays up to a month longer.
#[derive(Debug, Clone, Copy)]
pub struct Retention {
    /// One-minute readings.
    pub samples_1m_days: u32,
    /// Raw values.
    pub samples_raw_days: u32,
    /// 15-minute rollups.
    pub rollup_15m_days: u32,
}

impl Default for Retention {
    fn default() -> Self {
        Self {
            samples_1m_days: 90,
            samples_raw_days: 30,
            rollup_15m_days: 3 * 366,
        }
    }
}

impl Retention {
    /// Refuses values that would drop data which can still be needed.
    pub fn validate(&self) -> anyhow::Result<()> {
        // One day more than what is accepted, so that a partition cannot be dropped while a
        // sample for it is being stored.
        let shortest = (MAX_BACKFILL.as_secs() / 86_400) as u32 + 1;
        ensure!(
            self.samples_1m_days >= shortest && self.samples_raw_days >= shortest,
            "readings and raw values must be kept for at least {shortest} days, \
             because collectors may send samples late"
        );
        ensure!(
            self.rollup_15m_days >= self.samples_1m_days,
            "15-minute rollups must be kept at least as long as one-minute readings"
        );
        Ok(())
    }
}

/// Limits for connections, most of them for those of collectors. The size of their messages is
/// limited by the protocol.
#[derive(Debug, Clone, Copy)]
pub struct ConnectionLimits {
    /// Time for a client to send the headers of its request.
    pub header_timeout: Duration,
    /// Time until `hello` must have arrived.
    pub hello_timeout: Duration,
    /// Time after `hello` for which its comparison of the clocks is taken to hold. A sample from
    /// the future or one that is too old is wrong itself during this time. Later, it may be the
    /// server's clock that is.
    pub clock_check_validity: Duration,
    /// Time between pings.
    pub ping_interval: Duration,
    /// Time without any sign of life after which the connection is closed.
    pub idle_timeout: Duration,
    /// Longest time to wait for the network or the database in a single step, and for the answer to
    /// a request of a browser to begin. PostgreSQL is told to give up a little earlier.
    pub step_timeout: Duration,
    /// Messages accepted at once after a quiet period. Later ones are read more slowly.
    pub message_burst: u32,
    /// Time after which one more message is accepted.
    pub message_interval: Duration,
    /// Streams that one user can have open. More than anybody has windows open, and few enough that
    /// a browser gone wild leaves file descriptors for the others and for the collectors.
    pub streams_per_user: usize,
}

impl Default for ConnectionLimits {
    fn default() -> Self {
        Self {
            header_timeout: Duration::from_secs(10),
            hello_timeout: Duration::from_secs(10),
            clock_check_validity: Duration::from_secs(30),
            ping_interval: Duration::from_secs(20),
            idle_timeout: Duration::from_secs(60),
            step_timeout: Duration::from_secs(15),
            message_burst: 100,
            message_interval: Duration::from_millis(100),
            streams_per_user: 20,
        }
    }
}

/// Timing of live mode and of what viewers are told.
#[derive(Debug, Clone, Copy)]
pub struct LiveTiming {
    /// Time between readings that every collector is asked for, in whole seconds. With a minute or
    /// more, there is only the reading of each full minute. More than half a minute is of no use:
    /// the second reading of a minute would come late in it, or not at all.
    pub interval: Duration,
    /// Time after which the collector stops by itself.
    pub ttl: Duration,
    /// Time between renewals.
    pub renewal: Duration,
    /// Longest time for which one connection of a viewer is served. The browser then connects again.
    /// What is kept for a viewer that has vanished without a word is released in this way.
    pub stream_limit: Duration,
    /// Time between signs of life for a viewer.
    pub stream_ping: Duration,
    /// Time after the loss of its connection for which a collector is expected back. It tries again
    /// after 1, 2, 4 and 8 seconds at most, and a page waits just as long before it mentions that
    /// its own connection is lost.
    pub lost_grace: Duration,
    /// Time after the start of the server for which every collector that has ever been connected is
    /// expected back. That is its longest pause and some time to connect.
    pub start_grace: Duration,
}

impl Default for LiveTiming {
    fn default() -> Self {
        Self {
            interval: LIVE_INTERVAL,
            ttl: LIVE_TTL,
            renewal: LIVE_RENEWAL,
            stream_limit: Duration::from_secs(5 * 60),
            stream_ping: Duration::from_secs(15),
            lost_grace: Duration::from_secs(10),
            start_grace: MAX_RECONNECT_PAUSE + Duration::from_secs(15),
        }
    }
}

/// When something in a home is told with a notification, and how long it is tried to send that.
#[derive(Debug, Clone, Copy)]
pub struct NotificationTiming {
    /// Time between two looks at all homes, and at what is to be sent.
    pub interval: Duration,
    /// Time for which a collector has to be offline or a device missing.
    pub offline_for: Duration,
    /// Time for which something has to be over, without a break, before that is told. Until then, it counts as
    /// going on, so what comes and goes is told once.
    pub over_for: Duration,
    /// Pause after the first attempt that has failed. Each one is twice as long as the last.
    pub first_pause: Duration,
    /// The longest one, unless the push service asks for more.
    pub longest_pause: Duration,
    /// Time since the first attempt after which it is given up.
    pub patience: Duration,
    /// Time after which a message is of no use any more, also at the push service.
    pub validity: Duration,
}

impl Default for NotificationTiming {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(5),
            offline_for: Duration::from_secs(10 * 60),
            over_for: Duration::from_secs(10 * 60),
            first_pause: Duration::from_secs(15),
            longest_pause: Duration::from_secs(10 * 60),
            patience: Duration::from_secs(60 * 60),
            validity: Duration::from_secs(24 * 60 * 60),
        }
    }
}

/// How often the weather service is asked, and how long its answers are used. Except for the pauses, the times are for each place on
/// its own.
#[derive(Debug, Clone, Copy)]
pub struct WeatherTiming {
    /// Age up to which the service is not asked again. It has new values every 15 minutes.
    pub fresh: Duration,
    /// Age up to which weather is used if there is no newer one.
    pub valid: Duration,
    /// Longest time that a user waits for the service. It is more than an answer usually takes, and less than what
    /// anybody would call hanging.
    pub wait: Duration,
    /// Pause after a failure. Each one in a row is twice as long as the last. It is for all places if the failure is not
    /// about one of them.
    pub first_pause: Duration,
    /// The longest one.
    pub longest_pause: Duration,
    /// Requests for all places together. The service allows 10,000 a day and 300,000 a month without a contract;
    /// this is less than half of either.
    pub requests_per_hour: usize,
    /// Requests at the same time.
    pub requests_at_once: usize,
}

impl Default for WeatherTiming {
    fn default() -> Self {
        Self {
            fresh: Duration::from_secs(15 * 60),
            valid: Duration::from_secs(60 * 60),
            wait: Duration::from_secs(3),
            first_pause: Duration::from_secs(5 * 60),
            longest_pause: Duration::from_secs(60 * 60),
            requests_per_hour: 200,
            requests_at_once: 4,
        }
    }
}

/// Limits for guessing passwords.
#[derive(Debug, Clone, Copy)]
pub struct LoginLimits {
    /// Failed logins with one user name within `period`, after which the name has to wait. The same
    /// number of wrong passwords is allowed when a user changes the password.
    pub failures: usize,
    /// Failed logins from one address within `period`, with any names, after which the address has to wait.
    /// Many more than a family behind one address needs that has forgotten its passwords.
    pub failures_per_address: usize,
    /// Time for which a failure counts.
    pub period: Duration,
    /// User names for which failures are kept at the same time, and as many addresses.
    pub names: usize,
    /// Password hashes calculated at the same time. Each needs 19 MiB and one processor.
    pub hashes: usize,
    /// Longest time that a login waits for its turn to calculate a hash.
    pub hash_wait: Duration,
}

impl Default for LoginLimits {
    fn default() -> Self {
        Self {
            failures: 10,
            failures_per_address: 30,
            period: Duration::from_secs(15 * 60),
            names: 10_000,
            hashes: 2,
            hash_wait: Duration::from_secs(5),
        }
    }
}

/// Source of the current time. Tests can shift it, for example to the first days of a month.
#[derive(Debug, Clone, Copy, Default)]
pub struct Clock {
    offset: SignedDuration,
}

impl Clock {
    /// A clock that shows `now` at this moment and goes on from there.
    pub fn starting_at(now: Timestamp) -> Self {
        Self {
            offset: now.duration_since(Timestamp::now()),
        }
    }

    /// The current time.
    pub fn now(&self) -> Timestamp {
        Timestamp::now()
            .checked_add(self.offset)
            .expect("the shifted clock stays within the range of Timestamp")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minutes;

    /// Pages ask for the curves 15 seconds after each full minute (`web/src/energy/update.ts`).
    #[test]
    fn the_average_of_a_minute_is_there_when_pages_ask_for_it() {
        let config = ServerConfig::new("127.0.0.1:0".parse().unwrap(), String::new());
        let delay = minutes::DELAY.unsigned_abs() + config.rollup_interval;
        assert!(delay <= Duration::from_secs(10), "{delay:?}");
    }
}
