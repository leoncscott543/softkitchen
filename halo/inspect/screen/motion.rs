//! Animate state changes, never substitute animated symbols for evidence.
use super::{Pane, Status, pane};
use crossterm::event::KeyCode;
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::StatefulWidget,
};
use std::time::{Duration, Instant};
use tachyonfx::{Effect, Interpolation, fx};
use throbber_widgets_tui::{Throbber, ThrobberState, WhichUse};

// A moving highlight must leave every label and number legible, including
// on the first frame and when a second keystroke interrupts the transition.
fn sweep(reverse: bool, tone: Color, ms: u32) -> Effect {
    fx::effect_fn((), (ms, Interpolation::SineOut), move |_, ctx, cells| {
        let x = (ctx.alpha() * (ctx.area.width as f32 + 8.)) as i32 - 4;
        for (pos, cell) in cells {
            if cell.symbol() == " " || matches!(cell.fg, pane::FAIL | pane::WARN | pane::BASE) {
                continue;
            }
            let offset = if reverse {
                ctx.area.right() - pos.x - 1
            } else {
                pos.x - ctx.area.x
            };
            let d = (i32::from(offset) - x).unsigned_abs();
            if d < 5 {
                cell.set_fg(tone);
                if d < 3 {
                    cell.set_bg(pane::SELECT);
                    cell.modifier.insert(Modifier::BOLD);
                }
            }
        }
    })
}

pub(super) struct Motion {
    pub enabled: bool,
    pub color: bool,
    busy: bool,
    spinner: ThrobberState,
    last_step: Instant,
    last_frame: Instant,
    focus: Option<Effect>,
    route: Option<Effect>,
    pub route_area: Rect,
    changes: Option<Effect>,
    count: u32,
}

impl Default for Motion {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            enabled: std::env::var_os("HALO_NO_MOTION").is_none(),
            color: std::env::var_os("NO_COLOR").is_none(),
            busy: false,
            spinner: ThrobberState::default(),
            last_step: now,
            last_frame: now,
            focus: None,
            route: None,
            route_area: Rect::default(),
            changes: None,
            count: 0,
        }
    }
}

impl Motion {
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
        self.focus = None;
        self.route = None;
        self.changes = None;
    }

    pub fn active(&self) -> bool {
        self.enabled
            && (self.focus.is_some()
                || self.route.is_some()
                || self.changes.is_some()
                || (self.busy && self.last_step.elapsed() >= Duration::from_millis(90)))
    }

    pub fn tick(&mut self, state: &Status, live: bool) {
        self.busy = matches!(state.state.as_str(), "building" | "scanning");
        if self.enabled && self.busy && self.last_step.elapsed() >= Duration::from_millis(90) {
            self.spinner.calc_next();
            self.last_step = Instant::now();
        }
        if self.enabled && self.color && live && state.rows > self.count && self.changes.is_none() {
            self.last_frame = Instant::now();
            self.changes = Some(sweep(false, pane::LIVE, 380));
            self.route = Some(fx::fade_from_fg(pane::LIVE, (220, Interpolation::SineOut)));
        }
        self.count = state.rows;
    }

    pub fn go(&mut self, from: Pane, to: Pane, key: KeyCode) {
        use KeyCode::*;
        if !self.enabled || !self.color {
            return;
        }
        self.last_frame = Instant::now();
        let reverse = matches!(
            key,
            Left | Esc | Backspace | BackTab | Char('[' | ',' | '-' | '_')
        );
        self.route = Some(sweep(reverse, pane::FOCUS, 205));
        self.focus = Some(match key {
            Char('p') => fx::fade_from_fg(pane::TEXT, 350),
            _ if reverse || from != to || key == Enter => sweep(reverse, pane::FOCUS, 180),
            Char('+' | '=' | '*') => sweep(false, pane::FOCUS, 260),
            _ => fx::fade_from_fg(pane::FOCUS, 125),
        });
    }

    pub fn spinner(&mut self, buf: &mut Buffer, area: Rect, style: Style) {
        if self.enabled && self.busy && area.width >= 2 {
            let widget = Throbber::default()
                .throbber_set(throbber_widgets_tui::BRAILLE_SIX)
                .throbber_style(style)
                .use_type(WhichUse::Spin);
            StatefulWidget::render(widget, area, buf, &mut self.spinner);
        }
    }

    pub fn finish(&mut self, buf: &mut Buffer, active: Rect, published: Rect) {
        let now = Instant::now();
        let elapsed = now - self.last_frame;
        self.last_frame = now;
        for (fx, area) in [
            (&mut self.focus, active),
            (&mut self.changes, published),
            (&mut self.route, self.route_area),
        ] {
            if let Some(effect) = fx {
                if !area.is_empty() {
                    effect.process(elapsed, buf, area);
                }
                if area.is_empty() || effect.done() {
                    *fx = None;
                }
            }
        }
        if !self.color {
            for cell in &mut buf.content {
                cell.fg = ratatui::style::Color::Reset;
                cell.bg = ratatui::style::Color::Reset;
            }
        }
    }
}
