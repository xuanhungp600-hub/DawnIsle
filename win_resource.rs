//! Minimal AMD64 COFF resource object for Windows x64.
//! The Rust distribution does not require a separately installed resource compiler.
fn le(out: &mut Vec<u8>, n: u32) {
    out.extend(n.to_le_bytes());
}
fn short(out: &mut Vec<u8>, n: u16) {
    out.extend(n.to_le_bytes());
}
fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}
fn utf(s: &str) -> Vec<u8> {
    s.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn block(name: &str, text: bool, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0, 0];
    short(&mut b, (value.len() / if text { 2 } else { 1 }) as u16);
    short(&mut b, text as u16);
    b.extend(utf(name));
    align(&mut b);
    b.extend(value);
    for child in children {
        align(&mut b);
        b.extend(child);
    }
    let n = b.len() as u16;
    b[..2].copy_from_slice(&n.to_le_bytes());
    b
}
fn version(edition: &str) -> Vec<u8> {
    let fields = [
        ("ProductName", "DawnIsle · 晨屿"),
        ("FileDescription", edition),
        ("OriginalFilename", "DawnIsle.exe"),
        ("FileVersion", env!("CARGO_PKG_VERSION")),
        ("ProductVersion", env!("CARGO_PKG_VERSION")),
    ]
    .map(|(k, v)| block(k, true, &utf(v), &[]));
    let strings = block(
        "StringFileInfo",
        true,
        &[],
        &[block("080404b0", true, &[], &fields)],
    );
    let trans = block("Translation", false, &[4, 8, 176, 4], &[]);
    let vars = block("VarFileInfo", true, &[], &[trans]);
    let major = env!("CARGO_PKG_VERSION_MAJOR").parse::<u16>().unwrap() as u32;
    let minor = env!("CARGO_PKG_VERSION_MINOR").parse::<u16>().unwrap() as u32;
    let patch = env!("CARGO_PKG_VERSION_PATCH").parse::<u16>().unwrap() as u32;
    let fixed: Vec<_> = [
        0xfeef04bdu32,
        0x10000,
        (major << 16) | minor,
        patch << 16,
        (major << 16) | minor,
        patch << 16,
        0x3f,
        0,
        0x40004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    block("VS_VERSION_INFO", false, &fixed, &[strings, vars])
}
pub fn object(ico: &[u8], edition: &str) -> Vec<u8> {
    let mut group = ico[..18].to_vec();
    short(&mut group, 1);
    // IMAGE_RESOURCE_DIRECTORY tree: type -> id 1 -> zh-CN -> data entry.
    let resources = [
        (3, &ico[22..]),
        (14, group.as_slice()),
        (16, &version(edition)[..]),
    ];
    let mut data = vec![0; 40 + 3 * 48 + 3 * 16];
    data[14] = 3;
    let mut relocations = Vec::new();
    for (i, (kind, bytes)) in resources.into_iter().enumerate() {
        let branch = 40 + i * 48;
        let entry = 184 + i * 16;
        let mut put =
            |at: usize, value: u32| data[at..at + 4].copy_from_slice(&value.to_le_bytes());
        put(16 + i * 8, kind);
        put(20 + i * 8, 0x80000000 | branch as u32);
        put(branch + 12, 1 << 16);
        put(branch + 16, 1);
        put(branch + 20, 0x80000000 | (branch + 24) as u32);
        put(branch + 36, 1 << 16);
        put(branch + 40, 0x804);
        put(branch + 44, entry as u32);
        put(entry + 4, bytes.len() as u32);
        let offset = data.len() as u32;
        data[entry..entry + 4].copy_from_slice(&offset.to_le_bytes());
        data.extend(bytes);
        align(&mut data);
        le(&mut relocations, entry as u32);
        le(&mut relocations, 0);
        short(&mut relocations, 3); // IMAGE_REL_AMD64_ADDR32NB
    }
    let mut out = Vec::new();
    short(&mut out, 0x8664);
    short(&mut out, 1);
    le(&mut out, 0);
    let reloc_start = 60 + data.len() as u32;
    le(&mut out, reloc_start + relocations.len() as u32);
    le(&mut out, 1);
    le(&mut out, 0);
    out.extend(b".rsrc\0\0\0");
    for n in [0, 0, data.len() as u32, 60, reloc_start, 0, 3, 0x40300040] {
        le(&mut out, n);
    }
    out.extend(data);
    out.extend(relocations);
    out.extend(b".rsrc\0\0\0");
    out.extend([0, 0, 0, 0, 1, 0, 0, 0, 3, 0]);
    le(&mut out, 4);
    out
}
