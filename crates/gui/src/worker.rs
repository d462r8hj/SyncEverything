//! Queries Syncthing away from the UI thread.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use sync_everything_core::platform::HostPlatform;
use sync_everything_core::syncthing::{Client, Connection};
use sync_everything_core::{Collector, LocalDetails, Snapshot};

const REFRESH_EVERY: Duration = Duration::from_secs(5);
/// Walking large picture folders is expensive, so it happens less often.
const SCAN_EVERY: Duration = Duration::from_secs(60);

pub type Update = Result<(Snapshot, LocalDetails), &'static str>;

pub struct Worker {
    pub updates: Receiver<Update>,
    refresh: Sender<()>,
}

impl Worker {
    pub fn start(wake: impl Fn() + Send + 'static) -> Self {
        let (update_tx, updates) = channel();
        let (refresh, refresh_rx) = channel();
        std::thread::spawn(move || {
            let platform = HostPlatform;
            let mut collector: Option<Collector<'_>> = None;
            let mut forced = false;
            loop {
                // A manual refresh also repeats the directory scan.
                if forced {
                    collector = None;
                }
                let result = match collector.take() {
                    Some(c) => Ok(c),
                    None => Connection::discover(&platform).map(|c| {
                        Collector::new(Client::new(c), &platform).with_scan_interval(SCAN_EVERY)
                    }),
                }
                .and_then(|mut c| {
                    let data = c.collect()?;
                    // Only a working collector is kept; after an error the
                    // configuration is read again.
                    collector = Some(c);
                    Ok(data)
                });
                if update_tx.send(result.map_err(|e| e.code())).is_err() {
                    return;
                }
                wake();
                match refresh_rx.recv_timeout(REFRESH_EVERY) {
                    Ok(()) => forced = true,
                    Err(RecvTimeoutError::Timeout) => forced = false,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                while refresh_rx.try_recv().is_ok() {}
            }
        });
        Worker { updates, refresh }
    }

    pub fn refresh(&self) {
        let _ = self.refresh.send(());
    }
}
