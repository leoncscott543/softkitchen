//! Step across claims in one reported run. The wall clock sets a reading
//! speed only. It cannot recover time spent in the instrumented program.
use super::*;
use crossterm::event::KeyCode;
use halo_core::Relation;
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_millis(500);

fn owner(p: &Pool, op: Id, at: u32) -> Option<Id> {
    let r = p.get(op)?;
    if op.number() > at || r.kind != Kind::Operation || r.ty != "execution" {
        return None;
    }
    let mut owners = p
        .outgoing(op)
        .filter(|edge| edge.number() <= at)
        .filter_map(|edge| {
            let link = p.get(edge)?.link?;
            (link.relation == Relation::Part
                && link.scope == Some(link.to)
                && p.get(link.to)?.ty == "run")
                .then_some(link.to)
        });
    let first = owners.next()?;
    owners.next().is_none().then_some(first)
}

fn adjacent(p: &Pool, id: Id, at: u32, forward: bool) -> Result<Id, &'static str> {
    let run = owner(p, id, at).ok_or("select a reported VM opcode")?;
    let mut neighbors = p
        .outgoing(id)
        .chain(p.incoming(id))
        .filter(|edge| edge.number() <= at)
        .filter_map(|edge| {
            let link = p.get(edge)?.link?;
            if link.relation != Relation::Precedes || link.scope != Some(run) {
                return None;
            }
            if forward && link.from == id {
                Some(link.to)
            } else if !forward && link.to == id {
                Some(link.from)
            } else {
                None
            }
        });
    let next = neighbors.next().ok_or(if forward {
        "no later opcode here · End returns live"
    } else {
        "no earlier opcode here"
    })?;
    if neighbors.next().is_some() || owner(p, next, at) != Some(run) {
        return Err("ambiguous execution order · inspect links");
    }
    Ok(next)
}

impl Screen {
    pub(super) fn play(&mut self, p: &Pool) {
        if self.next_step.take().is_some() {
            return;
        }
        let Ok(()) = self.move_event(p, None) else {
            return;
        };
        self.next_step = Some(Instant::now() + INTERVAL);
    }

    pub(super) fn step(&mut self, p: &Pool, forward: bool) {
        self.next_step = None;
        let _ = self.move_event(p, Some(forward));
    }

    fn move_event(&mut self, p: &Pool, forward: Option<bool>) -> Result<(), ()> {
        if self
            .page
            .card
            .id
            .is_some_and(|id| owner(p, id, self.painted).is_some())
        {
            // Even an unsuccessful step stops on the opcode the person saw.
            self.held.get_or_insert(self.painted);
        }
        let next = self
            .page
            .card
            .id
            .ok_or("select a reported VM opcode")
            .and_then(|id| {
                let op = match forward {
                    Some(direction) => adjacent(p, id, self.painted, direction)?,
                    None => {
                        owner(p, id, self.painted).ok_or("select a reported VM opcode")?;
                        id
                    }
                };
                let (file, line) = source::origin(p, op, self.painted)
                    .ok_or("missing source for this opcode · inspect links")?;
                let start = p.get(line).unwrap().range.unwrap().offset as usize;
                Ok((op, file, start))
            });
        let (op, file, start) = next.map_err(|error| self.error = Some(error.into()))?;
        // One back step leaves the whole playback, even after a long run.
        if !self.page.stepping || self.page.inspecting {
            self.push();
        }
        self.visit_source(p, op, file, start, true);
        Ok(())
    }

    pub(super) fn advance_playback(&mut self, p: &Pool, now: Instant) -> bool {
        if !self.next_step.is_some_and(|next| now >= next) {
            return false;
        }
        self.next_step = None;
        if self.move_event(p, Some(true)).is_ok() {
            self.next_step = Some(now + INTERVAL);
            self.motion.go(Pane::Flow, Pane::Flow, KeyCode::Right);
        }
        true
    }
}
