// SPDX-License-Identifier: MIT
//! Volatile, account-scoped offers. No credential, transaction or lock survives a request.
use super::history::Step;
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Mutex,
    time::{Duration, Instant},
};
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Totals {
    pub cards: BTreeMap<String, u32>,
    pub answers: u64,
    pub milliseconds: u64,
}
impl Totals {
    pub fn json(&self) -> Value {
        json!({"cards":self.cards.len(),"answers":self.answers,"milliseconds":self.milliseconds})
    }
    pub fn answer(&mut self, id: &str, ms: u64) {
        *self.cards.entry(id.into()).or_default() += 1;
        self.answers += 1;
        self.milliseconds += ms;
    }
}
#[derive(Clone)]
pub(crate) struct Session {
    pub id: String,
    pub generation: String,
    pub epoch: i64,
    pub sign_in: [u8; 32],
    pub scope: Value,
    pub west: i32,
    pub head: Value,
    pub day_boundary: i64,
    pub issued: i64,
    pub last_answer_at: i64,
    pub last_answer_id: Option<String>,
    pub day: u32,
    pub siblings: BTreeMap<String, Vec<String>>,
    pub time_limit: Option<u64>,
    pub timebox_start: u64,
    pub bytes: usize,
    pub touched: Instant,
    pub totals: Totals,
    pub undo: Vec<Step>,
    pub redo: Vec<Step>,
    pub queue: Option<super::queue::Retained>,
}
impl Session {
    pub fn new(
        generation: &str,
        epoch: i64,
        sign_in: [u8; 32],
        scope: Value,
        west: i32,
        day: u32,
    ) -> Result<Self> {
        Ok(Self {
            id: crate::crypto::random_token()?,
            generation: generation.into(),
            epoch,
            sign_in,
            scope,
            west,
            head: Value::Null,
            day_boundary: 0,
            siblings: BTreeMap::new(),
            time_limit: None,
            timebox_start: 0,
            bytes: 0,
            issued: 0,
            last_answer_at: 0,
            last_answer_id: None,
            day,
            touched: Instant::now(),
            totals: Totals::default(),
            undo: vec![],
            redo: vec![],
            queue: None,
        })
    }
    fn measure(&self) -> usize {
        serde_json::to_vec(&json!([
            self.scope,
            self.head,
            self.undo,
            self.redo,
            self.totals,
            self.siblings
        ]))
        .map_or(usize::MAX, |v| v.len())
        .saturating_add(self.queue.as_ref().map_or(0, super::queue::Retained::bytes))
    }
    /// Finalize the tentative queue's witness only after collection COMMIT.
    pub fn published(&mut self, c: &Connection) -> Result<()> {
        super::queue::Retained::published(&mut self.queue, c)
    }
    pub fn trim(&mut self) {
        self.bytes = self.measure();
        while self.bytes.saturating_add(1024) > 16 * 1024 * 1024
            && (!self.undo.is_empty() || !self.redo.is_empty())
        {
            if !self.undo.is_empty() {
                self.undo.remove(0);
            } else {
                self.redo.remove(0);
            }
            self.bytes = self.measure();
        }
    }
    pub fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
    pub fn started(&self, resumed: bool) -> Value {
        json!({"session_id":self.id,"generation":self.generation,"head":self.head,"resumed":resumed,"studied":self.totals.json(),"time_limit_seconds":self.time_limit})
    }
    pub fn media(&self) -> BTreeSet<String> {
        let mut names = BTreeSet::new();
        if let Some(cards) = self.head["cards"].as_array() {
            for card in cards {
                if let Some(media) = card["media"].as_array() {
                    for n in media {
                        if let Some(n) = n.as_str() {
                            names.insert(n.into());
                        }
                    }
                }
                for side in ["question", "answer"] {
                    if let Some(audio) = card["audio"][side].as_array() {
                        for a in audio {
                            if let Some(n) = a["media_name"].as_str() {
                                names.insert(n.into());
                            }
                        }
                    }
                }
            }
        }
        names
    }
}
#[derive(Default)]
pub(crate) struct Sessions(pub Mutex<BTreeMap<String, Session>>);
impl Sessions {
    pub fn lock(&self) -> Result<std::sync::MutexGuard<'_, BTreeMap<String, Session>>> {
        let mut m = self
            .0
            .lock()
            .map_err(|_| Error::new("storage_unavailable"))?;
        m.retain(|_, s| s.touched.elapsed() < Duration::from_secs(1800));
        Ok(m)
    }
    pub fn insert(m: &mut BTreeMap<String, Session>, account: &str, mut s: Session) {
        s.trim();
        s.head["undo"] = s.undo.last().map(|s| s.label()).unwrap_or(Value::Null);
        s.head["redo"] = s.redo.last().map(|s| s.label()).unwrap_or(Value::Null);
        s.bytes = s.measure();
        m.remove(account);
        while m.len() >= 256
            || m.values()
                .map(|s| s.bytes)
                .sum::<usize>()
                .saturating_add(s.bytes)
                > 128 * 1024 * 1024
        {
            let Some(id) = m
                .iter()
                .min_by_key(|(_, s)| s.touched)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            m.remove(&id);
        }
        m.insert(account.into(), s);
    }
    /// Call under publication before exposing a native snapshot or outgoing history.
    pub fn delivered(&self, account: &str, ids: Option<&BTreeSet<i64>>) -> Result<()> {
        if let Some(s) = self.lock()?.get_mut(account) {
            for stack in [&mut s.undo, &mut s.redo] {
                if let Some(index)=stack.iter().rposition(|step|step.changes.iter().any(|ch|ch.layout.table=="revlog" && ch.before.is_none() && ch.after.is_some() && ids.is_none_or(|ids|matches!(ch.key.as_slice(),[super::history::Atom::Integer(id)] if ids.contains(id))))) {stack.drain(..=index);}
            }
        }
        Ok(())
    }
}
