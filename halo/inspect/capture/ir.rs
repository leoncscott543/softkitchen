//! Read a narrow subset of LLVM's textual metadata. Keep the actual IR as the
//! authority. A source location is a correspondence, never a claim of causality.
use super::{Capture, Evidence, Id, Kind, Relation, Result};
use std::{borrow::Cow, collections::HashMap};

fn attr<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let (_, mut fields) = line.split_once('(')?;
    // A filename can contain commas and text that looks like the next field.
    // LLVM writes embedded quotes as hex escapes.
    while let Some((key, rest)) = fields.split_once(": ") {
        let (value, tail) = if let Some(quoted) = rest.strip_prefix('"') {
            quoted.split_once('"')?
        } else {
            let end = rest.find([',', ')']).unwrap_or(rest.len());
            rest.split_at(end)
        };
        if key == name {
            return Some(value);
        }
        fields = tail.strip_prefix(", ")?;
    }
    None
}

fn unescape(text: &str) -> Option<Cow<'_, str>> {
    if !text.contains('\\') {
        return Some(Cow::Borrowed(text));
    }
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(c) = bytes.next() {
        if c != b'\\' {
            out.push(c);
            continue;
        }
        let high = bytes.next()?;
        if high == b'\\' {
            out.push(high);
        } else {
            let hex = |c: u8| char::from(c).to_digit(16);
            out.push((hex(high)? * 16 + hex(bytes.next()?)?) as u8);
        }
    }
    String::from_utf8(out).ok().map(Cow::Owned)
}

// Only a direct call instruction can supply this edge. A string literal,
// comment or a global passed to an indirect call cannot name its callee.
fn direct_call(line: &str) -> Option<Cow<'_, str>> {
    let line = line.trim_start();
    let op = if line.starts_with('%') {
        line.split_once(" = ")?.1
    } else {
        line
    };
    let call = ["call ", "tail call ", "musttail call ", "notail call "]
        .into_iter()
        .find_map(|prefix| op.strip_prefix(prefix))?;
    let (ty, target) = call.split_once(" @")?;
    if ty.contains(['"', ';']) || ty.split_whitespace().any(|word| word == "asm") {
        return None;
    }
    let mut depth = 0usize;
    for c in ty.bytes() {
        match c {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    let name = if let Some(quoted) = target.strip_prefix('"') {
        unescape(quoted.split_once("\"(")?.0)?
    } else {
        let (name, _) = target.split_once('(')?;
        if !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._$-".contains(&b))
        {
            return None;
        }
        Cow::Borrowed(name)
    };
    (!name.is_empty() && !name.starts_with("llvm.")).then_some(name)
}

fn reference(s: &str) -> Option<u32> {
    s.strip_prefix('!')?
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

fn location<'a>(meta: &HashMap<u32, &'a str>, mut key: u32) -> Option<(&'a str, usize)> {
    let loc = meta.get(&key)?;
    let line = attr(loc, "line")?.parse().ok()?;
    for _ in 0..16 {
        let info = meta.get(&key)?;
        if info.starts_with("!DIFile(") {
            let path = attr(info, "filename")?;
            let dir = attr(info, "directory")?;
            if dir != "." && !dir.is_empty() {
                return None;
            }
            return Some((path, line));
        }
        key = reference(attr(info, "file").or_else(|| attr(info, "scope"))?)?;
    }
    None
}

fn source_link(c: &Capture<'_>, ir: Id, id: Id, meta: &HashMap<u32, &str>, key: u32) -> Result<()> {
    let Some((path, number)) = location(meta, key) else {
        return Ok(());
    };
    let Some(path) = unescape(path) else {
        return Ok(());
    };
    #[cfg(windows)]
    let path = path.replace('\\', "/");
    // The exact staged member and this IR module are the two witnesses.
    let Some(src) = c.line(path.trim_start_matches("./"), number)? else {
        return Ok(());
    };
    c.feed.pool.write().unwrap().connect(
        id,
        Relation::Corresponds,
        src,
        "llvm-debug",
        Some(ir),
        Evidence::Derived,
    )?;
    Ok(())
}

pub(super) fn index(c: &Capture<'_>, ir: Id, bytes: &[u8]) -> Result<()> {
    let raw = std::str::from_utf8(bytes)?;
    let meta: HashMap<_, _> = raw
        .lines()
        .filter_map(|line| {
            let (id, value) = line.strip_prefix('!')?.split_once(" = ")?;
            Some((
                id.parse::<u32>().ok()?,
                value.trim_start_matches("distinct "),
            ))
        })
        .collect();
    let mut definitions = HashMap::new();
    let mut refs = Vec::new();
    let mut offset = 0;
    let mut count = 0;
    for line in raw.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let span = start..start + line.trim_end_matches(['\r', '\n']).len();
        if c.feed.stopping() {
            break;
        }
        if count == 50_000 {
            c.feed.gap("llvm", "row-limit")?;
            break;
        }
        if let Some((number, _)) = line.strip_prefix('!').and_then(|l| l.split_once(" = ")) {
            let Ok(key) = number.parse::<u32>() else {
                continue;
            };
            let info = meta[&key];
            let (kind, ty) = match info.split('(').next() {
                Some("!DIBasicType") => (Kind::Type, "basic"),
                Some("!DICompositeType") => (Kind::Type, "composite"),
                Some("!DIDerivedType") if attr(info, "tag") == Some("DW_TAG_member") => {
                    (Kind::Field, "member")
                }
                Some("!DIDerivedType") => (Kind::Type, "derived"),
                Some("!DIEnumerator") => (Kind::Field, "enumerator"),
                Some("!DIStringType") => (Kind::Type, "string"),
                Some("!DISubroutineType") => (Kind::Type, "signature"),
                Some("!DILocalVariable") => (Kind::Field, "local"),
                Some("!DIGlobalVariable") => (Kind::Field, "global"),
                Some("!DISubprogram") => (Kind::Symbol, "function"),
                _ => continue,
            };
            let name = attr(info, "name")
                .or_else(|| attr(info, "tag"))
                .unwrap_or(ty);
            let name = unescape(name).unwrap_or(Cow::Borrowed(name));
            let id = c
                .feed
                .pool
                .write()
                .unwrap()
                .span(ir, span, kind, &name, ty)?;
            source_link(c, ir, id, &meta, key)?;
            definitions.insert(key, id);
            for field in ["baseType", "type", "scope", "containingType"] {
                if let Some(target) = attr(info, field).and_then(reference) {
                    refs.push((id, target, field));
                }
            }
            for field in ["elements", "types"] {
                if let Some(tuple) = attr(info, field)
                    .and_then(reference)
                    .and_then(|k| meta.get(&k))
                {
                    for child in tuple
                        .trim_start_matches("!{")
                        .split(", ")
                        .filter_map(reference)
                    {
                        refs.push((id, child, "element"));
                    }
                }
            }
            count += 1;
        } else if let Some(name) = direct_call(line) {
            let id = c
                .feed
                .pool
                .write()
                .unwrap()
                .span(ir, span, Kind::Operation, &name, "call")?;
            if let Some(key) = line.rsplit_once("!dbg ").and_then(|(_, d)| reference(d)) {
                source_link(c, ir, id, &meta, key)?;
            }
            count += 1;
        }
    }
    for (id, target, role) in refs {
        if let Some(&other) = definitions.get(&target) {
            c.feed.pool.write().unwrap().connect(
                id,
                Relation::Corresponds,
                other,
                role,
                Some(ir),
                Evidence::Derived,
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_calls_require_an_instruction_and_a_named_target() {
        for text in [
            r#"@v = constant [16 x i8] c"call @fiction()\00""#,
            "; call void @example()",
            "call void %func(ptr @argument)",
            "call void @llvm.dbg.value(metadata i32 1)",
            r#"call void asm "call @fiction()", ""()"#,
        ] {
            assert_eq!(direct_call(text), None, "{text}");
        }
        assert_eq!(
            direct_call("  %1 = call i32 (ptr, ...) @printf(ptr @x)").as_deref(),
            Some("printf")
        );
        assert_eq!(
            direct_call(r#"  tail call void @"caf\C3\A9"()"#).as_deref(),
            Some("café")
        );
    }

    #[test]
    fn debug_file_and_field_names_preserve_the_whole_spelling() {
        let file = r#"!DIFile(filename: "./a, line: 9, caf\C3\A9.h", directory: ".")"#;
        assert_eq!(attr(file, "line"), None);
        assert_eq!(attr(file, "directory"), Some("."));
        assert_eq!(
            unescape(attr(file, "filename").unwrap()).as_deref(),
            Some("./a, line: 9, café.h")
        );
        assert!(unescape(r"x\00\XX").is_none());
    }
}
