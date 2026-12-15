//! `mod sixm tex`: read-only looks at the title's textures and the camera
//! of the frame being drawn, for finding out whether a world texture (a
//! billboard's) can be told apart and swapped. Nothing is written and no
//! title code is run: every read goes through `ReadProcessMemory`, which
//! fails on a bad address instead of faulting.
//!
//! The offsets are one build's (`larp_game::mips` and
//! `larp_game::hooks::Viewports` for BLAKE3 b99f876b..., checked against
//! them in the tests), used only once [`pool::title`] found that build.

use crate::pool;

/// `g_frame_viewports_q`: records of `RECORD` bytes; the two dwords that
/// pick the record in use (other threads, the threads that draw); in a
/// record the camera matrix (16 floats: right, up, back, position) and
/// near, far, vertical field of view in degrees, aspect.
const VIEWPORTS: usize = 0xA94_BBB0;
const RECORD: usize = 0x730;
const INDEX: [usize; 2] = [0xA21_0D10, 0xA21_0D14];
const CAMERA: usize = 0xC0;
const PERSPECTIVE: usize = 0x6D0;

/// The one streamed texture the title's CPU reads back: the done flag
/// (byte), the dictionary (u32), the texture and the readback item
/// (pointers), and the name hash it is found by.
const READBACK_DONE: usize = 0x8D4_2B44;
const READBACK_DICT: usize = 0x8D4_2B40;
const READBACK_TEXTURE: usize = 0x8D4_2B48;
const READBACK_ITEM: usize = 0x8D4_2B50;
const READBACK_HASH: u64 = 0xC4A9_C59F_29BB_24DD;
/// `qword_14999E9E0`: the view of the stand-in for a missing texture.
const DEFAULT_VIEW: usize = 0x999_E9E0;
/// `g_tex_mip_files`: pointers to the registered mip files' 56-byte
/// records (+0 the file's texinfos, 8 bytes each; +36 its path's hash),
/// indexed by a texinfo's byte +4.
const FILES: usize = 0x929_CF20;
/// `g_tex_mip_slots`: a pointer to the 16-byte mip slots, named by the u16
/// at texinfo+6.
const SLOTS: usize = 0x9C3_E108;
/// The loaded texture's vtable: a pointer to it starts a texture object.
const LOADED_VTABLE: usize = 0x61E_0370;

const MOST: usize = 512;

pub(crate) const USAGE: &str = "tex cam | tex known | tex default | tex files [from] [count] | tex slots [from] [count] | tex mem <addr|title+rva> [bytes] (read-only)";

fn read(at: usize, len: usize) -> Option<Vec<u8>> {
    let mut v = vec![0; len];
    pool::copy(at, &mut v).then_some(v)
}

fn u32_at(at: usize) -> Option<u32> {
    read(at, 4).map(|b| u32::from_le_bytes(b[..4].try_into().unwrap()))
}
fn u64_at(at: usize) -> Option<u64> {
    read(at, 8).map(|b| u64::from_le_bytes(b[..8].try_into().unwrap()))
}

fn floats(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// 16 bytes a line: the address, the bytes, and where a qword there is an
/// address in the title's image, `title+rva`.
fn dump(at: usize, bytes: &[u8], title: usize) -> String {
    let mut out = String::new();
    for (i, row) in bytes.chunks(16).enumerate() {
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        out.push_str(&format!("{:x}: {}", at + i * 16, hex.join(" ")));
        let marks: Vec<String> = row
            .chunks_exact(8)
            .map(|q| u64::from_le_bytes(q.try_into().unwrap()) as usize)
            .filter(|&q| q >= title && q < title + 0x1000_0000)
            .map(|q| format!("title+{:x}", q - title))
            .collect();
        if !marks.is_empty() {
            out.push_str(&format!("  [{}]", marks.join(", ")));
        }
        out.push('\n');
    }
    out
}

fn number(text: &str) -> Option<usize> {
    let t = text.trim_start_matches("0x");
    usize::from_str_radix(t, 16).ok()
}

/// `title+rva` or an address, both hex.
fn address(text: &str, title: usize) -> Option<usize> {
    match text.strip_prefix("title+") {
        Some(rva) => number(rva).map(|r| title + r),
        None => number(text),
    }
}

fn cam(title: usize) -> Result<String, String> {
    let mut out = String::new();
    for (who, at) in ["update", "draw"].iter().zip(INDEX) {
        let i = u32_at(title + at).ok_or("the record index can't be read")? as usize;
        if i > 64 {
            out.push_str(&format!("{who}: record {i}? (out of range)\n"));
            continue;
        }
        let record = title + VIEWPORTS + i * RECORD;
        let m = floats(&read(record + CAMERA, 64).ok_or("the camera can't be read")?);
        let p = floats(&read(record + PERSPECTIVE, 16).ok_or("the perspective can't be read")?);
        out.push_str(&format!(
            "{who}: record {i} pos ({:.2}, {:.2}, {:.2}) back ({:.3}, {:.3}, {:.3}) near {:.3} far {:.1} fov {:.2} aspect {:.3}\n",
            m[12], m[13], m[14], m[8], m[9], m[10], p[0], p[1], p[2], p[3]));
    }
    Ok(out)
}

fn known(title: usize) -> Result<String, String> {
    let done = read(title + READBACK_DONE, 1).ok_or("unreadable")?[0];
    let dict = u32_at(title + READBACK_DICT).ok_or("unreadable")?;
    let texture = u64_at(title + READBACK_TEXTURE).ok_or("unreadable")? as usize;
    let item = u64_at(title + READBACK_ITEM).ok_or("unreadable")?;
    let mut out = format!(
        "readback texture {READBACK_HASH:#018x}: done {done} dictionary {dict:#x} texture {texture:#x} item {item:#x}\n"
    );
    if texture != 0 {
        let vt = u64_at(texture).unwrap_or(0) as usize;
        out.push_str(&format!(
            "texture vtable title+{:x} (loaded texture: title+{LOADED_VTABLE:x})\n",
            vt.wrapping_sub(title)
        ));
        if let Some(b) = read(texture, 0x80) {
            out.push_str(&dump(texture, &b, title));
        }
    }
    Ok(out)
}

fn default_view(title: usize) -> Result<String, String> {
    let view = u64_at(title + DEFAULT_VIEW).ok_or("unreadable")? as usize;
    let mut out = format!("default view {view:#x}\n");
    if view != 0
        && let Some(b) = read(view, 0x40)
    {
        out.push_str(&dump(view, &b, title));
    }
    Ok(out)
}

fn files(title: usize, from: usize, count: usize) -> Result<String, String> {
    let mut out = String::new();
    for i in from..from + count.min(64) {
        let record = u64_at(title + FILES + i * 8).ok_or("unreadable")? as usize;
        if record == 0 {
            out.push_str(&format!("file {i}: none\n"));
            continue;
        }
        let Some(b) = read(record, 56) else {
            out.push_str(&format!("file {i}: {record:#x} unreadable\n"));
            continue;
        };
        let infos = u64::from_le_bytes(b[0..8].try_into().unwrap()) as usize;
        let path = u32::from_le_bytes(b[36..40].try_into().unwrap());
        let first = if infos != 0 {
            u64_at(infos).unwrap_or(0)
        } else {
            0
        };
        out.push_str(&format!(
            "file {i}: {record:#x} path hash {path:#010x} texinfos {infos:#x} first {first:#x}\n"
        ));
        out.push_str(&dump(record, &b, title));
    }
    Ok(out)
}

fn slots(title: usize, from: usize, count: usize) -> Result<String, String> {
    let base = u64_at(title + SLOTS).ok_or("unreadable")? as usize;
    if base == 0 {
        return Err("no mip slots yet".into());
    }
    let b = read(base + from * 16, count.min(32) * 16).ok_or("the slots can't be read")?;
    Ok(format!(
        "mip slots at {base:#x}\n{}",
        dump(base + from * 16, &b, title)
    ))
}

pub(crate) fn command<'a>(mut w: impl Iterator<Item = &'a str>) -> Result<String, String> {
    let what = w.next();
    let title = pool::title().ok_or("not the build these addresses are for")?;
    let first = w.next();
    let second = w.next().and_then(|t| t.parse::<usize>().ok());
    match what {
        Some("cam") => cam(title),
        Some("known") => known(title),
        Some("default") => default_view(title),
        Some("files") => files(
            title,
            first.and_then(|t| t.parse().ok()).unwrap_or(0),
            second.unwrap_or(8),
        ),
        Some("slots") => slots(
            title,
            first.and_then(|t| t.parse().ok()).unwrap_or(0),
            second.unwrap_or(8),
        ),
        Some("mem") => {
            let at = first.and_then(|t| address(t, title)).ok_or(USAGE)?;
            let len = second.unwrap_or(64).clamp(1, MOST);
            let b = read(at, len).ok_or_else(|| format!("{at:#x}: {len} bytes can't be read"))?;
            Ok(dump(at, &b, title))
        }
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_are_larp_games() {
        let h = larp_game::hooks::hooks(BUILD)
            .and_then(|h| h.viewports)
            .unwrap();
        assert_eq!(
            (h.table, h.record, h.index, h.camera, h.perspective),
            (VIEWPORTS, RECORD, INDEX, CAMERA, PERSPECTIVE)
        );
        let g = larp_game::mips::mips(BUILD).unwrap().globals;
        assert_eq!(
            (
                g.readback_done,
                g.readback_dict,
                g.readback_texture,
                g.readback_item,
                g.readback_hash
            ),
            (
                READBACK_DONE,
                READBACK_DICT,
                READBACK_TEXTURE,
                READBACK_ITEM,
                READBACK_HASH
            )
        );
        assert_eq!(
            (g.default_view, g.files, g.slots, g.loaded_vtable),
            (DEFAULT_VIEW, FILES, SLOTS, LOADED_VTABLE)
        );
    }

    const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

    #[test]
    fn hex_and_title_addresses() {
        assert_eq!(address("title+10", 0x1000), Some(0x1010));
        assert_eq!(address("0x20", 0x1000), Some(0x20));
        assert_eq!(address("title+zz", 0x1000), None);
    }

    #[test]
    fn a_dump_marks_title_addresses() {
        let title = 0x1_4000_0000usize;
        let mut b = (title + 0x61E_0370).to_le_bytes().to_vec();
        b.extend_from_slice(&[0; 8]);
        let d = dump(0x10, &b, title);
        assert!(d.starts_with("10: 70 03 "));
        assert!(d.contains("[title+61e0370]"));
    }
}
