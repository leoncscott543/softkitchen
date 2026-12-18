use super::*;

#[test]
fn quick_open_follows_a_discovered_name_to_the_requested_line() {
    let mut p = Pool::new().unwrap();
    let a = p.put("a.py", "utf8", b"first").unwrap();
    let name = "other/last.py";
    let entry = p
        .add(Kind::Data, name, ENTRY, None, Evidence::Observed)
        .unwrap();
    p.add(
        Kind::Data,
        "other/last.py.txt",
        ENTRY,
        None,
        Evidence::Observed,
    )
    .unwrap();
    let cut = p.len();
    let mut s = screen(&p, "");
    assert!(s.input(&p, KeyEvent::new(Char('p'), KeyModifiers::CONTROL)));
    s.paste(&p, "other/last.py:2");
    assert_eq!(s.edit.as_ref().unwrap().suggestions[0], entry);
    key(&mut s, &p, Enter);
    assert_eq!(s.path(), name);
    assert!(text(&draw(&mut s, &p, 120, 28)).contains("Reading selected file"));
    assert_eq!(s.pending_entry(&p), Some(entry));
    assert!(s.document.is_none());
    let mut removed = screen(&p, "");
    assert!(removed.tree.reveal(name));
    removed.touched = true;
    removed.sync(&p);
    key(&mut removed, &p, Enter);
    assert!(detail::links(&p, entry, cut, 0, 1).is_empty());
    let new = p.put(name, "utf8", b"one\ntwo").unwrap();
    s.sync(&p);
    assert_eq!((s.page.focus, s.page.line), (Pane::Source, 1));
    assert_eq!(s.page.card.id, Some(new));
    assert_eq!(detail::links(&p, entry, p.len(), 0, 1)[0].target, new);
    let mut q = prompt::Prompt::start(name.into(), true, &p, p.len());
    assert_eq!(q.suggestions[0], new);
    assert!(!q.suggestions.contains(&entry));
    p.remove(name).unwrap();
    removed.sync(&p);
    assert!(removed.error.as_ref().unwrap().contains("disappeared"));
    q.refresh(&p, p.len());
    assert!(!q.suggestions.contains(&entry));
    s.sync(&p);
    assert!(!s.tree.reveal(name));
    assert!(s.tree.reveal("a.py"));
    assert_eq!(s.tree_id(), Some(a));
}

#[test]
fn queued_file_cannot_move_a_held_reader_or_interrupt_new_navigation() {
    let mut p = Pool::new().unwrap();
    let a = p.put("a", "utf8", b"first").unwrap();
    let entry = p
        .add(Kind::Data, "b", ENTRY, None, Evidence::Observed)
        .unwrap();
    let mut held = screen(&p, "");
    for k in [Down, Char(' '), Enter] {
        key(&mut held, &p, k);
    }
    assert!(held.error.as_ref().unwrap().contains("held"));
    let mut moved = screen(&p, "");
    for k in [Down, Enter, Up] {
        key(&mut moved, &p, k);
    }
    let file = p.put("b", "utf8", b"second").unwrap();
    for reader in [&mut held, &mut moved] {
        reader.sync(&p);
    }
    assert_eq!(moved.page.card.id, Some(a));
    assert_eq!(moved.page.focus, Pane::Tree);
    assert_eq!(held.page.card.id, Some(entry));
    assert_eq!(held.pending_entry(&p), Some(entry));
    assert!(detail::links(&p, entry, held.painted, 0, 1).is_empty());
    key(&mut held, &p, End);
    assert_eq!(held.page.card.id, Some(file));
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

#[test]
fn selecting_a_query_preview_keeps_the_displayed_occurrence() {
    let mut p = Pool::new().unwrap();
    let (old, _) = build(&mut p, 2);
    let mut s = screen(&p, "");
    key(&mut s, &p, Char('/'));
    s.paste(&p, "op=mov");
    let preview = text(&draw(&mut s, &p, 105, 26));
    assert!(preview.contains("Recent matches") && preview.contains("mov"));
    key(&mut s, &p, Down);
    let (new, _) = build(&mut p, 5);
    draw(&mut s, &p, 105, 26);
    assert_eq!(s.edit.as_ref().unwrap().suggestions, [old]);
    key(&mut s, &p, Enter);
    assert!(s.page.stream);
    assert_eq!(s.page.card.id, Some(old));
    key(&mut s, &p, End);
    assert_eq!(s.page.card.id, Some(new));
    key(&mut s, &p, Char('/'));
    s.paste(&p, "op=mov");
    draw(&mut s, &p, 105, 26);
    pointer(
        &mut s,
        &p,
        input::Action::Open(old),
        MouseEventKind::Down(MouseButton::Left),
    );
    assert_eq!(s.page.card.id, Some(old));
    key(&mut s, &p, Char('/'));
    s.paste(&p, &format!("#{}@1.3", new.number()));
    draw(&mut s, &p, 105, 26);
    pointer(
        &mut s,
        &p,
        input::Action::Open(new),
        MouseEventKind::Down(MouseButton::Left),
    );
    assert_eq!(
        (s.page.card.id, s.page.card.byte, s.page.card.bit),
        (Some(new), 1, 3)
    );
}

#[test]
fn totals_stay_fixed_and_field_search_uses_the_actual_query_language() {
    let mut p = Pool::new().unwrap();
    let id = p.put("a b", "utf8", b"x").unwrap();
    let mut s = screen(&p, "");
    draw(&mut s, &p, 120, 30);
    pointer(
        &mut s,
        &p,
        input::Action::Key(Char('u')),
        MouseEventKind::Down(MouseButton::Left),
    );
    let snapshot = s.usage.totals;
    p.put("a b", "utf8", b"y").unwrap();
    let frozen = text(&draw(&mut s, &p, 120, 30));
    assert!(
        frozen.contains("u64 LE") && frozen.contains("Totals at #") && frozen.contains("bit 0 = 1")
    );
    assert_eq!(s.usage.totals, snapshot);
    assert_eq!(s.painted, p.len());
    key(&mut s, &p, Esc);
    draw(&mut s, &p, 120, 30);
    assert_ne!(s.usage.totals, snapshot);
    key(&mut s, &p, Char('f'));
    let index = detail::fields(&p, id)
        .iter()
        .position(|x| x.key == "name")
        .unwrap();
    for _ in 0..index {
        key(&mut s, &p, Down);
    }
    key(&mut s, &p, Char('x'));
    assert_eq!(s.edit.as_ref().unwrap().text, "name=\"a b\"");
    assert_eq!(s.edit.as_ref().unwrap().suggestions.len(), 2);
    key(&mut s, &p, Enter);
    key(&mut s, &p, Down);
    assert_eq!(s.page.card.id, Some(id));
    let tricky = p.put("name\"kind=file", "utf8", b"a").unwrap();
    assert!(
        detail::fields(&p, tricky)
            .iter()
            .find(|x| x.key == "name")
            .unwrap()
            .filter()
            .is_none()
    );
}
