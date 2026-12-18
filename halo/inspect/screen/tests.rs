use super::*;
use halo_core::{Evidence, Relation};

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

fn key(screen: &mut Screen, p: &Pool, code: KeyCode) {
    assert!(screen.input(p, KeyEvent::new(code, KeyModifiers::NONE), 26));
}

#[test]
fn hold_pin_follow_back_and_compare() {
    let feed = Feed::new().unwrap();
    let mut p = feed.pool.write().unwrap();
    let (old, line) = build(&mut p, 2);
    let mut s = Screen::default();
    s.submit(&p, "op=mov".into()).unwrap();
    for k in [KeyCode::Char('p'), KeyCode::Enter, KeyCode::Right] {
        key(&mut s, &p, k);
    }
    let before = s.frame(&feed, &p, 113, 26);
    assert!(before.join("\n").contains("> +000001   02"));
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
    let held = s.frame(&feed, &p, 113, 26);
    assert_eq!(held[1..], before[1..]);
    assert!(held[0].contains("HOLD"));
    key(&mut s, &p, KeyCode::Enter);
    assert_eq!(s.trail.last().unwrap().id, line);
    key(&mut s, &p, KeyCode::Esc);
    assert_eq!(s.trail.last().unwrap().byte, 1);
    key(&mut s, &p, KeyCode::Char(' '));
    let active = s.frame(&feed, &p, 113, 26).join("\n");
    assert!(active.contains("return 10;"));
    assert!(active.contains("BYTE 1   02 -> 0A    XOR 00001000   bit 3"));
    let (space, pc) = p.location(now).unwrap();
    let address = format!("#{}+{:x}", space.number(), pc + 3);
    s.submit(&p, format!("op=mov at={cut}")).unwrap();
    assert!(s.submit(&p, address.clone()).is_err());
    assert!(!s.frame(&feed, &p, 113, 26).join("\n").contains("later"));
    s.submit(&p, "op=mov".into()).unwrap();
    s.submit(&p, address).unwrap();
    assert_eq!(s.trail.last().unwrap().id, now);
}

#[test]
fn every_view_fits_without_emitting_project_controls() {
    let feed = Feed::new().unwrap();
    let mut p = feed.pool.write().unwrap();
    p.put("abc\x1b[2J漢字", "raw", b"a\n\x1b]0;hidden\x07")
        .unwrap();
    let mut s = Screen::default();
    for keycode in [
        KeyCode::Home,
        KeyCode::Enter,
        KeyCode::Char('?'),
        KeyCode::Esc,
        KeyCode::Char('/'),
    ] {
        key(&mut s, &p, keycode);
        for (w, h) in [
            (0, 0),
            (1, 8),
            (26, 7),
            (28, 7),
            (47, 9),
            (64, 14),
            (80, 24),
            (95, 19),
            (96, 19),
            (113, 26),
            (180, 70),
        ] {
            let lines = s.frame(&feed, &p, w, h);
            assert!(lines.len() <= h.max(1));
            for (i, text) in lines.iter().enumerate() {
                assert!(cells(text) < w.max(1));
                assert!(text.chars().all(|c| !c.is_control()));
                pane::paint(&mut Vec::new(), i, text, w.saturating_sub(1), h).unwrap();
            }
        }
    }
}

#[test]
#[ignore = "CPU measurement. Run in release mode with --nocapture"]
fn frame_budget() {
    use std::{hint::black_box, time::Instant};
    let feed = Feed::new().unwrap();
    let mut p = feed.pool.write().unwrap();
    for x in 0..128 {
        build(&mut p, x);
    }
    let mut s = Screen::default();
    s.submit(&p, "op=mov".into()).unwrap();
    let mut bytes = Vec::with_capacity(8192);
    let mut samples = Vec::with_capacity(2000);
    for i in 0..2100 {
        s.position = i % 16;
        let t = Instant::now();
        let lines = s.frame(&feed, &p, 113, 26);
        bytes.clear();
        for (row, line) in lines.iter().enumerate() {
            pane::paint(&mut bytes, row, line, 112, 26).unwrap();
        }
        black_box(&bytes);
        if i >= 100 {
            samples.push(t.elapsed().as_nanos());
        }
    }
    samples.sort_unstable();
    println!(
        "113x26 layout + full color frame into memory, n=2000, p50 {} ns, p99 {} ns",
        samples[1000], samples[1980]
    );
}

#[test]
fn unicode_inside_the_left_pane_keeps_the_separator_in_place() {
    let feed = Feed::new().unwrap();
    let mut p = feed.pool.write().unwrap();
    p.put("図面 | 部品.c", "c", "// café 你好\n".as_bytes())
        .unwrap();
    let mut s = Screen::default();
    let lines = s.frame(&feed, &p, 113, 26);
    let narrow = s.frame(&feed, &p, 80, 24);
    assert!(narrow[0].contains("KiB"), "{}", narrow[0]);
    assert!(narrow[23].contains("q quit"));
    assert!(lines[5].contains("図面 | 部品.c"));
    let (left, _) = lines[5].rsplit_once(" |  ").unwrap();
    assert_eq!(cells(left), 56);
    assert_eq!(view::clean("\u{202e}\x1b[2J"), "\\u{202e}\\u{1b}[2J");
    let mut out = Vec::new();
    pane::paint(&mut out, 5, &lines[5], 112, 26).unwrap();
    assert!(String::from_utf8(out).unwrap().contains("図面 | 部品.c"));
    s.edit = Some("🤞製造ab".repeat(70));
    let small = s.frame(&feed, &p, 31, 9);
    assert!(small.last().unwrap().ends_with("ab_"));
    for n in 0..34 {
        let text = fit("🌍 部品 блин e\u{301} éé 中文".into(), n);
        assert!(cells(&text) <= n);
    }
}
