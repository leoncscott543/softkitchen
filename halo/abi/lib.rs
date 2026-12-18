//! Read-only C access to an existing image. See halo.h for the lifetime contract.
#![deny(unsafe_op_in_unsafe_fn)]
use halo_core::{Frozen, Kind, Query};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    ptr, slice,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Span {
    data: *const u8,
    len: usize,
}

impl From<&[u8]> for Span {
    fn from(b: &[u8]) -> Self {
        Self {
            data: b.as_ptr(),
            len: b.len(),
        }
    }
}

#[repr(C)]
pub struct Row {
    epoch: u64,
    nanos: u64,
    id: u32,
    body: u32,
    offset: u32,
    len: u32,
    kind: Span,
    name: Span,
    ty: Span,
}

#[repr(C)]
pub struct Totals {
    rows: u64,
    bytes: u64,
    first_ns: u64,
    last_ns: u64,
}

// Only the opaque handle itself lives on the heap. All view lifetimes end
// before the caller releases its buffer. Rust never owns the input data.
pub struct View<'a>(Frozen<'a>);

/// # Safety
/// Input must describe a readable allocation kept immutable through close.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn halo_open<'a>(input: Span) -> *mut View<'a> {
    if input.data.is_null() || input.len > isize::MAX as usize {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        // SAFETY: bounded length, non-null byte pointer, caller-owned lifetime.
        let bytes = unsafe { slice::from_raw_parts(input.data, input.len) };
        Frozen::open(bytes)
            .ok()
            .map_or(ptr::null_mut(), |p| Box::into_raw(Box::new(View(p))))
    })
    .unwrap_or(ptr::null_mut())
}

/// # Safety
/// Close a handle returned by halo_open once, after its last operation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn halo_close(view: *mut View<'_>) {
    if !view.is_null() {
        // SAFETY: exclusive handback of the exact Box allocated in halo_open.
        drop(unsafe { Box::from_raw(view) });
    }
}

// Only write the caller's output after every check succeeds.
unsafe fn read<T>(
    view: *const View<'_>,
    out: *mut T,
    f: impl FnOnce(&Frozen<'_>) -> Option<T>,
) -> i32 {
    if view.is_null() || out.is_null() {
        return 0;
    }
    // SAFETY: all exported readers require a live, immutable handle.
    let p = unsafe { &(*view).0 };
    let Ok(Some(v)) = catch_unwind(AssertUnwindSafe(|| f(p))) else {
        return 0;
    };
    // SAFETY: out is a separate, valid, aligned C object per caller contract.
    unsafe {
        out.write(v);
    }
    1
}

/// # Safety
/// Requires a live view and a disjoint writable output. Spans are borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn halo_row(view: *const View<'_>, n: u32, out: *mut Row) -> i32 {
    // SAFETY: the exported contract is the contract of read.
    unsafe {
        read(view, out, |p| {
            let r = p.get(p.id(n)?)?;
            let (body, offset, len) = r.range.map_or((0, 0, 0), |v| (v.body, v.offset, v.len));
            Some(Row {
                epoch: p.epoch(),
                nanos: r.nanos,
                id: n,
                body,
                offset,
                len,
                kind: r.kind.as_str().as_bytes().into(),
                name: r.name.as_bytes().into(),
                ty: r.ty.as_bytes().into(),
            })
        })
    }
}

/// # Safety
/// Requires a live view and a disjoint writable output. The chunk is borrowed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn halo_chunk(
    view: *const View<'_>,
    n: u32,
    offset: u32,
    out: *mut Span,
) -> i32 {
    // SAFETY: the exported contract is the contract of read.
    unsafe {
        read(view, out, |p| {
            Some(p.bytes(p.id(n)?)?.chunk_at(offset as usize)?.into())
        })
    }
}

/// # Safety
/// The kind bytes must be readable for the duration of the call. Requires
/// a live view and a disjoint writable output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn halo_measure(view: *const View<'_>, kind: Span, out: *mut Totals) -> i32 {
    let kind = if kind.len == 0 {
        None
    } else {
        if kind.data.is_null() || kind.len > isize::MAX as usize {
            return 0;
        }
        // SAFETY: provided by the caller for this call, non-null, bounded.
        let text = unsafe { slice::from_raw_parts(kind.data, kind.len) };
        let Some(&kind) = Kind::ALL.iter().find(|v| v.as_str().as_bytes() == text) else {
            return 0;
        };
        Some(kind)
    };
    // SAFETY: the exported contract is the contract of read.
    unsafe {
        read(view, out, |p| {
            let a = p.aggregate(&Query {
                kind,
                ..Query::default()
            });
            Some(Totals {
                rows: a.rows as u64,
                bytes: a.bytes,
                first_ns: a.first_nanos.unwrap_or(0),
                last_ns: a.last_nanos.unwrap_or(0),
            })
        })
    }
}
