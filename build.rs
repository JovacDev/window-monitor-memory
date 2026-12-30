//! Puts `assets/app.ico` inside the .exe, without needing a resource compiler.

use std::path::PathBuf;
use std::{env, fs};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn entry(kind: u16, id: u16, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    // 0xFFFF marks a number where a name could go.
    for value in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
    out
}

/// A .res file: the images, then a directory that refers to them by number.
fn resources(ico: &[u8]) -> Vec<u8> {
    let mut out = entry(0, 0, &[]);
    let count = u16::from_le_bytes([ico[4], ico[5]]);
    let mut group = ico[..6].to_vec();
    for (id, image) in (1..=count).zip(ico[6..].as_chunks::<16>().0) {
        let number = |at: usize| u32::from_le_bytes(image[at..at + 4].try_into().unwrap()) as usize;
        let (size, offset) = (number(8), number(12));
        out.extend(entry(RT_ICON, id, &ico[offset..offset + size]));
        group.extend(&image[..12]);
        group.extend(id.to_le_bytes());
    }
    out.extend(entry(RT_GROUP_ICON, 1, &group));
    out
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app.ico");
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let file = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    fs::write(&file, resources(&fs::read("assets/app.ico").unwrap())).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
