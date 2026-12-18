use std::{env, fs, path::PathBuf};

// Numeric Win32 RESOURCEHEADER, DWORD-aligned, including the leading null entry.
fn resource(out: &mut Vec<u8>, kind: u32, id: u32, bytes: &[u8]) {
    let ordinal = |n: u32| n << 16 | 0xffff;
    for field in [bytes.len() as u32, 32, ordinal(kind), ordinal(id)] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&[0; 16]); // No version, language, flags or characteristics.
    out.extend_from_slice(bytes);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    println!("cargo::rerun-if-changed=halo/icon.ico");
    if !env::var("TARGET").unwrap().ends_with("-windows-msvc") {
        return;
    }
    // Turn the ICO into a .res without requiring a resource compiler on the host.
    let ico = fs::read("halo/icon.ico").unwrap();
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut group = ico[..6].to_vec();
    let mut out = Vec::new();
    resource(&mut out, 0, 0, &[]);
    for (id, entry) in (1u16..).zip(ico[6..6 + count * 16].chunks_exact(16)) {
        let size = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        resource(&mut out, 3, id.into(), &ico[start..start + size]); // RT_ICON
        // RT_GROUP_ICON references each image by resource ID in place of its offset.
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    resource(&mut out, 14, 1, &group);
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("halo.res");
    fs::write(&path, out).unwrap();
    println!("cargo::rustc-link-arg-bin=halo={}", path.display());
}
