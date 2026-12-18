//! Geometry and the controls around a project. A single routed rectangle is
//! used both to draw a control and to decide what a click on it means.
use super::{
    input::{Action, Divider},
    *,
};
use crossterm::event::KeyCode::{self, Char};
use ratatui::{
    buffer::Buffer,
    style::{Color, Modifier, Style},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(super) const BASE: Color = Color::Rgb(10, 16, 16);
pub(super) const TEXT: Color = Color::Rgb(218, 229, 225);
pub(super) const QUIET: Color = Color::Rgb(141, 160, 156);
pub(super) const RULE: Color = Color::Rgb(52, 74, 70);
pub(super) const FOCUS: Color = Color::Rgb(110, 227, 239);
pub(super) const LIVE: Color = Color::Rgb(94, 235, 151);
pub(super) const WARN: Color = Color::Rgb(244, 192, 107);
pub(super) const FAIL: Color = Color::Rgb(255, 130, 120);
pub(super) const SELECT: Color = Color::Rgb(15, 52, 57);
pub(super) const TRACE: Color = Color::Rgb(15, 36, 39);

pub(super) fn bold(color: Color) -> Style {
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

pub(super) fn row(a: Rect, i: u16) -> Rect {
    Rect::new(a.x, a.y.saturating_add(i), a.width, u16::from(i < a.height))
}

pub(super) fn part(r: Rect, left: u16, width: u16) -> Rect {
    Rect::new(
        r.x.saturating_add(left),
        r.y,
        width.min(r.width.saturating_sub(left)),
        r.height,
    )
}

pub(super) fn rest(r: Rect, left: u16) -> Rect {
    part(r, left, u16::MAX)
}

pub(super) fn put(
    buf: &mut Buffer,
    r: Rect,
    text: impl AsRef<str>,
    style: impl Into<Style>,
) -> u16 {
    if r.is_empty() {
        return 0;
    }
    let s = text.as_ref();
    let (x, _) = buf.set_stringn(r.x, r.y, s, r.width as usize, style);
    x.saturating_sub(r.x)
}

pub(super) fn tail(s: &str, width: u16) -> String {
    if s.width() <= width as usize {
        return s.to_owned();
    }
    let mut left = width.saturating_sub(1) as usize;
    let mut start = s.len();
    for (i, ch) in s.char_indices().rev() {
        let Some(n) = left.checked_sub(ch.width().unwrap_or(0)) else {
            break;
        };
        start = i;
        left = n;
    }
    format!("…{}", &s[start..])
}

pub(super) const HELP: &[&str] = &[
    "Explore",
    "  :   Ctrl K   F2    Search actions and open record counts",
    "  z   F11            Maximize or restore the focused pane",
    "  Tab / Shift Tab     Move between panes",
    "  1  2  3  4  5      Tree   source   flow   bytes   links",
    "  ↑ ↓   PgUp PgDn    Move one row or a page    Home first",
    "  ← →   Enter        Fold / open      Esc or right click back",
    "  + −   * _          Zoom one level   expand all / collapse",
    "  Ctrl G   Ctrl L    Jump to line   edit the current query",
    "  Ctrl P             Find file or jump to path:line",
    "  o   v              File history    cycle All / Code / Runs / Data",
    "  s   /              Swap tree and stream    query or jump",
    "  Space   End        Hold / resume    return live",
    "",
    "Inspect",
    "  i   g              Inspect file or row   go to exact source",
    "  c   l   Enter      Open claim   select links   follow target",
    "  d                  Follow the shown input or output",
    "  ,  .   F9  F10     Previous or next reported opcode",
    "  F7   F8            First or last opcode in the selected run",
    "  r                  Replay from here at 2 steps/s or pause",
    "  f                  Core fields and their encoded bytes",
    "  x                  Search by the selected field",
    "  u                  Inspect header totals and memory in bytes",
    "  b   ← →   [ ]      Bytes   step byte   move bit cursor",
    "  Ctrl ← →           Skip 16 bytes   bit zero is the low bit",
    "  p                  Pin / clear a decoded instruction",
    "",
    "Pointer",
    "  Click row or bit   Select    click link arrow to follow",
    "  Double click       Open a row or maximize a pane title",
    "  Wheel              Move in pane     Ctrl wheel zoom tree",
    "  Drag               Change pane width or source height",
    "  Drag the run bar   Seek an opcode   wheel steps through",
    "  Alt arrows         Resize files or source   0 reset",
    "  Ctrl Alt ← →       Resize inspector",
    "",
    "Evidence",
    "  ASM = static decode    VM = reported CPython dispatch",
    "  Green = live activity   Cyan = selection or connection",
    "  Amber = held or missing    Red = error    m toggle motion",
    "  / #17   #115+1156  Jump by ID or image + hex address",
    "  / #17@2.3          Open byte 2 bit 3 of record 17",
    "  q    Quit     NO_COLOR or HALO_NO_MOTION for a quiet terminal",
];

#[derive(Default)]
pub(super) struct Sizes {
    pub width: u16,
    pub tree: Option<u16>,
    pub inspect: Option<u16>,
    pub source: Option<u16>,
}

impl Screen {
    pub(super) fn bind(&mut self, r: Rect, action: Action) {
        if !r.is_empty() {
            self.hits.push((r, action));
        }
    }

    pub(super) fn button(
        &mut self,
        buf: &mut Buffer,
        r: Rect,
        label: &str,
        style: impl Into<Style>,
        action: Action,
    ) -> u16 {
        let width = put(buf, r, label, style);
        self.bind(part(r, 0, width), action);
        width
    }

    pub(super) fn title(&mut self, buf: &mut Buffer, a: Rect, pane: Pane, text: &str, badge: &str) {
        let r = row(a, 0);
        let on = self.page.focus == pane;
        let n = badge.width() as u16;
        let label = if on {
            format!("› {text}")
        } else {
            format!("  {text}")
        };
        let end = if n + label.width() as u16 + 2 <= r.width {
            put(buf, rest(r, r.width - n - 1), badge, QUIET);
            r.width - n - 2
        } else {
            r.width.saturating_sub(1)
        };
        put(
            buf,
            part(r, 0, end),
            label,
            bold(if on { FOCUS } else { QUIET }),
        );
        self.bind(r, Action::Focus(pane));
        self.panels.push((pane, a));
    }

    fn header(&mut self, buf: &mut Buffer, p: &Pool, s: &Status) -> Rect {
        let a = buf.area;
        let w = a.width;
        let r = row(a, 0);
        let start = if w >= 66 {
            "  ◉  HALO   /   CORE   "
        } else {
            " HALO  "
        };
        let mut x = self.button(buf, r, start, bold(TEXT), Action::Key(Char(':')));
        let held = self.held.is_some() || self.page.query.at.is_some();
        let tone = if held { WARN } else { LIVE };
        let (mode, key) = if self.next_step.is_some() {
            ("▶ PLAY", 'r')
        } else if held {
            ("■ HOLD", ' ')
        } else {
            ("● LIVE", ' ')
        };
        x += self.button(buf, rest(r, x), mode, bold(tone), Action::Key(Char(key))) + 2;
        if held {
            x += put(
                buf,
                rest(r, x),
                format!("+{:06}  ", s.rows.saturating_sub(self.painted)),
                WARN,
            );
        }
        let rows = view::noun(s.rows as usize, "row", "rows");
        let numbers = if w >= 96 {
            format!(
                "{:>8} {rows:<4}   {:>6} {:<5}  {:>7} KiB  ",
                s.rows,
                p.stats().files,
                if p.stats().files == 1 {
                    "file"
                } else {
                    "files"
                },
                p.stats().unique_bytes.div_ceil(1024)
            )
        } else if w >= 64 {
            format!("{:>8} {rows:<4}  ", s.rows)
        } else {
            String::new()
        };
        let published = rest(r, w.saturating_sub(numbers.len() as u16));
        if published.x > x + 3 {
            let info = part(r, x, published.x - x - 1);
            self.motion.spinner(buf, part(info, 0, 2), LIVE.into());
            let (tone, filter) = match s.state.as_str() {
                "failure" => (FAIL, "kind=diagnostic"),
                "success" | "building" => (QUIET, "kind=build"),
                _ => (QUIET, "kind=file head"),
            };
            let n = self.button(buf, rest(info, 2), &s.state, tone, Action::Query(filter));
            let more = rest(info, 4 + n);
            if more.width >= 10 {
                let count = |ty: &str| {
                    p.count(&Query {
                        ty: Some(ty.into()),
                        ..Query::default()
                    })
                };
                if count("run") > 0 {
                    let end = count("trace-end") > 0;
                    let (suffix, ink) = if count("events") > 0 {
                        ("gap", WARN)
                    } else if end {
                        ("end", QUIET)
                    } else {
                        ("open", LIVE)
                    };
                    let label = format!("VM {:>5}  {suffix}", count("execution"));
                    self.button(buf, more, &label, ink, Action::Query("type=execution"));
                }
            }
        }
        if !numbers.is_empty() {
            put(buf, published, numbers, QUIET);
            self.bind(part(published, 0, 13), Action::Query(""));
            self.bind(part(published, 13, 14), Action::Query("kind=file head"));
            self.bind(rest(published, 27), Action::Key(Char('u')));
        }
        let r = row(a, 1);
        let mut x = 1;
        if w >= 62 {
            for (label, key, active) in [
                (" Explorer ", 't', !self.page.stream),
                (" Stream ", 's', self.page.stream),
            ] {
                let ink = if active {
                    bold(FOCUS).bg(SELECT)
                } else {
                    Style::default().fg(QUIET)
                };
                let action = if key == 's' && active {
                    Action::Focus(Pane::Stream)
                } else {
                    Action::Key(Char(key))
                };
                x += self.button(buf, rest(r, x), label, ink, action) + 1;
            }
        }
        let gaps = p.count(&Query {
            kind: Some(Kind::Gap),
            ..Query::default()
        });
        let mut end = w.saturating_sub(1);
        let alerts = [
            (
                self.pin_at_cut().map_or(0, |id| id.number() as usize),
                "pin #",
                FOCUS,
                Action::Key(Char('p')),
            ),
            (s.lost, "lost ", WARN, Action::Query("kind=gap")),
            (
                p.stats().path_gaps,
                "missing ",
                WARN,
                Action::Query("kind=gap head"),
            ),
            (gaps, "gaps ", WARN, Action::Query("kind=gap")),
        ];
        for (n, label, tone, action) in alerts {
            if n == 0 {
                continue;
            }
            let text = format!(" {label}{n} ");
            if end < x + 14 + text.len() as u16 {
                break;
            }
            end -= text.len() as u16;
            self.button(buf, rest(r, end), &text, tone, action);
        }
        let crumb = if self.page.stream {
            if self.page.filter.is_empty() {
                "all records".into()
            } else {
                format!("/ {}", view::clean(&self.page.filter))
            }
        } else {
            let path = self
                .document
                .as_ref()
                .map_or(self.path(), |d| p.get(d.id).unwrap().name);
            let label = if path == "." {
                self.project.clone()
            } else {
                view::clean(path).replace('/', " › ")
            };
            if self.document.is_some() && !self.page.history {
                format!("{label}:{}", self.page.line + 1)
            } else {
                label
            }
        };
        let trail = self.trail.len();
        if trail > 0 && end > x + 23 {
            for i in trail.saturating_sub(2)..trail {
                if let Some(id) = self.trail[i].card.id {
                    let label = format!("‹ #{}  ", id.number());
                    if end <= x + label.len() as u16 + 10 {
                        break;
                    }
                    x += self.button(buf, rest(r, x), &label, FOCUS, Action::Back(i));
                }
            }
        }
        let r = part(r, x, end.saturating_sub(x));
        let limit = if self.page.stream || self.page.card.id.is_none() {
            r.width
        } else {
            r.width.saturating_sub(24).max(14)
        };
        let used = self.button(
            buf,
            r,
            &tail(&crumb, limit),
            TEXT,
            if self.page.stream {
                Action::Key(Char('/'))
            } else {
                Action::Find
            },
        );
        // Only route ancestors of the path actually visible in the tree.
        // A historical visit can point at a file that no longer exists.
        if !self.page.stream && self.page.exact.is_none() && self.path().contains('/') {
            let hidden = crumb.width().saturating_sub(used as usize);
            let mut child = self.tree.selected();
            while let Some(parent) = self.tree.parent_index(child).filter(|&i| i > 0) {
                let path = self.tree.row(parent).unwrap().path;
                let end = view::clean(path).replace('/', " › ").width();
                let len = view::clean(path.rsplit('/').next().unwrap()).width();
                if end < hidden + len + usize::from(hidden > 0) {
                    break;
                }
                self.bind(
                    part(r, (end - hidden - len) as u16, len as u16),
                    Action::Select(Pane::Tree, parent),
                );
                child = parent;
            }
        }
        let connection = rest(r, used);
        self.route(buf, p, connection);
        published
    }

    fn route(&mut self, buf: &mut Buffer, p: &Pool, r: Rect) {
        let card = self.page.card;
        let Some(id) = card.id else { return };
        if r.width < 18 || card.field.is_some() {
            return;
        }
        let row = p.get(id).unwrap();
        let Some(b) = p.bytes(id) else { return };
        let Some(byte) = b.byte(card.byte) else {
            return;
        };
        if self.menu.is_none() && self.help.is_none() && self.edit.is_none() && !self.usage.open {
            self.motion.route_area = r;
        }
        let mut x = 0;
        if !self.page.stream && !self.page.inspecting {
            if let Some((_, Some(edge))) = self.witness(p) {
                let role = view::clean(p.get(edge).unwrap().name);
                if role.width() + 34 < r.width as usize {
                    x += put(buf, r, "  ── ", RULE);
                    x += self.button(buf, rest(r, x), &role, FOCUS, Action::Open(edge));
                }
            }
        }
        if r.width > x + 33 && row.kind != Kind::File {
            x += put(buf, rest(r, x), " ── ", RULE);
            let label = format!("#{}", id.number());
            x += self.button(buf, rest(r, x), &label, FOCUS, Action::Open(id));
        }
        let available = (r.width.saturating_sub(x + 16) / 3).min(8) as usize;
        if available >= 2 || available >= b.len() {
            let slots = if available < b.len() {
                available - 1
            } else {
                available
            };
            let first = card
                .byte
                .saturating_sub(slots / 2)
                .min(b.len().saturating_sub(slots));
            x += put(buf, rest(r, x), " ── ", RULE);
            if first > 0 {
                x += put(buf, rest(r, x), "…", RULE);
            }
            for i in first..b.len().min(first + slots) {
                let selected = i == card.byte;
                let style = if selected {
                    bold(FOCUS).bg(SELECT).add_modifier(Modifier::UNDERLINED)
                } else {
                    Style::default().fg(QUIET)
                };
                x += self.button(
                    buf,
                    rest(r, x),
                    &format!("{:02X}", b.byte(i).unwrap()),
                    style,
                    Action::Select(Pane::Bytes, i),
                ) + 1;
            }
            if first + slots < b.len() {
                x += put(buf, rest(r, x), "…", RULE);
            }
        }
        let label = format!("bit {} = {}", card.bit, (byte >> card.bit) & 1);
        if r.width >= x + label.len() as u16 + 4 {
            x += put(buf, rest(r, x), " ─› ", RULE);
            self.button(buf, rest(r, x), &label, FOCUS, Action::Key(Char(']')));
        }
    }

    fn footer(&mut self, buf: &mut Buffer) {
        let a = buf.area;
        let r = row(a, a.height - 1);
        if self.usage.open {
            self.button(buf, r, " Esc close ", FOCUS, Action::Key(KeyCode::Esc));
            put(
                buf,
                rest(r, 13),
                "↑ ↓ counter    ← → byte    [ ] bit",
                QUIET,
            );
        } else if self.menu.is_some() {
            self.button(
                buf,
                r,
                " ↑ ↓ move   Enter open   Esc close",
                FOCUS,
                Action::Key(KeyCode::Esc),
            );
        } else if let Some(e) = &self.error {
            put(buf, r, format!(" ! {}    Esc back", view::clean(e)), FAIL);
        } else if let Some(prompt) = &self.edit {
            put(buf, r, prompt.display(r.width), FOCUS);
        } else if self.help.is_some() {
            put(buf, r, " ↑ ↓ scroll    Esc close", FOCUS);
        } else {
            let context = match self.page.focus {
                Pane::Tree => ("+−", "zoom", Char('+')),
                Pane::Flow if self.history_visible() => ("v", "layer", Char('v')),
                Pane::Flow | Pane::Links => ("c", "claim", Char('c')),
                Pane::Source => ("o", "history", Char('o')),
                Pane::Bytes => ("[]", "bits", Char(']')),
                Pane::Fields => ("f", "links", Char('f')),
                Pane::Stream => ("s", "tree", Char('s')),
            };
            let mut x = 1;
            let keys = [
                ("Tab", "focus", KeyCode::Tab),
                (
                    "Enter",
                    if self.page.focus == Pane::Links {
                        "follow"
                    } else {
                        "open"
                    },
                    KeyCode::Enter,
                ),
                context,
                (":", "actions", Char(':')),
                ("f", "fields", Char('f')),
                (
                    "Space",
                    if self.held.is_some() || self.page.query.at.is_some() {
                        "live"
                    } else {
                        "hold"
                    },
                    Char(' '),
                ),
                ("/", "query", Char('/')),
                (
                    "z",
                    if self.maximized { "restore" } else { "fill" },
                    Char('z'),
                ),
                ("Esc", "back", KeyCode::Esc),
                ("?", "keys", Char('?')),
                ("q", "quit", Char('q')),
            ];
            for (k, label, code) in keys {
                if k == "f" && label == "fields" && self.page.focus == Pane::Fields {
                    continue;
                }
                let n = (k.width() + label.len() + 1) as u16;
                let reserve = if k == "q" {
                    0
                } else if k == "?" {
                    7
                } else {
                    15
                };
                if x + n + reserve > r.width {
                    continue;
                }
                put(buf, rest(r, x), k, FOCUS);
                put(buf, rest(r, x + k.width() as u16 + 1), label, QUIET);
                self.bind(part(r, x, n), Action::Key(code));
                x += n + if r.width >= 98 { 3 } else { 2 };
            }
        }
    }

    fn divide(&mut self, buf: &mut Buffer, a: Rect, x: u16, divider: Divider) -> (Rect, Rect) {
        let grip = part(a, x, 1);
        for i in 0..a.height {
            put(buf, row(grip, i), "│", RULE);
        }
        put(buf, Rect::new(grip.x, a.y - 1, 1, 1), "┬", RULE);
        put(buf, Rect::new(grip.x, a.bottom(), 1, 1), "┴", RULE);
        self.bind(grip, Action::Resize(divider));
        (part(a, 0, x), rest(a, x + 1))
    }

    fn split(&mut self, buf: &mut Buffer, a: Rect, y: u16, grip: bool) -> (Rect, Rect) {
        let rail = row(a, y);
        put(buf, rail, "─".repeat(a.width as usize), RULE);
        if rail.x > 0 {
            let left = rail.x - 1;
            let join = if buf[(left, rail.y)].symbol() == "┤" {
                "┼"
            } else {
                "├"
            };
            put(buf, Rect::new(left, rail.y, 1, 1), join, RULE);
        }
        if rail.right() < buf.area.width {
            put(buf, Rect::new(rail.right(), rail.y, 1, 1), "┤", RULE);
        }
        if grip {
            self.bind(rail, Action::Resize(Divider::Source));
        }
        (
            Rect::new(a.x, a.y, a.width, y),
            Rect::new(a.x, rail.y + 1, a.width, a.height - y - 1),
        )
    }

    fn center(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        if self.page.stream {
            self.stream_rows(buf, p, a);
        } else if self.history_visible() {
            self.flow_rows(buf, p, a);
        } else if a.height >= 9 {
            let y = self
                .sizes
                .source
                .map_or(a.height / 2, |v| v.saturating_sub(a.y))
                .clamp(4, a.height - 5);
            let (s, f) = self.split(buf, a, y, true);
            self.source_rows(buf, p, s);
            self.flow_rows(buf, p, f);
        } else if self.page.focus == Pane::Flow {
            self.flow_rows(buf, p, a);
        } else {
            self.source_rows(buf, p, a);
        }
    }

    fn right(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let fields = self.page.card.field.is_some();
        let inspector = matches!(self.page.focus, Pane::Links | Pane::Fields);
        if a.height >= 12 {
            let y = self
                .sizes
                .source
                .map_or((a.height / 2).max(10).min(a.height - 4), |v| {
                    v.saturating_sub(a.y)
                })
                .clamp(7, a.height - 4);
            let (b, l) = self.split(buf, a, y, false);
            self.bytes_rows(buf, p, b);
            self.link_rows(buf, p, l, fields);
        } else if inspector {
            self.link_rows(buf, p, a, fields);
        } else {
            self.bytes_rows(buf, p, a);
        }
    }

    fn layout(&mut self, buf: &mut Buffer, p: &Pool, a: Rect) {
        let w = a.width;
        let pane = self.page.focus;
        if !self.maximized && w >= 78 && a.height >= 10 {
            let t = self
                .sizes
                .tree
                .unwrap_or((w / 5).clamp(17, 40))
                .clamp(15, w - 60);
            let b = self
                .sizes
                .inspect
                .unwrap_or((w.saturating_mul(7) / 20).clamp(29, 58))
                .clamp(28, w - t - 32);
            let (tree, rest) = self.divide(buf, a, t, Divider::Tree);
            let (main, detail) = self.divide(buf, rest, rest.width - b - 1, Divider::Inspect);
            self.tree_rows(buf, p, tree);
            self.center(buf, p, main);
            self.right(buf, p, detail);
        } else if !self.maximized && w >= 58 && a.height >= 9 {
            if pane == Pane::Tree {
                let (tree, main) = self.divide(
                    buf,
                    a,
                    self.sizes.tree.unwrap_or(w / 3).clamp(14, w - 31),
                    Divider::Tree,
                );
                self.tree_rows(buf, p, tree);
                self.center(buf, p, main);
            } else {
                let right = self
                    .sizes
                    .inspect
                    .unwrap_or((w / 2).min(34))
                    .clamp(26, w - 28);
                let (main, detail) = self.divide(buf, a, w - right - 1, Divider::Inspect);
                self.center(buf, p, main);
                self.right(buf, p, detail);
            }
        } else {
            let primary = matches!(pane, Pane::Tree | Pane::Source | Pane::Flow | Pane::Stream);
            let a = if !self.maximized && primary && a.height >= 6 && self.page.card.id.is_some() {
                self.summary(buf, p, row(a, 0));
                Rect::new(a.x, a.y + 1, a.width, a.height - 1)
            } else {
                a
            };
            match pane {
                Pane::Tree => self.tree_rows(buf, p, a),
                Pane::Stream => self.stream_rows(buf, p, a),
                Pane::Source => self.source_rows(buf, p, a),
                Pane::Flow => self.flow_rows(buf, p, a),
                Pane::Bytes => self.bytes_rows(buf, p, a),
                Pane::Links | Pane::Fields => self.link_rows(buf, p, a, pane == Pane::Fields),
            }
        }
    }

    pub(super) fn paint(&mut self, buf: &mut Buffer, p: &Pool, state: &Status) {
        self.hits.clear();
        self.panels.clear();
        self.motion.route_area = Rect::default();
        let a = buf.area;
        self.sizes.width = a.width;
        let (w, h) = (a.width, a.height);
        if w < 26 || h < 7 {
            put(buf, row(a, 0), "HALO  enlarge terminal", Color::Reset);
            self.motion.finish(buf, Rect::default(), Rect::default());
            return;
        }
        buf.set_style(a, Style::default().bg(BASE).fg(TEXT));
        let published = self.header(buf, p, state);
        let rule = "─".repeat(w as usize);
        for y in [2, h - 2] {
            put(buf, row(a, y), &rule, RULE);
        }
        let body = Rect::new(0, 3, w, h - 5);
        if !self.usage.open {
            self.usage.totals = detail::totals(p, state.excluded, state.lost, state.retries);
            self.usage.through = state.rows;
        }
        if self.usage.open {
            self.totals(buf, body);
        } else if self.menu.is_some() {
            self.actions(buf, p, body);
        } else if let Some(scroll) = self.help {
            let values = format!(
                "  {} paths missing    {} excluded    {} lost hints    {} retries",
                p.stats().path_gaps,
                state.excluded,
                state.lost,
                state.retries
            );
            let lines = HELP
                .iter()
                .chain(view::HELP)
                .map(|s| s.to_string())
                .chain([values]);
            let mut items = Vec::new();
            for line in lines {
                if line.width() + 2 <= w as usize {
                    items.push(line);
                    continue;
                }
                let mut current = "  ".to_owned();
                for word in line.split_whitespace() {
                    if current.width() + word.width() + 2 > w as usize {
                        items.push(current);
                        current = "    ".to_owned();
                    }
                    current.push_str(word);
                    current.push(' ');
                }
                items.push(current);
            }
            let scroll = scroll.min(items.len().saturating_sub(body.height as usize));
            self.help = Some(scroll);
            for (i, line) in items
                .iter()
                .skip(scroll)
                .take(body.height as usize)
                .enumerate()
            {
                let ink = if line.starts_with(' ') {
                    Style::default().fg(TEXT)
                } else {
                    bold(FOCUS)
                };
                put(buf, rest(row(body, i as u16), 1), line, ink);
            }
        } else {
            self.layout(buf, p, body);
        }
        self.footer(buf);
        if let Some(edit) = &self.edit {
            self.hits.clear();
            let heading = u16::from(!edit.hint.is_empty() && body.height >= 3);
            let n = (edit.suggestions.len() as u16).min(body.height - heading);
            let choice = if edit.path || edit.text.starts_with('#') {
                Some(edit.selected)
            } else {
                edit.selected.checked_sub(1)
            };
            let top = (choice.unwrap_or(0) + 1).saturating_sub(n as usize);
            if heading != 0 {
                let r = row(a, h - 3 - n);
                put(buf, r, " ".repeat(w as usize), Style::default().bg(TRACE));
                put(
                    buf,
                    rest(r, 2),
                    &edit.hint,
                    Style::default().fg(FOCUS).bg(TRACE),
                );
            }
            for (i, &id) in edit
                .suggestions
                .iter()
                .skip(top)
                .take(n as usize)
                .enumerate()
            {
                let r = row(a, h - 2 - n + i as u16);
                let selected = Some(top + i) == choice;
                let style = if selected {
                    bold(FOCUS).bg(SELECT)
                } else {
                    Style::default().fg(TEXT).bg(BASE)
                };
                put(buf, r, " ".repeat(w as usize), style);
                let text = format!(
                    " {} {}",
                    if selected { "›" } else { " " },
                    if edit.path {
                        let record = p.get(id).unwrap();
                        let name = view::clean(record.name);
                        if record.ty == ENTRY {
                            format!("{} …", tail(&name, w.saturating_sub(5)))
                        } else {
                            tail(&name, w - 3)
                        }
                    } else {
                        format!(
                            "#{:<7} {:<9} {}",
                            id.number(),
                            rows::tag(p, id),
                            rows::caption(p, id)
                        )
                    }
                );
                put(buf, r, text, style);
                self.hits.push((r, Action::Open(id)));
            }
        } else if self.help.is_none() {
            if let Some(hover) = self.hover {
                if let Some((r, _)) = self.hits.iter().rev().find(|(_, a)| *a == hover) {
                    let style = if matches!(hover, Action::Resize(_)) {
                        Style::default().fg(FOCUS)
                    } else {
                        Style::default().add_modifier(Modifier::UNDERLINED)
                    };
                    buf.set_style(*r, style);
                }
            }
        }
        let active = self
            .panels
            .iter()
            .find(|(k, _)| *k == self.page.focus)
            .map_or_else(
                || {
                    if self.menu.is_some() {
                        row(body, 0)
                    } else {
                        Rect::default()
                    }
                },
                |(_, r)| row(*r, 0),
            );
        self.motion.finish(buf, active, published);
    }
}
