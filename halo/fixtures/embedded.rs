//! The workstation runs Halo. The board receives only this no_std code.
#![no_std]

#[unsafe(no_mangle)]
pub extern "C" fn halo_example_add(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}
