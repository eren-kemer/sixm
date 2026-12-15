//! `mod sixm tex`: read-only looks at the title's textures and the camera
//! of the frame being drawn, for finding out whether a world texture (a
//! billboard's) can be told apart and swapped. Nothing is written and no
//! title code is run: every read goes through `ReadProcessMemory`, which
//! fails on a bad address instead of faulting.
//!
//! The offsets are one build's (`larp_game::mips` and
//! `larp_game::hooks::Viewports` for BLAKE3 b99f876b..., checked against
//! them in the tests), used only once [`pool::title`] found that build.

use std::collections::{HashMap, HashSet, VecDeque};

use larp_mod_api::Mod;

use crate::{game, pool, world};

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
/// Texture objects start with one of these vtables (the second is the
/// loaded texture's); a texture's own view, at texture+0x50, with the third.
const TEXTURE_VTABLES: [usize; 2] = [0x61E_CDB0, LOADED_VTABLE];
const VIEW_VTABLE: usize = 0x61E_CDA0;
/// A texinfo's file index is a byte.
const MOST_FILES: usize = 256;
const MOST_HASHES: usize = 4_000_000;
const MOST_NODES: usize = 6000;
const MOST_LINES: usize = 80;

pub(crate) const USAGE: &str = "tex cam | tex known | tex default | tex files [from] [count] | tex slots [from] [count] | tex mem <addr|title+rva> [bytes] | tex find <hash> | tex count | tex walk <veh|me|addr> [depth 1-4] [bytes] (all read-only)";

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

/// Where each registered texture name hash is: file, index, group (the
/// texinfo's low dword, likely its dictionary).
struct Names {
    at: HashMap<u64, (usize, usize, u32)>,
    files: usize,
}

fn names(title: usize) -> Names {
    let mut at = HashMap::new();
    let mut files = 0;
    for f in 0..MOST_FILES {
        let Some(record) = u64_at(title + FILES + f * 8)
            .map(|r| r as usize)
            .filter(|&r| r != 0)
        else {
            continue;
        };
        let Some(b) = read(record, 56) else { continue };
        let q = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) as usize;
        let (infos, hashes) = (q(0), q(0x10));
        let count = u32::from_le_bytes(b[0x20..0x24].try_into().unwrap()) as usize;
        if count == 0 || count > 200_000 || at.len() + count > MOST_HASHES {
            continue;
        }
        let (Some(h), Some(i)) = (read(hashes, count * 8), read(infos, count * 8)) else {
            continue;
        };
        files += 1;
        for k in 0..count {
            let hash = u64::from_le_bytes(h[k * 8..k * 8 + 8].try_into().unwrap());
            let group = u32::from_le_bytes(i[k * 8..k * 8 + 4].try_into().unwrap());
            at.entry(hash).or_insert((f, k, group));
        }
    }
    Names { at, files }
}

fn heap(p: usize, title: usize) -> bool {
    p > 0x1_0000 && p < 0x7FFF_FFFF_0000 && p % 8 == 0 && !(p >= title && p < title + 0x1000_0000)
}

/// What a texture object says about itself (layout read from the probe's
/// first run: +8 bytes, +0x10 flags, +0x38 width, height, depth, +0x3E
/// levels?, +0x3F format?).
fn texture_line(t: usize, title: usize) -> String {
    let Some(b) = read(t, 0x50) else {
        return format!("{t:#x} unreadable");
    };
    let u16_ = |o: usize| u16::from_le_bytes(b[o..o + 2].try_into().unwrap());
    let vt = (u64::from_le_bytes(b[0..8].try_into().unwrap()) as usize).wrapping_sub(title);
    format!(
        "{t:#x} vt title+{vt:x} bytes {} flags {:#x} w {} h {} d {} lv {} fmt {:#x}",
        u32::from_le_bytes(b[8..12].try_into().unwrap()),
        u16_(0x10),
        u16_(0x38),
        u16_(0x3A),
        u16_(0x3C),
        b[0x3E],
        b[0x3F]
    )
}

fn find(title: usize, text: &str) -> Result<String, String> {
    let hash = u64::from_str_radix(text.trim_start_matches("0x"), 16).map_err(|_| USAGE)?;
    let n = names(title);
    Ok(match n.at.get(&hash) {
        Some((f, k, g)) => format!(
            "{hash:#018x}: file {f} index {k} group {g:#x} ({} names in {} files)",
            n.at.len(),
            n.files
        ),
        None => format!(
            "{hash:#018x}: not a registered texture name ({} names in {} files)",
            n.at.len(),
            n.files
        ),
    })
}

/// Pointers followed from `start` up to `depth`, `span` bytes of each
/// object: texture objects found on the way and registered name hashes
/// seen, with the path to each.
fn walk(title: usize, start: usize, depth: usize, span: usize) -> String {
    let n = names(title);
    let textures: Vec<usize> = TEXTURE_VTABLES.iter().map(|v| title + v).collect();
    let mut lines = vec![format!(
        "walk {start:#x} depth {depth} span {span:#x} ({} names known)",
        n.at.len()
    )];
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([(start, 0usize, String::from("@"))]);
    let (mut nodes, mut found) = (0, 0);
    while let Some((at, d, path)) = queue.pop_front() {
        if nodes >= MOST_NODES || !seen.insert(at) {
            continue;
        }
        let Some(b) = read(at, span) else { continue };
        nodes += 1;
        for o in (0..span).step_by(8) {
            let q = u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            let here = format!("{path}+{o:x}");
            if let Some((f, k, g)) = n.at.get(&q) {
                found += 1;
                if lines.len() < MOST_LINES {
                    lines.push(format!(
                        "NAME {q:#018x} at {here} (file {f} index {k} group {g:#x})"
                    ));
                }
            }
            let p = q as usize;
            if !heap(p, title) {
                continue;
            }
            let Some(vt) = u64_at(p).map(|v| v as usize) else {
                continue;
            };
            if textures.contains(&vt) {
                found += 1;
                if seen.insert(p) && lines.len() < MOST_LINES {
                    lines.push(format!("TEXTURE at {here} -> {}", texture_line(p, title)));
                }
            } else if vt == title + VIEW_VTABLE {
                let t = u64_at(p + 8).unwrap_or(0) as usize;
                found += 1;
                if seen.insert(p) && lines.len() < MOST_LINES {
                    lines.push(format!(
                        "VIEW at {here} -> {p:#x} of {}",
                        texture_line(t, title)
                    ));
                }
            } else if d < depth {
                queue.push_back((p, d + 1, here));
            }
        }
    }
    lines.push(format!(
        "{nodes} objects read, {found} finds{}",
        if lines.len() >= MOST_LINES {
            " (list cut)"
        } else {
            ""
        }
    ));
    lines.join("\n")
}

fn start_of(m: &Mod, what: &str, title: usize) -> Result<usize, String> {
    match what {
        "me" => {
            let me = game::player_ped(m).ok_or("no player")?;
            pool::item_address(false, me).ok_or_else(|| "the player isn't in the ped pool".into())
        }
        "veh" => {
            let me = game::player_ped(m).ok_or("no player")?;
            let car = world::vehicle_of(m, me)
                .or_else(|| {
                    game::coords(m, me).and_then(|at| world::closest_vehicle(m, at, 15.0, 0))
                })
                .ok_or("no car within 15 m")?;
            pool::item_address(true, car).ok_or_else(|| "that car isn't in the vehicle pool".into())
        }
        other => address(other, title).ok_or_else(|| USAGE.into()),
    }
}

pub(crate) fn command<'a>(m: &Mod, mut w: impl Iterator<Item = &'a str>) -> Result<String, String> {
    let what = w.next();
    let title = pool::title().ok_or("not the build these addresses are for")?;
    let first = w.next();
    let second = w.next();
    let third = w.next().and_then(|t| number(t));
    let num = |t: Option<&str>| t.and_then(|t| t.parse::<usize>().ok());
    match what {
        Some("cam") => {
            // The tested native, read in the same call, to check the record.
            let native = m
                .call(
                    larp_mod_api::natives::GET_FINAL_RENDERED_CAM_COORD,
                    &larp_mod_api::Args::new(),
                )
                .map(|r| r.vector());
            let check = match native {
                Some(v) => format!(
                    "native GET_FINAL_RENDERED_CAM_COORD ({:.2}, {:.2}, {:.2})",
                    v.x, v.y, v.z
                ),
                None => "native GET_FINAL_RENDERED_CAM_COORD: no answer".into(),
            };
            cam(title).map(|c| format!("{c}{check}"))
        }
        Some("known") => known(title),
        Some("default") => default_view(title),
        Some("files") => files(title, num(first).unwrap_or(0), num(second).unwrap_or(8)),
        Some("slots") => slots(title, num(first).unwrap_or(0), num(second).unwrap_or(8)),
        Some("count") => {
            let n = names(title);
            Ok(format!("{} texture names in {} files", n.at.len(), n.files))
        }
        Some("find") => find(title, first.ok_or(USAGE)?),
        Some("walk") => {
            let start = start_of(m, first.ok_or(USAGE)?, title)?;
            Ok(walk(
                title,
                start,
                num(second).unwrap_or(2).clamp(1, 4),
                third.unwrap_or(0x200).clamp(8, 0x800) & !7,
            ))
        }
        Some("mem") => {
            let at = first.and_then(|t| address(t, title)).ok_or(USAGE)?;
            let len = num(second).unwrap_or(64).clamp(1, MOST);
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
    fn only_heap_pointers_are_followed() {
        let title = 0x1_4000_0000usize;
        assert!(heap(0x1_2824_e090, title));
        assert!(!heap(title + 0x61E_CDB0, title));
        assert!(!heap(0x1_2824_e091, title));
        assert!(!heap(0x500, title));
        assert!(!heap(0xC4A9_C59F_29BB_24DD, title));
    }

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
