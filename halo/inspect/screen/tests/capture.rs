use super::*;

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
fn replay_walks_only_the_selected_runs_edges_and_returns_in_one_step() {
    use std::time::Duration;
    let mut p = Pool::new().unwrap();
    let file = p.put("main.py", "utf8", b"a\nb\n").unwrap();
    let a = p
        .span(file, 0..2, Kind::Line, "main.py:1", "source")
        .unwrap();
    let b = p
        .span(file, 2..4, Kind::Line, "main.py:2", "source")
        .unwrap();
    let run = |p: &mut Pool| {
        p.add(Kind::Operation, "session", "run", None, Evidence::Declared)
            .unwrap()
    };
    let first = run(&mut p);
    let other = run(&mut p);
    let emit = |p: &mut Pool, session, line, opcode| {
        let op = p
            .add(
                Kind::Operation,
                "event",
                "execution",
                Some(&[opcode, 0]),
                Evidence::Observed,
            )
            .unwrap();
        p.connect(
            op,
            Relation::Part,
            session,
            "opcode",
            Some(session),
            Evidence::Observed,
        )
        .unwrap();
        p.connect(
            op,
            Relation::Corresponds,
            line,
            "cpython",
            Some(session),
            Evidence::Derived,
        )
        .unwrap();
        op
    };
    let precedes = |p: &mut Pool, from, to, scope| {
        p.connect(
            from,
            Relation::Precedes,
            to,
            "trace-order",
            Some(scope),
            Evidence::Observed,
        )
        .unwrap()
    };
    let one = emit(&mut p, first, a, 1);
    let mut s = screen(&p, "");
    assert_eq!(s.page.card.id, Some(one));
    let alien = emit(&mut p, other, b, 2);
    let two = emit(&mut p, first, b, 3);
    precedes(&mut p, one, alien, other);
    precedes(&mut p, one, two, first);
    let three = emit(&mut p, first, a, 4);
    precedes(&mut p, two, three, first);
    key(&mut s, &p, Char('.'));
    assert_eq!(s.page.card.id, Some(one)); // the first paint preceded those claims
    assert!(s.error.is_some());
    key(&mut s, &p, End);
    key(&mut s, &p, Char('3'));
    key(&mut s, &p, Home);
    assert_eq!(s.page.card.id, Some(one));
    key(&mut s, &p, Char('.'));
    assert_eq!((s.page.line, s.page.card.id), (1, Some(two)));
    key(&mut s, &p, Char(','));
    assert_eq!((s.page.line, s.page.card.id), (0, Some(one)));
    key(&mut s, &p, Char('r'));
    let t = s.next_step.unwrap();
    assert!(!s.advance_playback(&p, t - Duration::from_millis(1)));
    assert!(s.advance_playback(&p, t));
    let output = text(&draw(&mut s, &p, 129, 30));
    assert!(output.contains("PLAY") && output.contains("2 steps/s"));
    assert_eq!((s.page.line, s.page.card.id), (1, Some(two)));
    let four = emit(&mut p, first, b, 5);
    precedes(&mut p, three, four, first);
    assert!(s.advance_playback(&p, t + Duration::from_secs(3)));
    s.sync(&p);
    assert_eq!(s.page.card.id, Some(three));
    assert!(s.advance_playback(&p, s.next_step.unwrap()));
    assert!(s.next_step.is_none());
    assert_eq!(s.page.card.id, Some(three));
    assert_eq!(s.trail.len(), 1);
    key(&mut s, &p, Esc);
    assert_eq!(s.page.card.id, Some(one));
    // The bar covers the selected run up to the held boundary, even when
    // another run has an opcode on this line and a later event has arrived.
    use input::Action::Seek;
    let bar = text(&draw(&mut s, &p, 125, 33));
    assert!(bar.contains("1 / 3") && bar.contains("● this line"));
    assert!(
        !s.hits
            .iter()
            .any(|&(_, a)| a == Seek(alien) || a == Seek(four))
    );
    pointer(
        &mut s,
        &p,
        Seek(three),
        MouseEventKind::Down(MouseButton::Left),
    );
    assert_eq!(s.page.card.id, Some(three));
    draw(&mut s, &p, 125, 33);
    pointer(
        &mut s,
        &p,
        Seek(two),
        MouseEventKind::Drag(MouseButton::Left),
    );
    assert_eq!(s.page.card.id, Some(two));
    draw(&mut s, &p, 125, 33);
    pointer(&mut s, &p, Seek(two), MouseEventKind::Up(MouseButton::Left));
    pointer(&mut s, &p, Seek(two), MouseEventKind::ScrollDown);
    assert_eq!(s.page.card.id, Some(three));
    key(&mut s, &p, F(7));
    assert_eq!(s.page.card.id, Some(one));
    key(&mut s, &p, F(8));
    assert_eq!(s.page.card.id, Some(three));
    key(&mut s, &p, Esc);
    assert_eq!(s.page.card.id, Some(one));
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(three));
    assert!(text(&draw(&mut s, &p, 80, 24)).contains("3 / 4"));
    key(&mut s, &p, Char('.'));
    assert_eq!(s.page.card.id, Some(four));
    key(&mut s, &p, Esc);
    // The return route is the second occurrence on line one, even though
    // the most recently displayed matches belonged to line two.
    assert_eq!((s.page.line, s.page.card.id), (0, Some(three)));
    key(&mut s, &p, Char('.'));
    assert_eq!(s.page.card.id, Some(four));
    key(&mut s, &p, Char('r'));
    key(&mut s, &p, Char('b'));
    assert!(s.next_step.is_none());
}

#[test]
fn returning_from_another_file_keeps_the_line_and_bit() {
    let mut p = Pool::new().unwrap();
    let file = p.put("main.c", "c", b"first\nsecond\nthird").unwrap();
    let other = p.put("other.c", "c", b"different").unwrap();
    let mut s = screen(&p, "");
    for k in [Char('2'), Down, Down, Char('b'), Right, Char('[')] {
        key(&mut s, &p, k);
    }
    let byte = s.page.card.byte;
    assert_eq!(
        (s.page.line, s.page.card.id, s.page.card.bit),
        (2, Some(file), 1)
    );
    s.submit(&p, format!("#{}", other.number())).unwrap();
    s.sync(&p);
    key(&mut s, &p, Char('g'));
    assert_eq!(s.page.exact, Some(other));
    key(&mut s, &p, Esc);
    key(&mut s, &p, Esc);
    assert_eq!((s.page.line, s.page.card.id), (2, Some(file)));
    assert_eq!((s.page.card.byte, s.page.card.bit), (byte, 1));
    s.submit(&p, "kind=file name=other.c".into()).unwrap();
    s.sync(&p);
    key(&mut s, &p, Char('g'));
    assert_eq!(s.page.exact, Some(other));
    key(&mut s, &p, Esc);
    key(&mut s, &p, Esc);
    assert_eq!((s.page.line, s.page.card.id), (2, Some(file)));
    assert_eq!((s.page.card.byte, s.page.card.bit), (byte, 1));
}

#[test]
fn a_moving_record_can_change_kind_while_fields_are_maximized() {
    let mut p = Pool::new().unwrap();
    let mut s = screen(&p, "kind=file");
    key(&mut s, &p, Char('f'));
    key(&mut s, &p, Char('z'));
    p.put("new.py", "utf8", b"x").unwrap();
    assert!(text(&draw(&mut s, &p, 74, 19)).contains("FIELDS"));
    assert_eq!(s.page.card.field, Some(0));
    key(&mut s, &p, Down);
    p.put("new.py", "utf8", b"longer").unwrap();
    assert!(text(&draw(&mut s, &p, 30, 14)).contains("FIELDS"));
    assert_eq!(s.page.card.field, Some(1));
    key(&mut s, &p, End);
    assert!(text(&draw(&mut s, &p, 74, 19)).contains("STREAM"));
}
