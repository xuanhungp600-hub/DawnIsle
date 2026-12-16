//! Generate the original sunrise icon and version resource at build time.
use std::{env, fs, path::PathBuf};
mod win_resource;
fn icon() -> Vec<u8> {
    let mut out = vec![0, 0, 1, 0, 1, 0, 64, 64, 0, 0, 1, 0, 32, 0];
    let size = 40 + 64 * 64 * 4 + 512u32;
    out.extend(size.to_le_bytes());
    out.extend(22u32.to_le_bytes());
    for v in [40u32, 64, 128, 0x00200001, 0, 0, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    for y in (0..64i32).rev() {
        for x in 0..64i32 {
            let edge = (x - 31).abs().saturating_sub(17).max(0).pow(2)
                + (y - 31).abs().saturating_sub(17).max(0).pow(2);
            let pixel = if edge > 200 {
                [0, 0, 0, 0]
            } else if (x - 32).pow(2) + (y - 28).pow(2) < 215 && y < 34 {
                [171, 228, 255, 255]
            } else if (37..41).contains(&y) && (9..55).contains(&x)
                || (45..48).contains(&y) && (18..46).contains(&x)
            {
                [235, 249, 235, 255]
            } else {
                [120 + y as u8 / 3, 65 + y as u8 * 2, 12, 255]
            };
            out.extend(pixel);
        }
    }
    out.extend([0; 512]);
    out
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=win_resource.rs");
    println!("cargo:rerun-if-changed=Cargo.toml");
    assert_eq!(env::var("CARGO_CFG_TARGET_ARCH").unwrap(), "x86_64");
    assert_eq!(env::var("CARGO_CFG_TARGET_OS").unwrap(), "windows");
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // The same AMD64 COFF resource object works with the Windows GNU and MSVC linkers.
    let file = dir.join("dawnisle.obj");
    let edition = if env::var_os("CARGO_FEATURE_LITE").is_some() {
        "DawnIsle Lite · 晨屿简洁版"
    } else {
        "DawnIsle Full · 晨屿完整版"
    };
    fs::write(&file, win_resource::object(&icon(), edition)).unwrap();
    println!("cargo:rustc-link-arg={}", file.display());
}
