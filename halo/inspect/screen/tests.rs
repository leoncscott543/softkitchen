use super::*;
use crossterm::event::{
    KeyCode::{self, *},
    KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use halo_core::{Evidence, Relation};
use ratatui::{buffer::Buffer, style::Color};

fn build(p: &mut Pool, x: u8) -> (Id, Id) {
    // Deliberately synthetic. A real two-compiler test lives in tests/core_cli.rs.
    let code = [0xbe, x, 0, 0, 0];
    let image = p
        .add(
            Kind::Image,
            "fixture",
            "x86_64",
            Some(&code),
            Evidence::Declared,
        )
        .unwrap();
    let source = p
        .put("main.c", "c", format!("return {x};\n").as_bytes())
        .unwrap();
    let line = p
        .span(
            source,
            0..p.bytes(source).unwrap().len(),
            Kind::Line,
            "main.c:1",
            "source",
        )
        .unwrap();
    let id = p.instruction(image, 0x1000, 0..5, "mov", "x86_64").unwrap();
    p.connect(
        id,
        Relation::Corresponds,
        line,
        "fixture",
        Some(image),
        Evidence::Declared,
    )
    .unwrap();
    (id, line)
}

fn screen(p: &Pool, q: &str) -> Screen {
    let mut s = Screen::new(q, Query::parse(q).unwrap());
    s.motion.enabled = false;
    s.sync(p);
    s
}

fn key(s: &mut Screen, p: &Pool, code: KeyCode) {
    assert!(s.input(p, KeyEvent::new(code, KeyModifiers::NONE)));
    s.sync(p);
}

fn draw(s: &mut Screen, p: &Pool, w: u16, h: u16) -> Buffer {
    let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
    let state = Status {
        rows: p.len(),
        state: "watching".into(),
        lost: 0,
        excluded: 0,
        retries: 0,
    };
    s.sync(p);
    s.paint(&mut buf, p, &state);
    buf
}

fn text(buf: &Buffer) -> String {
    buf.content
        .chunks(buf.area.width.max(1) as usize)
        .map(|line| line.iter().map(|c| c.symbol()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn hold_pin_follow_back_and_compare() {
    let mut p = Pool::new().unwrap();
    let (old, line) = build(&mut p, 2);
    let mut s = screen(&p, "op=mov");
    for k in [Char('p'), Enter, Right] {
        key(&mut s, &p, k);
    }
    let before = text(&draw(&mut s, &p, 113, 26));
    assert!(before.contains("+000001 02"), "{before}");
    assert_eq!(s.pin, Some(old));
    let cut = p.len();
    let (now, _) = build(&mut p, 10);
    p.connect(
        old,
        Relation::Corresponds,
        now,
        "later",
        None,
        Evidence::Declared,
    )
    .unwrap();
    let held = text(&draw(&mut s, &p, 113, 26));
    assert!(held.lines().skip(1).eq(before.lines().skip(1)));
    assert!(held.contains("HOLD"));
    key(&mut s, &p, Enter);
    assert_eq!(s.page.card.id, Some(line));
    key(&mut s, &p, Esc);
    assert_eq!(s.page.card.byte, 1);
    key(&mut s, &p, Char(' '));
    let active = text(&draw(&mut s, &p, 113, 26));
    assert!(active.contains("return 10;"), "{active}");
    assert!(
        active.contains("XOR 00001000") && active.contains("bit 3"),
        "{active}"
    );
    let (space, pc) = p.location(now).unwrap();
    let address = format!("#{}+{:x}", space.number(), pc + 3);
    s.submit(&p, format!("op=mov at={cut}")).unwrap();
    s.sync(&p);
    assert!(s.submit(&p, address.clone()).is_err());
    assert!(!text(&draw(&mut s, &p, 113, 26)).contains("later"));
    s.submit(&p, "op=mov".into()).unwrap();
    s.sync(&p);
    s.submit(&p, address).unwrap();
    assert_eq!(s.page.card.id, Some(now));
}

#[test]
fn an_arrival_between_paint_and_enter_does_not_retarget_the_click() {
    let mut p = Pool::new().unwrap();
    let (old, _) = build(&mut p, 2);
    let mut s = screen(&p, "op=mov");
    let cut = s.painted;
    let (new, _) = build(&mut p, 10);
    key(&mut s, &p, Enter);
    assert_eq!(s.page.card.id, Some(old));
    assert_eq!(s.painted, cut);
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(new));
    key(&mut s, &p, Char('p'));
    s.submit(&p, format!("at={cut} op=mov")).unwrap();
    let early = text(&draw(&mut s, &p, 96, 24));
    assert!(!early.contains("pin #") && !early.contains("XOR"));
}

#[test]
fn explorer_zoom_hold_edit_and_recovery() {
    let mut p = Pool::new().unwrap();
    p.directory(".").unwrap();
    let mut s = screen(&p, "");
    draw(&mut s, &p, 80, 24);
    p.directory("a").unwrap();
    p.directory("a/b").unwrap();
    let id = p.put("a/b/f.c", "c", b"one\r\ntwo\nthree").unwrap();
    key(&mut s, &p, Char('*'));
    assert!(s.tree.reveal("a/b/f.c"));
    s.sync(&p);
    key(&mut s, &p, Enter);
    key(&mut s, &p, Down);
    assert_eq!(s.page.card.byte, 5);
    assert_eq!(s.page.line, 1);
    key(&mut s, &p, Char(' '));
    p.put("a/aa.txt", "utf8", b"abc").unwrap();
    p.missing("a/b/f.c", "locked").unwrap();
    assert!(text(&draw(&mut s, &p, 98, 26)).contains("three"));
    assert_eq!(s.tree_id(), Some(id));
    key(&mut s, &p, End);
    assert!(text(&draw(&mut s, &p, 98, 26)).contains("! f.c"));
    let new = p.put("a/b/f.c", "c", b"ready").unwrap();
    s.sync(&p);
    assert_eq!(s.tree_id(), Some(new));
    assert_eq!(s.page.line, 0);
    key(&mut s, &p, Char('-'));
    assert_eq!(s.path(), "a/b");
    key(&mut s, &p, Char('+'));
    assert!(s.tree.reveal("a/b/f.c"));
    p.remove("a/b/f.c").unwrap();
    s.sync(&p);
    assert_eq!(s.path(), "a/b");
}

#[test]
fn tree_to_claim_scope_bits_and_exact_source() {
    let mut p = Pool::new().unwrap();
    let (id, line) = build(&mut p, 2);
    let (space, _) = p.location(id).unwrap();
    let mut s = screen(&p, "");
    let frame = text(&draw(&mut s, &p, 113, 26));
    for label in [
        "main.c:1",
        "return 2;",
        "mov esi,2h",
        "static",
        "0 0 0 0 0 0 1 0",
    ] {
        assert!(frame.contains(label), "{label}: {frame}");
    }
    key(&mut s, &p, Enter);
    key(&mut s, &p, Enter);
    assert_eq!(s.page.focus, Pane::Flow);
    key(&mut s, &p, Char('c'));
    let claim = s.page.card.id.unwrap();
    assert_eq!(p.get(claim).unwrap().link.unwrap().to, line);
    key(&mut s, &p, Down);
    key(&mut s, &p, Down);
    key(&mut s, &p, Enter);
    assert_eq!(s.page.card.id, Some(space));
    key(&mut s, &p, Esc);
    key(&mut s, &p, Esc);
    assert_eq!(s.page.card.id, Some(id));
    key(&mut s, &p, Right);
    key(&mut s, &p, Char('['));
    assert_eq!((s.page.card.byte, s.page.card.bit), (1, 1));
    key(&mut s, &p, Char('g'));
    let file = p.head("main.c").unwrap();
    assert_eq!(s.page.exact, Some(file));
    assert_eq!(s.page.line, 0);
    build(&mut p, 10);
    key(&mut s, &p, Esc);
    assert_eq!(
        (s.page.card.id, s.page.card.byte, s.page.card.bit),
        (Some(id), 1, 1)
    );
}

#[test]
fn field_view_exposes_typed_values_and_navigable_claims() {
    use halo_core::Value;
    let mut p = Pool::new().unwrap();
    let series = p.series("speed", Value::F64(1.)).unwrap();
    let sample = p.push(series, Value::F64(-0.)).unwrap();
    let mut s = screen(&p, "kind=sample");
    key(&mut s, &p, Char('f'));
    let frame = text(&draw(&mut s, &p, 118, 32));
    assert!(
        frame.contains("F64(-0.0)") && frame.contains("80  1 0 0 0 0 0 0 0"),
        "{frame}"
    );
    key(&mut s, &p, Down);
    key(&mut s, &p, Enter);
    assert_eq!(s.page.card.id, Some(series.id()));
    key(&mut s, &p, Enter);
    assert_eq!(s.page.card.id, Some(sample));
    key(&mut s, &p, Esc);
    key(&mut s, &p, Esc);
    assert_eq!(s.page.card.field, Some(1));
}

fn pointer(s: &mut Screen, p: &Pool, action: input::Action, kind: MouseEventKind) {
    let r = s
        .hits
        .iter()
        .rev()
        .find_map(|&(r, a)| (a == action).then_some(r))
        .unwrap();
    assert!(s.mouse(
        p,
        MouseEvent {
            kind,
            column: r.x,
            row: r.y,
            modifiers: KeyModifiers::NONE
        }
    ));
    s.sync(p);
}

#[test]
fn click_hover_drag_fields_and_back_are_real_hit_targets() {
    use MouseEventKind::{Down, Drag, Moved, Up};
    use input::{Action, Divider};
    let mut p = Pool::new().unwrap();
    let (id, line) = build(&mut p, 2);
    let mut s = screen(&p, "");
    draw(&mut s, &p, 124, 31);
    let click = Down(MouseButton::Left);
    pointer(&mut s, &p, Action::Bit(1, 1), Moved);
    assert_eq!(s.hover, Some(Action::Bit(1, 1)));
    pointer(&mut s, &p, Action::Bit(1, 1), click);
    assert_eq!((s.page.card.byte, s.page.card.bit), (1, 1));
    pointer(&mut s, &p, Action::Bit(3, 4), Drag(MouseButton::Left));
    assert_eq!((s.page.card.byte, s.page.card.bit), (3, 4));
    draw(&mut s, &p, 124, 31);
    pointer(&mut s, &p, Action::Resize(Divider::Tree), click);
    s.mouse(
        &p,
        MouseEvent {
            kind: Drag(MouseButton::Left),
            column: 32,
            row: 8,
            modifiers: KeyModifiers::NONE,
        },
    );
    pointer(
        &mut s,
        &p,
        Action::Resize(Divider::Tree),
        Up(MouseButton::Left),
    );
    draw(&mut s, &p, 124, 31);
    assert_eq!(s.panels[0].1.width, 32);
    pointer(&mut s, &p, Action::Follow(0), click);
    assert_eq!(s.page.card.id, Some(line));
    draw(&mut s, &p, 124, 31);
    pointer(&mut s, &p, Action::Back(0), click);
    assert_eq!(
        (s.page.card.id, s.page.card.byte, s.page.card.bit),
        (Some(id), 3, 4)
    );
    key(&mut s, &p, End);
    assert_eq!((s.page.card.byte, s.page.card.bit), (3, 4));
    pointer(&mut s, &p, Action::Key(Char('f')), click);
    assert_eq!(s.page.focus, Pane::Fields);
    key(&mut s, &p, Char('0'));
    assert_eq!(s.sizes.tree, None);
}

#[test]
fn every_view_fits_and_escapes_project_controls_without_color() {
    let mut p = Pool::new().unwrap();
    p.directory(".").unwrap();
    p.put(
        "長い名前e\u{301}/🔌.txt",
        "text",
        "hello\twide 世界\u{202e}\x1b]8;;bad\x07hello\\t\n".as_bytes(),
    )
    .unwrap();
    build(&mut p, 2);
    let mut s = screen(&p, "");
    s.touched = true;
    s.motion.color = false;
    assert!(s.tree.reveal("長い名前e\u{301}/🔌.txt"));
    let display = text(&draw(&mut s, &p, 166, 32));
    assert!(display.contains(r"hello\t"), "{display}");
    for keycode in [
        Char('t'),
        Enter,
        Char('3'),
        Char('s'),
        Enter,
        Char('f'),
        Enter,
        Char('b'),
        Char('?'),
        End,
        Esc,
        Char('/'),
    ] {
        key(&mut s, &p, keycode);
        for (w, h) in [
            (0, 0),
            (1, 7),
            (25, 8),
            (26, 7),
            (42, 9),
            (48, 10),
            (59, 14),
            (65, 15),
            (77, 15),
            (78, 15),
            (79, 17),
            (80, 24),
            (120, 30),
            (192, 42),
        ] {
            let buf = draw(&mut s, &p, w, h);
            assert!(
                s.hits
                    .iter()
                    .all(|(r, _)| r.right() <= w && r.bottom() <= h),
                "{w}×{h}"
            );
            assert!(buf.content.iter().all(|c| {
                c.fg == Color::Reset
                    && c.bg == Color::Reset
                    && !c
                        .symbol()
                        .chars()
                        .any(|c| c.is_control() || c == '\u{202e}')
            }));
        }
    }
}

#[test]
fn precise_jumps_search_and_history_survive_switching_views() {
    let mut p = Pool::new().unwrap();
    let (id, _) = build(&mut p, 2);
    p.put("src/a b", "utf8", b"here\nthere\n").unwrap();
    p.put("src2/a b", "utf8", b"other").unwrap();
    let mut s = screen(&p, "");
    assert!(s.input(&p, KeyEvent::new(Char('p'), KeyModifiers::CONTROL)));
    for c in "src/a b:0".chars() {
        key(&mut s, &p, Char(c));
    }
    key(&mut s, &p, Enter);
    assert!(s.error.is_some());
    for k in [Backspace, Char('2'), Enter] {
        key(&mut s, &p, k);
    }
    assert_eq!((s.path(), s.page.line), ("src/a b", 1));
    for k in [Char('s'), Esc] {
        key(&mut s, &p, k);
    }
    assert_eq!((s.path(), s.page.line), ("src/a b", 1));
    s.submit(&p, format!("#{}@1.3", id.number())).unwrap();
    assert_eq!(
        (s.page.focus, s.page.card.byte, s.page.card.bit),
        (Pane::Bytes, 1, 3)
    );
    for suffix in ["@1.8", "@5", "@-1", "@1."] {
        assert!(s.submit(&p, format!("#{}{suffix}", id.number())).is_err());
    }
    for k in [Esc, Char('1'), Left, Char('o')] {
        key(&mut s, &p, k);
    }
    assert_eq!(s.path(), "src");
    assert_eq!(s.history.len(), 1);
    assert_eq!(p.get(s.page.card.id.unwrap()).unwrap().name, "src/a b");
    s.submit(&p, r#"type=utf8 name="hello at=2" at=5"#.into())
        .unwrap();
    key(&mut s, &p, End);
    assert_eq!(s.page.filter, r#"type=utf8 name="hello at=2""#);
    assert_eq!(s.page.query, Query::parse(&s.page.filter).unwrap());
}

#[test]
fn effects_do_not_alter_evidence_or_keep_idle_frames_running() {
    let mut p = Pool::new().unwrap();
    build(&mut p, 2);
    let mut s = screen(&p, "");
    s.motion.color = true;
    let before = text(&draw(&mut s, &p, 100, 24));
    key(&mut s, &p, Char('m'));
    key(&mut s, &p, Char('1'));
    assert!(s.motion.active());
    assert_eq!(text(&draw(&mut s, &p, 100, 24)), before);
    draw(&mut s, &p, 25, 4);
    assert!(!s.motion.active());
    key(&mut s, &p, Char('m'));
    assert!(!s.motion.active());
}

#[test]
#[ignore = "local frame measurements, see halo/MEASUREMENTS.md"]
fn frame_budget() {
    use ratatui::backend::{Backend, CrosstermBackend};
    use std::{hint::black_box, time::Instant};
    let mut p = Pool::new().unwrap();
    for n in 0..128 {
        build(&mut p, n);
    }
    for large in [false, true] {
        if large {
            for n in 0..100_000 {
                p.put(
                    &format!("source/file-{n:05}.c"),
                    "c",
                    format!("return {n};\n").as_bytes(),
                )
                .unwrap();
            }
        }
        let mut s = screen(&p, if large { "" } else { "op=mov" });
        s.motion.color = true;
        s.touched = true;
        if large {
            s.tree.zoom(isize::MAX);
        }
        let state = Status {
            rows: p.len(),
            state: "watching".into(),
            lost: 0,
            excluded: 0,
            retries: 0,
        };
        let mut front = Buffer::empty(Rect::new(0, 0, 113, 26));
        let mut back = front.clone();
        let mut bytes = Vec::with_capacity(16384);
        for full in [true, false] {
            let mut samples = Vec::with_capacity(2000);
            for n in 0..2100 {
                let start = Instant::now();
                if large {
                    s.tree.select((n * 7919) % 100_000 + 3);
                } else {
                    s.page.position = n % 16;
                }
                back.reset();
                s.sync(&p);
                s.paint(&mut back, &p, &state);
                bytes.clear();
                let mut output = CrosstermBackend::new(&mut bytes);
                if full {
                    output
                        .draw(
                            back.content
                                .iter()
                                .enumerate()
                                .map(|(n, c)| ((n % 113) as u16, (n / 113) as u16, c)),
                        )
                        .unwrap();
                } else {
                    output.draw(front.diff(&back).into_iter()).unwrap();
                }
                black_box(&bytes);
                std::mem::swap(&mut front, &mut back);
                if n >= 100 {
                    samples.push(start.elapsed().as_nanos());
                }
            }
            samples.sort_unstable();
            println!(
                "113x26 n=2000, large tree={large} full={full}, p50 {} ns p99 {} ns",
                samples[1000], samples[1980]
            );
        }
    }
}

#[test]
fn action_counts_select_the_held_prefix_and_resume_the_filter() {
    let mut p = Pool::new().unwrap();
    let (old, _) = build(&mut p, 2);
    let mut s = screen(&p, "");
    key(&mut s, &p, Char(' '));
    let (new, _) = build(&mut p, 10);
    for k in ":decoded".chars() {
        key(&mut s, &p, Char(k));
    }
    let buf = text(&draw(&mut s, &p, 94, 28));
    assert!(
        buf.lines()
            .any(|l| l.contains("kind=instruction") && l.trim_end().ends_with('1')),
        "{buf}"
    );
    key(&mut s, &p, Enter);
    assert_eq!((s.page.stream, s.page.card.id), (true, Some(old)));
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(new));
    key(&mut s, &p, Esc);
    key(&mut s, &p, Char(':'));
    for c in "input".chars() {
        key(&mut s, &p, Char(c));
    }
    draw(&mut s, &p, 26, 7);
    let choose = s
        .hits
        .iter()
        .find_map(|&(_, a)| matches!(a, input::Action::Choose(_)).then_some(a))
        .unwrap();
    pointer(&mut s, &p, choose, MouseEventKind::Down(MouseButton::Left));
    assert_eq!(s.page.filter, "rel=input");
}

#[test]
fn follow_the_current_line_then_inspect_one_event_and_its_value() {
    let mut p = Pool::new().unwrap();
    let file = p.put("main.py", "utf8", b"x = 1\n").unwrap();
    let line = p
        .span(file, 0..6, Kind::Line, "main.py:1", "source")
        .unwrap();
    let run = p
        .add(
            Kind::Operation,
            "private log",
            "run",
            None,
            Evidence::Declared,
        )
        .unwrap();
    let emit = |p: &mut Pool, i: i64| {
        let op = p
            .add(
                Kind::Operation,
                &format!("{i} STORE_FAST f+4 L1"),
                "execution",
                Some(&[0x7d, 0]),
                Evidence::Observed,
            )
            .unwrap();
        p.connect(
            op,
            Relation::Corresponds,
            line,
            "cpython",
            Some(run),
            Evidence::Derived,
        )
        .unwrap();
        let data = p
            .add(
                Kind::Data,
                &format!("x = {i}"),
                "i64le",
                Some(&i.to_le_bytes()),
                Evidence::Derived,
            )
            .unwrap();
        p.connect(
            op,
            Relation::Output,
            data,
            "x",
            Some(run),
            Evidence::Observed,
        )
        .unwrap();
        (op, data)
    };
    p.connect(
        file,
        Relation::Input,
        run,
        "source-sha256",
        Some(run),
        Evidence::Derived,
    )
    .unwrap();
    emit(&mut p, 1);
    let mut s = screen(&p, "");
    let (two, data) = emit(&mut p, 2);
    let frame = text(&draw(&mut s, &p, 125, 28));
    assert!(
        frame.contains("→ x = 2") && frame.contains("VM     2  open"),
        "{frame}"
    );
    assert_eq!(s.page.card.id, Some(two));
    key(&mut s, &p, Char('d'));
    let (three, _) = emit(&mut p, 3);
    assert!(text(&draw(&mut s, &p, 125, 28)).contains("VM     3  open"));
    assert_eq!(s.page.card.id, Some(data));
    key(&mut s, &p, Char('g'));
    assert_eq!(s.page.card.id, Some(two));
    assert_eq!(s.page.exact, Some(file));
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(three));
    for layer in [history::Layer::Runs, history::Layer::Data] {
        s.layer(layer);
        s.sync(&p);
        assert_eq!(s.count(), 3);
        let kind = p.get(s.page.card.id.unwrap()).unwrap().kind;
        assert_eq!(
            kind,
            if layer == history::Layer::Runs {
                Kind::Operation
            } else {
                Kind::Data
            }
        );
    }
}

#[test]
fn jump_early_and_refresh_search_as_the_scan_advances() {
    let mut p = Pool::new().unwrap();
    let mut s = screen(&p, "");
    s.goto = Some("src/last.py:2".into());
    s.land(&p, false);
    assert!(s.goto.is_some() && s.error.is_none());
    p.put("src/last.py", "utf8", b"first\nsecond\n").unwrap();
    s.sync(&p);
    s.land(&p, false);
    assert_eq!((s.path(), s.page.line), ("src/last.py", 1));
    assert!(s.goto.is_none());
    let mut search = screen(&p, "");
    search.goto = Some("src/late.py:2".into());
    search.input(&p, KeyEvent::new(Char('p'), KeyModifiers::CONTROL));
    search.paste(&p, "late.py");
    assert!(search.edit.as_ref().unwrap().suggestions.is_empty());
    let file = p.put("src/late.py", "utf8", b"first\nsecond\n").unwrap();
    search.sync(&p);
    search.land(&p, true);
    assert_eq!(search.edit.as_ref().unwrap().suggestions, vec![file]);
    assert_eq!(search.path(), "src/last.py");
    key(&mut search, &p, Enter);
    assert_eq!((search.path(), search.page.line), ("src/late.py", 0));
    let mut missing = screen(&p, "");
    missing.goto = Some("absent".into());
    missing.land(&p, true);
    assert!(missing.error.unwrap().contains("no matching file"));
}

#[test]
fn launch_on_line_edit_unicode_and_drag_scrollbar() {
    let mut p = Pool::new().unwrap();
    let path = "src/世界.rs";
    let body = (1..=100)
        .map(|i| format!("// line {i}\n"))
        .collect::<String>();
    p.put(path, "rust", body.as_bytes()).unwrap();
    let mut s = screen(&p, "");
    s.goto = Some(format!("{path}:7"));
    s.land(&p, true);
    assert_eq!((s.path(), s.page.line), (path, 6));
    draw(&mut s, &p, 120, 33);
    pointer(
        &mut s,
        &p,
        input::Action::Scroll(Pane::Source, 0),
        MouseEventKind::Down(MouseButton::Left),
    );
    s.mouse(
        &p,
        MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 0,
            row: 32,
            modifiers: KeyModifiers::NONE,
        },
    );
    s.sync(&p);
    assert_eq!(s.page.line, 99);
    assert!(s.input(&p, KeyEvent::new(Char('g'), KeyModifiers::CONTROL)));
    s.paste(&p, "2\r\n");
    assert!(s.edit.is_some());
    key(&mut s, &p, Enter);
    assert_eq!(s.page.line, 1);
    key(&mut s, &p, Char('/'));
    s.paste(&p, "name=src/世文.rs\n");
    for k in [Left, Left, Left, Backspace, Char('界'), End, Enter] {
        key(&mut s, &p, k);
    }
    assert_eq!(s.page.card.id, p.head(path));
    assert!(s.input(&p, KeyEvent::new(Char('l'), KeyModifiers::CONTROL)));
    assert_eq!(s.edit.as_ref().unwrap().text, "name=src/世界.rs");
    key(&mut s, &p, Esc);
    s.paste(&p, "q");
    assert!(s.edit.is_none());
}

#[test]
fn maximize_one_pane_and_choose_a_history_scope_without_losing_the_cursor() {
    use input::Action;
    let mut p = Pool::new().unwrap();
    let (op, _) = build(&mut p, 2);
    let mut s = screen(&p, "");
    key(&mut s, &p, Char('z'));
    let one = text(&draw(&mut s, &p, 120, 30));
    assert!(one.contains("FILES") && !one.contains("FLOW"));
    assert!(
        one.contains("CONTENTS") && one.contains("1 entry") && one.contains("10 B"),
        "{one}"
    );
    assert_eq!(s.panels.len(), 1);
    let click = MouseEventKind::Down(MouseButton::Left);
    let file = p.head("main.c").unwrap();
    pointer(&mut s, &p, Action::Field(file, "length"), click);
    assert_eq!(s.page.card.id, Some(file));
    assert_eq!(s.page.focus, Pane::Fields);
    assert_eq!(
        detail::fields(&p, file)[s.page.card.field.unwrap()].value,
        "10"
    );
    key(&mut s, &p, Esc);
    draw(&mut s, &p, 120, 30);
    let select = Action::Select(Pane::Tree, s.tree.selected());
    pointer(&mut s, &p, select, click);
    pointer(&mut s, &p, select, click);
    assert_eq!(s.page.focus, Pane::Source);
    key(&mut s, &p, Esc);
    assert!(!s.maximized);
    key(&mut s, &p, Char('o'));
    draw(&mut s, &p, 120, 30);
    pointer(&mut s, &p, Action::Layer(history::Layer::Runs), click);
    assert_eq!(s.count(), 0);
    assert!(text(&draw(&mut s, &p, 120, 30)).contains("No matching events"));
    pointer(&mut s, &p, Action::Layer(history::Layer::Code), click);
    assert_eq!(s.page.card.id, Some(op));
    assert_eq!(s.path(), "main.c");
    key(&mut s, &p, Char('o'));
    assert_eq!(s.page.focus, Pane::Source);
}

#[test]
fn query_bound_applies_to_choices_and_a_new_row_cancels_a_double_click() {
    let mut p = Pool::new().unwrap();
    let (old, _) = build(&mut p, 2);
    let q = format!("op=mov at={}", p.len());
    let mut s = screen(&p, &q);
    let (new, _) = build(&mut p, 10);
    draw(&mut s, &p, 120, 28);
    s.preset(&p, "kind=instruction");
    s.sync(&p);
    assert_eq!(s.page.card.id, Some(old));
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(new));
    key(&mut s, &p, Char('t'));
    draw(&mut s, &p, 120, 28);
    let select = input::Action::Select(Pane::Tree, s.tree.selected());
    let click = MouseEventKind::Down(MouseButton::Left);
    pointer(&mut s, &p, select, click);
    build(&mut p, 11);
    draw(&mut s, &p, 120, 28);
    pointer(&mut s, &p, select, click);
    assert_eq!(s.page.focus, Pane::Tree);
}
