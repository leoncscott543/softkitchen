//! Step across claims in one reported run. The wall clock sets a reading
//! speed only. It cannot recover time spent in the instrumented program.
use super::{input::Action, pane::*, *};
use crossterm::event::KeyCode;
use halo_core::Relation;
use ratatui::buffer::Buffer;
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
                && p.get(link.to)?.kind == Kind::Operation
                && p.get(link.to)?.ty == "run")
                .then_some(link.to)
        });
    let first = owners.next()?;
    owners.next().is_none().then_some(first)
}

/// A position in the run is an ordinal of a reported operation, never an
/// estimate of elapsed time. Keep just four bytes per operation and a small
/// set of marks for the visible line. No names or payloads are copied.
#[derive(Default)]
pub(super) struct RunOrder {
    run: Option<Id>,
    through: u32,
    ids: Vec<u32>,
    line: Option<Id>,
    marks: Vec<u32>,
}

fn scale(value: usize, from: usize, to: usize) -> usize {
    ((value as u64 * to as u64 + from as u64 / 2) / from.max(1) as u64) as usize
}

impl RunOrder {
    fn locate(&mut self, p: &Pool, op: Id, at: u32) -> Option<(Id, usize)> {
        let run = owner(p, op, at)?;
        if self.run != Some(run) || self.through > at {
            self.run = Some(run);
            self.ids.clear();
            self.through = 0;
            self.line = None;
        }
        if self.through != at {
            let start = self.ids.len();
            for edge in p.incoming(run).take_while(|id| id.number() > self.through) {
                if edge.number() > at {
                    continue;
                }
                let link = p.get(edge)?.link?;
                if link.relation == Relation::Part
                    && link.scope == Some(run)
                    && owner(p, link.from, at) == Some(run)
                {
                    self.ids.push(link.from.number());
                }
            }
            self.ids[start..].reverse();
            if !self.ids[start.saturating_sub(1)..].is_sorted() {
                self.ids.sort_unstable();
                self.ids.dedup();
            }
            self.through = at;
            self.line = None;
        }
        Some((run, self.ids.binary_search(&op.number()).ok()?))
    }

    fn mark(&mut self, p: &Pool, line: Id, width: usize) {
        if self.line == Some(line) && self.marks.len() == width {
            return;
        }
        self.line = Some(line);
        self.marks.clear();
        self.marks.resize(width, 0);
        // A cell can contain several events. Mark one that really refers
        // to this line so clicking a mark returns to that occurrence.
        for edge in p.incoming(line).filter(|id| id.number() <= self.through) {
            let claim = p.get(edge).unwrap().link.unwrap();
            if claim.relation == Relation::Corresponds && claim.scope == self.run {
                let id = claim.from.number();
                if let Ok(index) = self.ids.binary_search(&id) {
                    let col = scale(index, self.ids.len() - 1, width - 1);
                    if self.marks[col] == 0 {
                        self.marks[col] = id;
                    }
                }
            }
        }
    }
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
    pub(super) fn timeline(&mut self, buf: &mut Buffer, p: &Pool, a: Rect, id: Id) {
        if a.width < 23 || a.height < 2 {
            return;
        }
        let Some((_, line)) = source::origin(p, id, self.painted) else {
            return;
        };
        let Some((run, index)) = self.order.locate(p, id, self.painted) else {
            return;
        };
        let n = self.order.ids.len();
        let w = a.width as usize;
        self.order.mark(p, line, w);
        let pos = scale(index, n - 1, w - 1);
        let label = format!("{} / {n}", index + 1);
        let left = (w - label.len()) as u16;
        let title = row(a, 0);
        let used = self.button(
            buf,
            part(title, 0, left.saturating_sub(1)),
            &format!("Run #{}", run.number()),
            QUIET,
            Action::Open(run),
        );
        if left > used + 13 {
            self.button(
                buf,
                rest(title, used + 2),
                "● this line",
                LIVE,
                Action::Open(line),
            );
        }
        self.button(buf, rest(title, left), &label, FOCUS, Action::Open(id));
        for x in 0..w {
            let mark = self.order.marks[x];
            let (glyph, ink, target) = if x == pos {
                ("◆", bold(FOCUS), id)
            } else if mark != 0 {
                ("●", bold(LIVE), p.id(mark).unwrap())
            } else {
                let offset = scale(x, w - 1, n - 1);
                ("─", bold(RULE), p.id(self.order.ids[offset]).unwrap())
            };
            self.button(
                buf,
                part(row(a, 1), x as u16, 1),
                glyph,
                ink,
                Action::Seek(target),
            );
        }
    }

    pub(super) fn boundary(&mut self, p: &Pool, last: bool) {
        let Some(op) = self
            .page
            .card
            .id
            .filter(|&id| self.order.locate(p, id, self.painted).is_some())
        else {
            self.error = Some("select a reported VM opcode".into());
            return;
        };
        let target = if last {
            self.order.ids.last()
        } else {
            self.order.ids.first()
        };
        self.seek(p, target.and_then(|&n| p.id(n)).unwrap_or(op));
    }

    pub(super) fn seek(&mut self, p: &Pool, target: Id) {
        self.next_step = None;
        let run = self.page.card.id.and_then(|id| owner(p, id, self.painted));
        if run.is_some() && owner(p, target, self.painted) == run {
            self.held.get_or_insert(self.painted);
            let _ = self.show_event(p, target);
        }
    }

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
            .and_then(|id| match forward {
                Some(direction) => adjacent(p, id, self.painted, direction),
                None => owner(p, id, self.painted)
                    .map(|_| id)
                    .ok_or("select a reported VM opcode"),
            })
            .map_err(|error| self.error = Some(error.into()))?;
        self.show_event(p, next)
    }

    fn show_event(&mut self, p: &Pool, op: Id) -> Result<(), ()> {
        let Some((file, line)) = source::origin(p, op, self.painted) else {
            self.error = Some("missing source for this opcode · inspect links".into());
            return Err(());
        };
        let start = p.get(line).unwrap().range.unwrap().offset as usize;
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
