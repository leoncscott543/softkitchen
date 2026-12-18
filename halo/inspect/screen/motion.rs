//! Animate state changes, never substitute animated symbols for evidence.
use super::{Pane, Status, pane};
use crossterm::event::KeyCode;
use ratatui::{buffer::Buffer, layout::Rect, style::Style, widgets::StatefulWidget};
use std::time::{Duration, Instant};
use tachyonfx::{Effect, Interpolation, Motion as Direction, fx};
use throbber_widgets_tui::{Throbber, ThrobberState, WhichUse};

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
            self.changes = Some(fx::sweep_in(
                Direction::LeftToRight,
                5,
                0,
                pane::LIVE,
                (380, Interpolation::SineOut),
            ));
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
        let direction = match key {
            Left | Esc | Backspace | BackTab | Char('[') => Direction::RightToLeft,
            _ => Direction::LeftToRight,
        };
        self.route = Some(fx::sweep_in(
            direction,
            8,
            0,
            pane::FOCUS,
            (205, Interpolation::SineOut),
        ));
        self.focus = Some(match key {
            Esc | Backspace | BackTab | Char('-' | '_') => {
                fx::sweep_in(Direction::RightToLeft, 5, 0, pane::FOCUS, 170)
            }
            Char('+' | '=' | '*') => fx::sweep_in(Direction::UpToDown, 3, 0, pane::FOCUS, 215),
            Char('p') => fx::fade_from_fg(pane::FOCUS, 350),
            _ if from != to || key == Enter => {
                fx::sweep_in(Direction::LeftToRight, 5, 0, pane::FOCUS, 210)
            }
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
