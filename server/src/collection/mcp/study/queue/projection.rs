// SPDX-License-Identifier: MIT
use super::*;
use meguri_model::{card::{CardQueue,CardType}, proto::deck::DeckKind};
use meguri_sched::{answer, load_balancer::{LoadBalancer,Entry as LoadEntry},
    queue::{self, Environment, Entry, Kind, Queue}, session::{SessionQueue,Requeue},
    states::engine::State, timing::SchedDay};
use std::collections::BTreeSet;

pub(super) struct Projection {
    pub day: SchedDay,
    pub env: Environment,
    pub queues: Vec<SessionQueue>,
    pub balancer: Option<LoadBalancer>,
    pub practice: bool,
}

fn scope_decks(env: &Environment, scope: &Value) -> Result<Vec<DeckId>> {
    if scope["all"] == true {
        Ok(env.decks.iter().enumerate().filter(|(i,_)| env.parents[*i].is_none() && env.attached[*i] && !env.filtered(*i))
            .map(|(_,d)|d.id).collect())
    } else {
        let deck = DeckId(id(&scope["deck_id"])?);
        if env.index(deck).is_none() { return Err(missing()); }
        Ok(vec![deck])
    }
}

impl Projection {
    pub(super) fn read(c: &Connection, now: i64, west: i32, scope: &Value, keep: Option<&str>) -> Result<Self> {
        let rows = BorrowedRows(c);
        let day = day::read(c,now,west)?;
        let env = Environment::read(&rows,day.today,now.div_euclid(1000),day.next_day_at).map_err(storage)?;
        let roots = scope_decks(&env,scope)?;
        let practice = scope["custom"]["kind"] == "practice";
        let all_decks = roots.iter().flat_map(|d| if env.index(*d).is_some_and(|i|env.filtered(i)) {vec![*d]} else {env.subtree(*d,true)}).collect::<Vec<_>>();
        states::validate_homes(&rows,&all_decks)?;
        let restored = day::restorations(c,day.today)?;
        let mut queues = Vec::new();
        if practice {
            let selected = scope["ids"].as_array().ok_or_else(invalid)?;
            let done = done(scope);
            let mut seen = BTreeSet::new();
            let mut main = Vec::new();
            let mut counts = Counts::default();
            for value in selected {
                let id = CardId(id(value)?);
                if done.contains(&id) || !seen.insert(id) { continue; }
                let Some(card) = rows.card(id).map_err(storage)? else { continue; };
                if !all_decks.contains(&card.deck_id) || card.original_deck_id.0 != 0 || card.queue.stored() < 0 { continue; }
                let kind = match card.card_type { CardType::New => Kind::New,CardType::Review => Kind::Review,_ => Kind::Learning };
                match kind { Kind::New => counts.new+=1,Kind::Review => counts.review+=1,_ => counts.learning+=1 }
                main.push(Entry {id,kind,mtime:card.mtime});
            }
            queues.push(SessionQueue::new(Queue {deck:roots[0],main,learning:Vec::new(),learning_cutoff:now.div_euclid(1000),
                learn_ahead:env.ahead,counts,remaining_limits:Default::default(),today:day.today,next_day_at:day.next_day_at,
                fsrs:true,review_limit_reached:false,new_limit_reached:false},0));
        } else {
            for deck in roots {
                queues.push(SessionQueue::new(queue::build_overlay(&rows,&env,deck,&restored).map_err(storage)?,0));
            }
        }
        let balancer = states::balancing(&rows,now,west,day)?;
        let mut value = Self {day,env,queues,balancer,practice};
        // Temporary selections are created/validated by operations. Saved
        // filtered decks ordinarily arrive here as their stored membership.
        value.restrict_selection(scope)?;
        if let Some(keep) = keep.and_then(|v|v.parse::<i64>().ok()).map(CardId) {
            for q in &mut value.queues {
                if q.presented(keep) { q.set_current(Some(keep)); break; }
            }
        }
        Ok(value)
    }

    fn restrict_selection(&mut self, scope: &Value) -> Result<()> {
        let Some(ids) = scope.get("ids").and_then(Value::as_array) else {return Ok(());};
        let selected = ids.iter().map(|v|id(v).map(CardId)).collect::<Result<BTreeSet<_>>>()?;
        let done = done(scope);
        self.retain(|id| selected.contains(&id) && !done.contains(&id));
        Ok(())
    }

    fn retain(&mut self, mut keep: impl FnMut(CardId)->bool) {
        for q in &mut self.queues {
            let mut value = q.value().clone();
            value.main.retain(|e|keep(e.id));
            value.learning.retain(|e|keep(e.id));
            value.counts = Counts::default();
            for e in &value.main {
                match e.kind {Kind::New=>value.counts.new+=1,Kind::Review=>value.counts.review+=1,_=>value.counts.learning+=1}
            }
            value.counts.learning += value.learning.iter().filter(|e| e.due <= value.learning_cutoff+i64::from(value.learn_ahead)).count() as u32;
            q.rebuild(value,q.build());
        }
    }

    pub(super) fn exclude_done(&mut self, scope: &Value) {
        if scope.get("ids").is_some() { let done = done(scope); self.retain(|id|!done.contains(&id)); }
    }

    pub(super) fn entries(&mut self, now: i64) -> Vec<(usize,Entry)> {
        let mut entries = Vec::new();
        // The kept current may belong to a later root after an external edit.
        let current = self.queues.iter().position(|q|q.current().is_some());
        let order = current.into_iter().chain((0..self.queues.len()).filter(|i|Some(*i)!=current));
        for index in order {
            entries.extend(self.queues[index].read(now.div_euclid(1000),3).into_iter().map(|e|(index,e)));
            if entries.len() >= 3 { break; }
        }
        entries.truncate(3);
        entries
    }

    pub(super) fn accept(&mut self, before: &Card, after: &Card, chosen: State, buried: &[CardId], now: i64) -> Result<()> {
        let owner = self.queues.iter().position(|q|q.presented(before.id)).ok_or_else(invalid)?;
        self.queues[owner].answer(before.id,Requeue::from_answer(after,chosen,self.day.next_day_at),buried,now.div_euclid(1000)).map_err(|_|invalid())?;
        // Siblings may belong to a different root in Today's walk.
        for (index,q) in self.queues.iter_mut().enumerate() {
            if index==owner {continue;}
            let mut value=q.value().clone();
            value.main.retain(|e| {
                if !buried.contains(&e.id) {return true;}
                let count=match e.kind {Kind::New=>&mut value.counts.new,Kind::Review=>&mut value.counts.review,_=>&mut value.counts.learning};
                *count=count.saturating_sub(1);false
            });
            q.rebuild(value,q.build());
        }
        if after.queue == CardQueue::Review && let Some(cache) = &mut self.balancer {
            let preset = self.env.index(if before.original_deck_id.0 != 0 {before.original_deck_id} else {before.deck_id})
                .and_then(|i|match &self.env.decks[i].kind.kind {DeckKind::Normal(n)=>Some(meguri_model::ids::DeckConfigId(n.config_id)),_=>None});
            if let Some(preset) = preset {cache.append(preset,after.interval,LoadEntry {card:after.id,note:after.note_id});}
        }
        Ok(())
    }

    pub(super) fn head(&mut self, c: &Connection, now: i64, west: i32) -> Result<Value> {
        let entries = self.entries(now);
        let rows = BorrowedRows(c);
        let mut rendered = Vec::new();
        let mut boundaries = Vec::new();
        for (index,entry) in entries {
            let card = rows.card(entry.id).map_err(storage)?.ok_or_else(missing)?;
            let prediction = states::Prediction::read(c,&card,now,self,west)?;
            let mut value = super::super::render::card(c,&card,now)?;
            let mut labels = serde_json::Map::new();
            let mut predicted = serde_json::Map::new();
            let siblings = if prediction.preview || self.practice {Vec::new()} else {
                rows.cards_of_note(card.note_id).map_err(storage)?.into_iter()
                    .filter(|s|s.id!=card.id && answer::siblings::allowed(card.queue,s.queue,prediction.preset.fields()))
                    .map(|s|s.id).collect::<Vec<_>>()
            };
            for (name,chosen) in ["again","hard","good","easy"].into_iter().zip(prediction.answers()) {
                labels.insert(name.into(),Value::String(if self.practice {String::new()} else {chosen.label.text()}));
                let requeue = if self.practice {None} else {
                    let plan = answer::plan(&card,prediction.states.current,chosen,&prediction.preset,prediction.retention,self.day.today,now,0).map_err(|_|invalid())?;
                    Requeue::from_answer(&plan.card,chosen.state,self.day.next_day_at)
                };
                let next = self.queues[index].predict_shown(card.id,[requeue;4],&siblings,now.div_euclid(1000)).map_err(|_|invalid())?[0];
                let next = next.or_else(|| self.queues.iter().enumerate().filter(|(i,_)|*i!=index).find_map(|(_,q)| {
                    let mut q=q.clone();q.read(now.div_euclid(1000),usize::MAX).iter().find(|e|!siblings.contains(&e.id)).map(|e|e.id)
                }));
                predicted.insert(name.into(),next.map(|id|json!(id.0.to_string())).unwrap_or(Value::Null));
                match chosen.state {
                    State::Learning(l)|State::Relearning{learning:l,..} => boundaries.push(self.day.next_day_at-i64::from(l.scheduled_secs)),
                    _=>{},
                }
            }
            let object=value.as_object_mut().ok_or_else(invalid)?;
            object.insert("kind".into(),json!(entry.kind.name()));
            object.insert("state_token".into(),json!(prediction.token));
            object.insert("practice".into(),json!(self.practice));
            object.insert("labels".into(),Value::Object(labels));
            object.insert("predicted_next".into(),Value::Object(predicted));
            object.insert("max_answer_milliseconds".into(),json!(prediction.preset.fields().cap_answer_time_to_secs*1000));
            rendered.push(value);
        }
        let mut total=Counts::default();
        for q in &self.queues {let c=q.value().counts;total.new=total.new.saturating_add(c.new);total.learning=total.learning.saturating_add(c.learning);total.review=total.review.saturating_add(c.review);}
        let waiting=self.queues.iter().filter_map(SessionQueue::waiting_until).min();
        let state=if !rendered.is_empty() {json!({"kind":"active"})} else if let Some(at)=waiting {
            json!({"kind":"waiting","ready_at":at.saturating_mul(1000)})
        } else {json!({"kind":"finished","more_ready":self.queues.iter().any(|q|q.value().new_limit_reached || q.value().review_limit_reached)})};
        let second=now.div_euclid(1000);
        let expiry=self.queues.iter().map(|q|q.valid_until(second,boundaries.iter().copied())).filter(|at|*at>second).min()
            .unwrap_or(self.day.next_day_at.max(second+1));
        Ok(json!({"cards":rendered,"counts":counts(total),"state":state,"server_now":now,
            "valid_until":expiry.saturating_mul(1000),"undo":null,"redo":null}))
    }
}

fn done(scope: &Value) -> BTreeSet<CardId> {
    scope["done"].as_array().into_iter().flatten().filter_map(|v|v.as_str()?.parse().ok().map(CardId)).collect()
}
