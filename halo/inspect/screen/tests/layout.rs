use super::*;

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
        Char('u'),
        Right,
        Down,
        Esc,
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
fn effects_do_not_alter_evidence_or_keep_idle_frames_running() {
    let mut p = Pool::new().unwrap();
    build(&mut p, 2);
    let mut s = screen(&p, "");
    s.motion.color = true;
    let before = text(&draw(&mut s, &p, 100, 24));
    key(&mut s, &p, Char('m'));
    key(&mut s, &p, Char('1'));
    assert!(s.motion.active());
    let animated = draw(&mut s, &p, 100, 24);
    assert_eq!(text(&animated), before);
    assert!(
        animated
            .content
            .iter()
            .filter(|c| c.symbol() != " ")
            .all(|c| c.fg != c.bg)
    );
    key(&mut s, &p, Char('f'));
    draw(&mut s, &p, 100, 24);
    assert!(s.motion.route_area.is_empty());
    draw(&mut s, &p, 25, 4);
    assert!(!s.motion.active());
    key(&mut s, &p, Char('m'));
    assert!(!s.motion.active());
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
    assert!(text(&draw(&mut s, &p, 120, 30)).contains("No reported executions"));
    pointer(&mut s, &p, Action::Layer(history::Layer::Code), click);
    assert_eq!(s.page.card.id, Some(op));
    assert_eq!(s.path(), "main.c");
    key(&mut s, &p, Char('o'));
    assert_eq!(s.page.focus, Pane::Source);
}

#[test]
fn mixed_input_resizes_and_new_records_respect_the_visible_cut() {
    let mut p = Pool::new().unwrap();
    p.put("a/空.txt", "utf8", b"\n\n").unwrap();
    p.put("b/bin", "bytes", &[0, 128, 255]).unwrap();
    let mut s = screen(&p, "");
    let keys = [
        Tab,
        BackTab,
        Enter,
        Enter,
        Esc,
        Esc,
        Up,
        Down,
        Left,
        Right,
        End,
        Home,
        PageUp,
        PageDown,
        Char('t'),
        Char('g'),
        Char('o'),
        Char('z'),
        Char('d'),
        Char('f'),
        Char('v'),
        Char('c'),
        Char('b'),
        Char('l'),
        Char('i'),
        Char('s'),
        Char('x'),
        Char(']'),
        Char('['),
        Char('p'),
        Char('*'),
        Char('_'),
        Char(' '),
        Char('/'),
        Char(':'),
        Char('u'),
        Char('1'),
        Char('4'),
    ];
    let mut seed = 210731u32;
    let mut next = |limit: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed as usize >> 8) % limit.max(1)
    };
    for i in 0..1024 {
        let (w, h) = ((26 + next(111)) as u16, (7 + next(27)) as u16);
        draw(&mut s, &p, w, h);
        if let Some(id) = s.page.card.id {
            assert!(id.number() <= s.painted, "at step {i}")
        }
        if i % 71 == 0 {
            build(&mut p, (i % 255) as u8);
        }
        if i % 127 == 0 {
            p.remove("temp").unwrap();
        } else if i % 47 == 0 {
            p.put("temp", "utf8", b"hi").unwrap();
        }
        if s.edit.is_some() && next(2) == 0 {
            s.paste(&p, "name=main.c");
        }
        if !s.hits.is_empty() && next(4) == 0 {
            let (rect, _) = s.hits[next(s.hits.len())];
            let event = MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: rect.x,
                row: rect.y,
                modifiers: KeyModifiers::NONE,
            };
            if !s.mouse(&p, event) {
                s = screen(&p, "");
            }
        } else {
            s.input(
                &p,
                KeyEvent::new(keys[next(keys.len())], KeyModifiers::NONE),
            );
        }
    }
}

#[test]
fn a_breadcrumb_opens_the_visible_parent_and_a_fresh_folder_explains_itself() {
    let mut p = Pool::new().unwrap();
    p.directory(".").unwrap();
    let mut s = screen(&p, "");
    let empty = text(&draw(&mut s, &p, 120, 24));
    assert!(
        empty.contains("Save a file here") && empty.contains("1 row ") && !empty.contains("1 rows")
    );
    p.put("src/nested/main.rs", "rust", b"fn main() {}")
        .unwrap();
    s.sync(&p);
    s.tree.reveal("src/nested/main.rs");
    draw(&mut s, &p, 120, 24);
    let part = input::Action::Select(Pane::Tree, 2);
    assert!(s.hits.iter().any(|(r, action)| *action == part && r.y == 1));
    pointer(&mut s, &p, part, MouseEventKind::Down(MouseButton::Left));
    assert_eq!(s.path(), "src/nested");
}
