//! Puts the icon and the version details inside the .exe, without needing a
//! resource compiler.

use std::path::PathBuf;
use std::{env, fs};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const PRODUCT: &str = "Window Monitor Memory";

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
    out.extend(entry(RT_VERSION, 1, &version_info()));
    out
}

fn utf16(text: &str) -> Vec<u8> {
    let units = text.encode_utf16().chain(Some(0));
    units.flat_map(u16::to_le_bytes).collect()
}

fn pad(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

/// One node of the version tree. Text values are measured in characters, not bytes.
fn node(key: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let value_length = if text { value.len() / 2 } else { value.len() };
    let mut out = vec![0; 2];
    out.extend((value_length as u16).to_le_bytes());
    out.extend(u16::from(text).to_le_bytes());
    out.extend(utf16(key));
    pad(&mut out);
    out.extend(value);
    for child in children {
        pad(&mut out);
        out.extend(child);
    }
    let length = out.len() as u16;
    out[..2].copy_from_slice(&length.to_le_bytes());
    out
}

fn version_info() -> Vec<u8> {
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let part = |name: &str| -> u32 { env::var(name).unwrap().parse().unwrap() };
    let high = part("CARGO_PKG_VERSION_MAJOR") << 16 | part("CARGO_PKG_VERSION_MINOR");
    let low = part("CARGO_PKG_VERSION_PATCH") << 16;
    // VS_FIXEDFILEINFO: signature, layout, file and product version, no flags,
    // Windows program.
    let fixed: Vec<u8> = [
        0xFEEF_04BD,
        0x1_0000,
        high,
        low,
        high,
        low,
        0x3F,
        0,
        0x4_0004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let strings: Vec<_> = [
        ("FileDescription", PRODUCT),
        ("FileVersion", &version),
        ("LegalCopyright", "MIT License"),
        ("OriginalFilename", "window-monitor-memory.exe"),
        ("ProductName", PRODUCT),
        ("ProductVersion", &version),
    ]
    .iter()
    .map(|(key, value)| node(key, true, &utf16(value), &[]))
    .collect();
    // US English, Unicode.
    let table = node("040904B0", true, &[], &strings);
    let translation = node("Translation", false, &[0x09, 0x04, 0xB0, 0x04], &[]);
    let children = [
        node("StringFileInfo", true, &[], &[table]),
        node("VarFileInfo", true, &[], &[translation]),
    ];
    node("VS_VERSION_INFO", false, &fixed, &children)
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
