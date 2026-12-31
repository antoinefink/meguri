// SPDX-License-Identifier: MIT
use crate::{Error, Result, crypto};
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

/// Reserves bytes before U5–U7 staging writes. Keep the guard until the staged
/// files have been removed or durably adopted (including all error cleanup).
#[derive(Clone)]
pub struct TempBudget(Arc<Mutex<(u64, u64)>>);
pub struct TempReservation {
    budget: TempBudget,
    bytes: u64,
}
impl TempBudget {
    pub fn new(limit: std::num::NonZeroU64) -> Self {
        Self(Arc::new(Mutex::new((limit.get(), 0))))
    }
    pub fn reserve(&self, bytes: u64) -> Result<TempReservation> {
        let mut state = self
            .0
            .lock()
            .map_err(|_| Error::new("storage_unavailable"))?;
        let used = state
            .1
            .checked_add(bytes)
            .filter(|n| *n <= state.0)
            .ok_or(Error::new("storage_unavailable"))?;
        state.1 = used;
        Ok(TempReservation {
            budget: self.clone(),
            bytes,
        })
    }
    pub fn used(&self) -> u64 {
        self.0.lock().expect("budget mutex").1
    }
}
impl Drop for TempReservation {
    fn drop(&mut self) {
        self.budget.0.lock().expect("budget mutex").1 -= self.bytes;
    }
}

/// Two running jobs plus eight admitted waiters, acquired before spawn_blocking.
pub struct HashPool {
    admitted: Arc<Semaphore>,
    workers: Arc<Semaphore>,
}
impl Default for HashPool {
    fn default() -> Self {
        Self {
            admitted: Arc::new(Semaphore::new(10)),
            workers: Arc::new(Semaphore::new(2)),
        }
    }
}
impl HashPool {
    #[cfg(test)]
    pub(crate) fn test_hold_admission(&self) -> Vec<OwnedSemaphorePermit> {
        (0..10)
            .map(|_| self.admitted.clone().try_acquire_owned().unwrap())
            .collect()
    }
    pub async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let admission = self
            .admitted
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::limited(1))?;
        let worker = self
            .workers
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| Error::new("storage_unavailable"))?;
        tokio::task::spawn_blocking(move || {
            let _guards = (admission, worker);
            f()
        })
        .await
        .map_err(|_| Error::new("internal_error"))?
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Ip(IpAddr),
    UploadIp(IpAddr),
    DocumentIp(IpAddr),
    Name([u8; 32]),
    Capability([u8; 32]),
    Account([u8; 32]),
}
impl Key {
    fn pool(&self) -> usize {
        match self {
            Self::Ip(_) => 0,
            Self::Name(_) => 1,
            Self::Capability(_) => 2,
            Self::UploadIp(_) => 3,
            // Never shared with keys an anonymous request can create.
            Self::Account(_) => 4,
            Self::DocumentIp(_) => 5,
        }
    }
}
pub(crate) fn client_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(ip) => IpAddr::V4(ip),
            None => {
                let mut octets = ip.octets();
                octets[8..].fill(0);
                IpAddr::V6(Ipv6Addr::from(octets))
            }
        },
        ip => ip,
    }
}
pub struct Attempts {
    entries: Mutex<[HashMap<Key, VecDeque<Instant>>; 6]>,
}
impl Default for Attempts {
    fn default() -> Self {
        Self {
            entries: Mutex::new(std::array::from_fn(|_| HashMap::new())),
        }
    }
}
impl Attempts {
    pub(crate) fn client(&self, ip: IpAddr) -> Result<()> {
        self.charge_keys([(Key::Ip(client_key(ip)), 20)], Instant::now())
    }
    /// Requests that make the server fetch a client document (M19).
    pub(crate) fn client_document(&self, ip: IpAddr) -> Result<()> {
        self.charge_keys([(Key::DocumentIp(client_key(ip)), 20)], Instant::now())
    }
    pub(crate) fn username_only(&self, name: &str) -> Result<()> {
        self.charge_keys([(Key::Name(crypto::digest(name.as_bytes())), 10)], Instant::now())
    }
    pub(crate) fn account(&self, id: &str) -> Result<()> {
        self.charge_keys([(Key::Account(crypto::digest(id.as_bytes())), 10)], Instant::now())
    }
    pub fn username(&self, ip: IpAddr, name: &str) -> Result<()> {
        self.charge(
            ip,
            Key::Name(crypto::digest(name.as_bytes())),
            Instant::now(),
        )
    }
    pub fn capability(&self, ip: IpAddr, value: &str) -> Result<()> {
        self.charge(
            ip,
            Key::Capability(crypto::digest(value.as_bytes())),
            Instant::now(),
        )
    }
    /// Only live, unfilled machine uploads get the separate effective-peer
    /// bucket. Keep the per-capability counter shared across both paths.
    pub fn media_upload(&self, ip: IpAddr, value: &str, pending: bool) -> Result<()> {
        if !pending {
            return self.capability(ip, value);
        }
        self.charge_keys(
            [(Key::UploadIp(client_key(ip)), 4096), (Key::Capability(crypto::digest(value.as_bytes())), 10)],
            Instant::now(),
        )
    }
    fn charge(&self, ip: IpAddr, other: Key, now: Instant) -> Result<()> {
        self.charge_keys([(Key::Ip(client_key(ip)), 20), (other, 10)], now)
    }
    fn charge_keys<const N: usize>(&self, keys: [(Key, usize); N], now: Instant) -> Result<()> {
        const WINDOW: Duration = Duration::from_secs(300);
        let mut entries = self.entries.lock().map_err(|_| Error::limited(300))?;
        for pool in entries.iter_mut() {
            pool.retain(|_, attempts| {
                while attempts.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
                    attempts.pop_front();
                }
                !attempts.is_empty()
            });
        }
        // Preflight every affected pool and counter before inserting or charging.
        for (index, pool) in entries.iter().enumerate() {
            let needed = keys.iter().filter(|(k, _)| k.pool() == index && !pool.contains_key(k)).count();
            if pool.len() + needed > 10_000 {
                return Err(Error::limited(300));
            }
        }
        let mut retry = 0;
        for (key, max) in &keys {
            if let Some(values) = entries[key.pool()].get(key) {
                if values.len() >= *max {
                    retry = retry.max(300 - now.duration_since(values[0]).as_secs());
                }
            }
        }
        if retry != 0 {
            return Err(Error::limited(retry));
        }
        for (key, _) in keys {
            entries[key.pool()].entry(key).or_default().push_back(now);
        }
        Ok(())
    }
}

/// Collection connections are admitted separately from metadata (default 16).
#[derive(Clone)]
pub struct CollectionCapacity(Arc<Semaphore>);
impl Default for CollectionCapacity {
    fn default() -> Self {
        Self(Arc::new(Semaphore::new(16)))
    }
}
impl CollectionCapacity {
    pub fn acquire(&self) -> Result<OwnedSemaphorePermit> {
        self.0
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::new("storage_unavailable"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_budget_bounds_overflow_and_release() {
        let budget = TempBudget::new(std::num::NonZeroU64::new(100).unwrap());
        let first = budget.reserve(70).unwrap();
        assert!(budget.reserve(31).is_err());
        assert!(budget.reserve(u64::MAX).is_err());
        let other = budget.reserve(30).unwrap();
        drop(first);
        assert_eq!(budget.used(), 30);
        drop(other);
        assert_eq!(budget.used(), 0);
        assert!(budget.reserve(100).is_ok());
    }
    #[test]
    fn budgets_expire_and_count_success_attempts() {
        let a = Attempts::default();
        let ip = "127.0.0.1".parse().unwrap();
        let now = Instant::now();
        let key = Key::Name([1; 32]);
        for _ in 0..10 {
            a.charge(ip, key.clone(), now).unwrap();
        }
        assert_eq!(
            a.charge(ip, key.clone(), now).unwrap_err().code,
            "rate_limited"
        );
        a.charge(ip, key, now + Duration::from_secs(300)).unwrap();
    }
    #[test]
    fn pending_uploads_admit_552_ids_without_spending_the_ordinary_ip_budget() {
        let a = Attempts::default();
        let ip = "127.0.0.1".parse().unwrap();
        for n in 0..552 {
            a.media_upload(ip, &format!("generated-upload-{n}"), true).unwrap();
        }
        for n in 0..20 {
            a.capability(ip, &format!("ordinary-{n}")).unwrap();
        }
        assert_eq!(a.capability(ip, "ordinary-over-limit").unwrap_err().code, "rate_limited");
        // A full ordinary bucket cannot throttle a live pending upload.
        a.media_upload(ip, "generated-upload-552", true).unwrap();
        for _ in 1..10 {
            a.media_upload(ip, "generated-upload-0", true).unwrap();
        }
        assert_eq!(a.media_upload(ip, "generated-upload-0", true).unwrap_err().code, "rate_limited");
    }
    #[test]
    fn unavailable_uploads_keep_the_capability_and_shared_ip_budgets() {
        let a = Attempts::default();
        let ip = "127.0.0.1".parse().unwrap();
        for _ in 0..10 {
            a.media_upload(ip, "unknown", false).unwrap();
        }
        assert_eq!(a.media_upload(ip, "unknown", false).unwrap_err().code, "rate_limited");
        for n in 0..10 {
            a.media_upload(ip, &format!("unavailable-{n}"), false).unwrap();
        }
        assert_eq!(a.media_upload(ip, "another-unknown", false).unwrap_err().code, "rate_limited");
        assert_eq!(a.capability(ip, "ordinary").unwrap_err().code, "rate_limited");
        assert_eq!(a.username(ip, "generated-login").unwrap_err().code, "rate_limited");
        a.media_upload(ip, "pending", true).unwrap();
        let other_ip = "192.0.2.1".parse().unwrap();
        for _ in 1..10 {
            a.media_upload(other_ip, "pending", false).unwrap();
        }
        assert_eq!(a.media_upload(other_ip, "pending", false).unwrap_err().code, "rate_limited");
    }
    #[test]
    fn upload_peer_budget_is_bounded_and_expires_at_300_seconds() {
        let a = Attempts::default();
        let ip = "127.0.0.1".parse().unwrap();
        let now = Instant::now();
        let keys = |n: u32| [(Key::UploadIp(ip), 4096), (Key::Capability(crypto::digest(&n.to_le_bytes())), 10)];
        for n in 0..4096 {
            a.charge_keys(keys(n), now).unwrap();
        }
        assert_eq!(a.charge_keys(keys(4096), now).unwrap_err().retry_after, Some(300));
        assert_eq!(a.entries.lock().unwrap().iter().map(HashMap::len).sum::<usize>(), 4097);
        assert_eq!(a.charge_keys(keys(4096), now + Duration::from_secs(299)).unwrap_err().retry_after, Some(1));
        a.charge_keys(keys(4096), now + Duration::from_secs(300)).unwrap();
        assert_eq!(a.entries.lock().unwrap().iter().map(HashMap::len).sum::<usize>(), 2);
    }
    #[test]
    fn client_addresses_are_normalised() {
        assert_eq!(client_key("::ffff:192.0.2.1".parse().unwrap()), "192.0.2.1".parse::<IpAddr>().unwrap());
        assert_eq!(client_key("2001:db8:1:2:3:4:5:6".parse().unwrap()), "2001:db8:1:2::".parse::<IpAddr>().unwrap());
        let a = Attempts::default();
        for _ in 0..10 { a.username("192.0.2.1".parse().unwrap(), "first").unwrap(); }
        for _ in 0..10 { a.capability("::ffff:192.0.2.1".parse().unwrap(), "second").unwrap(); }
        assert_eq!(a.client("192.0.2.1".parse().unwrap()).unwrap_err().code, "rate_limited");
        for _ in 0..20 { a.client("2001:db8:1:2::1".parse().unwrap()).unwrap(); }
        assert_eq!(a.client("2001:db8:1:2::ffff".parse().unwrap()).unwrap_err().code, "rate_limited");
        a.client("2001:db8:1:3::1".parse().unwrap()).unwrap();
    }
    #[test]
    fn pools_are_independent_and_refusals_never_partially_charge() {
        let a = Attempts::default();
        let now = Instant::now();
        {
            let mut entries = a.entries.lock().unwrap();
            for n in 0..10_000_u32 {
                entries[2].insert(Key::Capability(crypto::digest(&n.to_le_bytes())), VecDeque::from([now]));
            }
        }
        let ip = "192.0.2.1".parse().unwrap();
        a.username(ip, "generated-login").unwrap();
        a.media_upload(ip, "0", true).unwrap_err(); // Capability pool is full.
        {
            let entries = a.entries.lock().unwrap();
            assert_eq!(entries[0][&Key::Ip(ip)].len(), 1);
            assert_eq!(entries[1].len(), 1);
            assert_eq!(entries[2].len(), 10_000);
            assert!(entries[3].is_empty());
        }
        // A refused capability cannot spend an already established client key.
        assert_eq!(a.capability(ip, "new-capability").unwrap_err().retry_after, Some(300));
        assert_eq!(a.entries.lock().unwrap()[0][&Key::Ip(ip)].len(), 1);
        // Exhausted client counters cannot create or charge username entries.
        for n in 1..20 { a.username(ip, &format!("generated-{n}")).unwrap(); }
        assert_eq!(a.username(ip, "new-name").unwrap_err().code, "rate_limited");
        assert_eq!(a.entries.lock().unwrap()[1].len(), 20);
        let other_ip = "192.0.2.2".parse().unwrap();
        for _ in 1..10 { a.username(other_ip, "generated-login").unwrap(); }
        let fresh_ip = "192.0.2.3".parse().unwrap();
        assert_eq!(a.username(fresh_ip, "generated-login").unwrap_err().code, "rate_limited");
        assert!(!a.entries.lock().unwrap()[0].contains_key(&Key::Ip(fresh_ip)));
        // Filling either remaining identity pool cannot borrow the other's slots.
        let mut entries = a.entries.lock().unwrap();
        for n in 0..10_000_u32 {
            entries[3].insert(Key::UploadIp(IpAddr::V4(n.into())), VecDeque::from([now]));
        }
        drop(entries);
        a.username(other_ip, "another-login").unwrap();
    }
    #[test]
    fn each_pool_caps_new_entries_without_partial_charges() {
        let now = Instant::now();
        let key = |pool, n: u32| {
            let mut digest = [0; 32];
            digest[..4].copy_from_slice(&n.to_le_bytes());
            match pool {
                0 => Key::Ip(IpAddr::V4(n.into())),
                1 => Key::Name(digest),
                2 => Key::Capability(digest),
                3 => Key::UploadIp(IpAddr::V4(n.into())),
                4 => Key::Account(digest),
                5 => Key::DocumentIp(IpAddr::V4(n.into())),
                _ => unreachable!(),
            }
        };
        for pool in 0..6 {
            let a = Attempts::default();
            {
                let mut entries = a.entries.lock().unwrap();
                for n in 0..10_000 {entries[pool].insert(key(pool,n),VecDeque::from([now]));}
            }
            // Existing entries still admit attempts in a full pool.
            a.charge_keys([(key(pool,0),10)],now).unwrap();
            let before = a.entries.lock().unwrap().clone();
            assert_eq!(a.charge_keys([(key((pool+1)%6,20_000),10),(key(pool,20_000),10)],now).unwrap_err().retry_after,Some(300));
            assert!(*a.entries.lock().unwrap() == before);
        }
        let a = Attempts::default();
        for _ in 0..10 {
            a.username_only("generated-account").unwrap();
            a.account("generated-account").unwrap();
        }
        assert_eq!(a.username_only("generated-account").unwrap_err().code,"rate_limited");
        assert_eq!(a.account("generated-account").unwrap_err().code,"rate_limited");
    }
    #[tokio::test]
    async fn hash_queue_is_bounded_before_spawn() {
        let pool = Arc::new(HashPool::default());
        let (arrived_tx, mut arrived_rx) = tokio::sync::mpsc::unbounded_channel();
        let release = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let mut tasks = Vec::new();
        for _ in 0..10 {
            let p = pool.clone();
            let tx = arrived_tx.clone();
            let r = release.clone();
            tasks.push(tokio::spawn(async move {
                p.run(move || {
                    tx.send(()).unwrap();
                    let (m, c) = &*r;
                    let mut v = m.lock().unwrap();
                    while !*v {
                        v = c.wait(v).unwrap();
                    }
                    Ok(())
                })
                .await
            }));
        }
        arrived_rx.recv().await.unwrap();
        arrived_rx.recv().await.unwrap();
        // Wait for admission of all ten without timing assumptions.
        while pool.admitted.available_permits() != 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(pool.run(|| Ok(())).await.unwrap_err().code, "rate_limited");
        *release.0.lock().unwrap() = true;
        release.1.notify_all();
        for task in tasks {
            task.await.unwrap().unwrap();
        }
    }
}
