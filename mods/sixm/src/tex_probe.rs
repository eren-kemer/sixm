//! `mod sixm tex`: read-only looks at the title's textures and the camera
//! of the frame being drawn, for finding out whether a world texture (a
//! billboard's) can be told apart and swapped. Nothing is written and no
//! title code is run: every read goes through `ReadProcessMemory`, which
//! fails on a bad address instead of faulting.
//!
//! The offsets are one build's (`larp_game::mips` and
//! `larp_game::hooks::Viewports` for BLAKE3 b99f876b..., checked against
//! them in the tests), used only once [`pool::title`] found that build.
//!
//! `tex replace` and `tex clear` are the exception: they hand pixels to the
//! runner's texture override export (`larp_texture_*`: Vodka or Jaxe with the patch), which paints the
//! texture where the runner uploads it. Nothing in title memory changes.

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

pub(crate) const USAGE: &str = "tex cam | tex known | tex default | tex files [from] [count] | tex slots [from] [count] | tex mem <addr|title+rva> [bytes] | tex find <hash> | tex count | tex walk <veh|me|addr> [depth 1-4] [bytes] (all read-only) | tex ids <veh|me|addr> (texture ids path:index) | tex name <texture name|0x hash> (its game hash and id) | tex replace <path:index|texture name|0x hash|sign:name> <file.bmp> [x y w h in %, a part only] | tex grid <path:index> (numbered 10% grid, to find a part) | tex clear <path:index> | tex pick [min px, 128 | min-max] then tex pick magenta|green|cyan|yellow|none, tex pick stop (find a texture by its colour; needs a runner with the texture override patch)";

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
    /// Each file's path hash (record +0x24), the runner's name for it.
    paths: HashMap<usize, u32>,
}

fn names(title: usize) -> Names {
    let mut at = HashMap::new();
    let mut paths = HashMap::new();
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
        paths.insert(f, u32::from_le_bytes(b[0x24..0x28].try_into().unwrap()));
        for k in 0..count {
            let hash = u64::from_le_bytes(h[k * 8..k * 8 + 8].try_into().unwrap());
            let group = u32::from_le_bytes(i[k * 8..k * 8 + 4].try_into().unwrap());
            at.entry(hash).or_insert((f, k, group));
        }
    }
    Names { at, files, paths }
}

/// The runner's id of a registered texture name: `<path hash>:<index>`
/// (Vodka's `Content`: the file's path hash and the texinfo's index).
fn id_of(n: &Names, hash: u64) -> Option<String> {
    let (f, k, _) = n.at.get(&hash)?;
    Some(format!("{:08x}:{k}", n.paths.get(f)?))
}

/// The game's 64-bit name of a texture (the key its texture stores and
/// models use): the first 64 bits of MurmurHash3 x64-128, seed 0, of the
/// name in lower case with backslashes as `/`. Only the length's low byte
/// is mixed in at the end (ViceViewerVI's notes; it matters past 255 bytes
/// only, not checked here).
pub(crate) fn name_hash(name: &str) -> u64 {
    let s = name.to_ascii_lowercase().replace('\\', "/");
    let d = s.as_bytes();
    const C1: u64 = 0x87c3_7b91_1142_53d5;
    const C2: u64 = 0x4cf5_ad43_2745_937f;
    let fmix = |mut k: u64| {
        k ^= k >> 33;
        k = k.wrapping_mul(0xff51_afd7_ed55_8ccd);
        k ^= k >> 33;
        k = k.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
        k ^ (k >> 33)
    };
    let (mut h1, mut h2) = (0u64, 0u64);
    let blocks = d.len() / 16;
    for b in d[..blocks * 16].chunks_exact(16) {
        let k1 = u64::from_le_bytes(b[..8].try_into().unwrap());
        let k2 = u64::from_le_bytes(b[8..].try_into().unwrap());
        h1 ^= k1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
        h1 = h1
            .rotate_left(27)
            .wrapping_add(h2)
            .wrapping_mul(5)
            .wrapping_add(0x52dc_e729);
        h2 ^= k2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
        h2 = h2
            .rotate_left(31)
            .wrapping_add(h1)
            .wrapping_mul(5)
            .wrapping_add(0x3849_5ab5);
    }
    let tail = &d[blocks * 16..];
    let (mut t1, mut t2) = (0u64, 0u64);
    for (i, &b) in tail.iter().enumerate() {
        if i < 8 {
            t1 |= u64::from(b) << (8 * i);
        } else {
            t2 |= u64::from(b) << (8 * (i - 8));
        }
    }
    if tail.len() > 8 {
        h2 ^= t2.wrapping_mul(C2).rotate_left(33).wrapping_mul(C1);
    }
    if !tail.is_empty() {
        h1 ^= t1.wrapping_mul(C1).rotate_left(31).wrapping_mul(C2);
    }
    let len = u64::from(d.len() as u8);
    h1 ^= len;
    h2 ^= len;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = fmix(h1);
    h2 = fmix(h2);
    h1.wrapping_add(h2)
}

/// The registered names, read once and again when a name is missing (a
/// file can register later), at most every few seconds.
struct Known {
    at: std::time::Instant,
    ids: HashMap<u64, (u32, u32)>,
    hashes: HashMap<(u32, u32), u64>,
}

static KNOWN: std::sync::Mutex<Option<Known>> = std::sync::Mutex::new(None);
const REREAD: std::time::Duration = std::time::Duration::from_secs(5);

fn with_known<R>(reread: bool, f: impl Fn(&Known) -> Option<R>) -> Result<Option<R>, String> {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(r) = k.as_ref().and_then(&f) {
        return Ok(Some(r));
    }
    if k.as_ref()
        .is_some_and(|k| !reread || k.at.elapsed() < REREAD)
    {
        return Ok(None);
    }
    let title = pool::title().ok_or("not the game build these addresses are for")?;
    let n = names(title);
    let mut ids = HashMap::with_capacity(n.at.len());
    let mut hashes = HashMap::with_capacity(n.at.len());
    for (&hash, &(file, index, _)) in &n.at {
        if let Some(&path) = n.paths.get(&file) {
            ids.insert(hash, (path, index as u32));
            hashes.insert((path, index as u32), hash);
        }
    }
    let known = k.insert(Known {
        at: std::time::Instant::now(),
        ids,
        hashes,
    });
    Ok(f(known))
}

/// The runner's id (`path:index`) of the texture the game knows by `hash`.
pub(crate) fn id_of_hash(hash: u64) -> Result<(u32, u32), String> {
    with_known(true, |k| k.ids.get(&hash).copied())?
        .ok_or_else(|| format!("no streamed texture named {hash:#018x} is registered"))
}

/// The game's name hash of a runner id, when known.
pub(crate) fn hash_of_id(path: u32, index: u32) -> Option<u64> {
    with_known(false, |k| k.hashes.get(&(path, index)).copied())
        .ok()
        .flatten()
}

/// `path:index`, with the game's name hash after it when known.
fn named(path: u32, index: u32) -> String {
    match hash_of_id(path, index) {
        Some(h) => format!("{path:08x}:{index} ({h:#018x})"),
        None => format!("{path:08x}:{index}"),
    }
}

/// The texture ids of every registered name hash reachable from `start`
/// (as `walk`, three levels deep), each once.
fn ids(title: usize, start: usize) -> String {
    let n = names(title);
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    let mut queue = VecDeque::from([(start, 0usize)]);
    let mut nodes = 0;
    while let Some((at, d)) = queue.pop_front() {
        if nodes >= MOST_NODES || !seen.insert(at) {
            continue;
        }
        let Some(b) = read(at, 0x200) else { continue };
        nodes += 1;
        for o in (0..0x200).step_by(8) {
            let q = u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            if let Some(id) = id_of(&n, q) {
                let id = format!("{id} ({q:#018x})");
                if !found.contains(&id) {
                    found.push(id);
                }
            }
            let p = q as usize;
            if d < 3 && heap(p, title) {
                queue.push_back((p, d + 1));
            }
        }
    }
    if found.is_empty() {
        return format!("no texture names found from {start:#x} ({nodes} objects read)");
    }
    format!(
        "{} texture ids from {start:#x}: {}",
        found.len(),
        found.join(" ")
    )
}

/// `<path hex>:<index>`.
/// The pick's colours, in the runner's order.
const PICK_COLOURS: [&str; 4] = ["magenta", "green", "cyan", "yellow"];

const PICK_HELP: &str = "tex pick: find a texture by colour. tex pick [min | min-max] (sizes in px, default 128, e.g. tex pick 128-255) paints the textures on screen magenta, green, cyan or yellow; then tex pick magenta|green|cyan|yellow (m/g/c/y) for the colour your thing has, tex pick none if it has none, tex pick stop to undo";

/// What a `tex pick` word asks for.
#[derive(Debug, PartialEq)]
enum PickWord {
    /// Sizes from, to (longer side, texels).
    Start(u32, u32),
    Colour(i32),
    Stop,
}

fn pick_word(word: Option<&str>) -> Option<PickWord> {
    let Some(w) = word else {
        return Some(PickWord::Start(128, u32::MAX));
    };
    let w = w.to_ascii_lowercase();
    if let Ok(min) = w.parse::<u32>() {
        return Some(PickWord::Start(min, u32::MAX));
    }
    if let Some((a, b)) = w.split_once('-')
        && let (Ok(min), Ok(max)) = (a.parse::<u32>(), b.parse::<u32>())
        && min <= max
    {
        return Some(PickWord::Start(min, max));
    }
    Some(match w.as_str() {
        "m" | "magenta" | "pink" | "purple" => PickWord::Colour(0),
        "g" | "green" => PickWord::Colour(1),
        "c" | "cyan" | "blue" | "teal" => PickWord::Colour(2),
        "y" | "yellow" => PickWord::Colour(3),
        "n" | "none" | "no" => PickWord::Colour(-1),
        "stop" | "done" | "off" | "end" => PickWord::Stop,
        _ => return None,
    })
}

/// The line after a pick step: `left` textures in the pick.
fn pick_line(left: i32) -> Result<String, String> {
    if left <= 0 {
        return Ok("pick ended, every colour given back (the thing isn't a streamed texture of that size: try another size, e.g. `tex pick 64-255`, or it isn't streamed at all)".into());
    }
    if left == 1 {
        let (path, index) = runner::pick_left(1)?.first().copied().ok_or("pick ended")?;
        return Ok(format!(
            "found {} (magenta now). Next: tex replace {path:08x}:{index} <file.bmp>, or tex pick stop to give it back",
            named(path, index)
        ));
    }
    let k = runner::pick_colours()?.clamp(1, 4) as usize;
    let mut line = format!(
        "{left} textures left in {} (painting takes a second or two). Look at the thing, then tex pick <colour>, or tex pick none if it has none of them",
        PICK_COLOURS[..k].join("/")
    );
    if left <= 8 {
        let ids: Vec<String> = runner::pick_left(8)?
            .iter()
            .map(|(p, i)| named(*p, *i))
            .collect();
        line += &format!(" ({})", ids.join(", "));
    }
    Ok(line)
}

/// x y w h in percent (decimals allowed) as ten-thousandths.
fn part(words: &[&str]) -> Option<[u32; 4]> {
    let mut out = [0u32; 4];
    for (o, w) in out.iter_mut().zip(words) {
        let v: f32 = w.trim_end_matches('%').parse().ok()?;
        if !(0.0..=100.0).contains(&v) {
            return None;
        }
        *o = (v * 100.0).round() as u32;
    }
    (out[2] > 0 && out[3] > 0).then_some(out)
}

/// 3x5 digits, a row of three bits each.
const DIGITS: [[u8; 5]; 10] = [
    [7, 5, 5, 5, 7],
    [2, 6, 2, 2, 7],
    [7, 1, 7, 4, 7],
    [7, 1, 3, 1, 7],
    [5, 5, 7, 1, 1],
    [7, 4, 7, 1, 7],
    [7, 4, 7, 5, 7],
    [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7],
    [7, 5, 7, 1, 7],
];

/// Digit `d` black on yellow, 5x7 RGBA (a pixel of margin).
fn digit(d: usize) -> (u32, u32, Vec<u8>) {
    let mut rgba = Vec::with_capacity(5 * 7 * 4);
    for y in 0..7 {
        for x in 0..5 {
            let on =
                (1..6).contains(&y) && (1..4).contains(&x) && DIGITS[d][y - 1] >> (3 - x) & 1 == 1;
            rgba.extend_from_slice(if on {
                &[0, 0, 0, 255]
            } else {
                &[255, 230, 0, 255]
            });
        }
    }
    (5, 7, rgba)
}

/// The grid `tex grid` paints: lines every 10% and the numbers of the
/// columns (top) and rows (left), as (part, image) in ten-thousandths.
fn grid() -> Vec<([u32; 4], (u32, u32, Vec<u8>))> {
    let line = (1, 1, vec![255, 230, 0, 255]);
    let mut out = Vec::new();
    for i in 0..=10u32 {
        let at = (i * 1000).min(9_920);
        out.push(([at, 0, 80, 10_000], line.clone()));
        out.push(([0, at, 10_000, 80], line.clone()));
    }
    for i in 0..10u32 {
        out.push(([i * 1000 + 150, 150, 350, 450], digit(i as usize)));
        if i > 0 {
            out.push(([150, i * 1000 + 150, 350, 450], digit(i as usize)));
        }
    }
    out
}

pub(crate) fn parse_id(text: &str) -> Option<(u32, u32)> {
    let (p, i) = text.split_once(':')?;
    Some((
        u32::from_str_radix(p.trim_start_matches("0x"), 16).ok()?,
        i.parse().ok()?,
    ))
}

/// An uncompressed 24- or 32-bit BMP as RGBA rows, top first.
pub(crate) fn bmp(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let u16_ = |o: usize| {
        bytes
            .get(o..o + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let u32_ = |o: usize| {
        bytes
            .get(o..o + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    if bytes.get(0..2) != Some(b"BM") {
        return Err("not a BMP".into());
    }
    let start = u32_(10).ok_or("short")? as usize;
    let width = u32_(18).ok_or("short")? as i32;
    let height = u32_(22).ok_or("short")? as i32;
    let bits = u16_(28).ok_or("short")?;
    let compression = u32_(30).ok_or("short")?;
    if !(bits == 24 || bits == 32) || !(compression == 0 || (compression == 3 && bits == 32)) {
        return Err(format!(
            "{bits}-bit, compression {compression}: only uncompressed 24/32-bit BMPs"
        ));
    }
    let (w, h) = (width.unsigned_abs(), height.unsigned_abs());
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err(format!("{w}x{h}: 1 to 8192 a side"));
    }
    let px = usize::from(bits / 8);
    let row = (w as usize * px).next_multiple_of(4);
    let mut rgba = vec![0u8; w as usize * h as usize * 4];
    for y in 0..h as usize {
        let src_y = if height > 0 { h as usize - 1 - y } else { y };
        let line = bytes
            .get(start + src_y * row..start + src_y * row + w as usize * px)
            .ok_or("pixels cut short")?;
        for x in 0..w as usize {
            let p = &line[x * px..x * px + px];
            let o = (y * w as usize + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[p[2], p[1], p[0], if px == 4 { p[3] } else { 255 }]);
        }
    }
    Ok((w, h, rgba))
}

/// The runner's texture override exports, if the process has them: the
/// runner-neutral `larp_texture_*` names that every runner taking the patch
/// exports (Vodka, Jaxe), else the first Vodka tint builds' `vodka_texture_*`.
pub(crate) mod runner {
    type Override = unsafe extern "C" fn(u32, u32, *const u8, u32, u32) -> i32;
    type Clear = unsafe extern "C" fn(u32, u32) -> i32;

    /// `larp_texture_<what>`, else `vodka_texture_<what>`.
    fn find(what: &str) -> Option<usize> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        ["larp", "vodka"].iter().find_map(|runner| {
            let name = format!("{runner}_texture_{what}\0");
            // SAFETY: the process's own module; a NUL-terminated name.
            unsafe {
                let exe = GetModuleHandleW(std::ptr::null());
                GetProcAddress(exe, name.as_ptr()).map(|f| f as usize)
            }
        })
    }

    pub(crate) fn replace(
        path: u32,
        index: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<i32, String> {
        let f = find("override").ok_or(
            "this runner has no texture override (needs a runner with the texture override patch)",
        )?;
        // SAFETY: the export's signature; `rgba` holds width * height * 4 bytes.
        let f: Override = unsafe { std::mem::transmute(f) };
        Ok(unsafe { f(path, index, rgba.as_ptr(), width, height) })
    }

    pub(super) fn replace_region(
        path: u32,
        index: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
        rect: [u32; 4],
    ) -> Result<i32, String> {
        type Region =
            unsafe extern "C" fn(u32, u32, *const u8, u32, u32, u32, u32, u32, u32) -> i32;
        let f = find("override_region").ok_or(
            "this runner can't paint part of a texture (needs the texture override patch v18+)",
        )?;
        // SAFETY: the export's signature; `rgba` holds width * height * 4 bytes.
        let f: Region = unsafe { std::mem::transmute(f) };
        let [x, y, w, h] = rect;
        Ok(unsafe { f(path, index, rgba.as_ptr(), width, height, x, y, w, h) })
    }

    const NO_PICK: &str =
        "this runner has no texture pick (needs a runner with the texture override patch, v12+)";

    fn pick_fn<T: Copy>(name: &str) -> Result<T, String> {
        let f = find(name).ok_or(NO_PICK)?;
        // SAFETY: T is the export's fn type; same size as a pointer.
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }

    pub(super) fn pick_start(min: u32, max: u32) -> Result<i32, String> {
        if max == u32::MAX {
            let f: unsafe extern "C" fn(u32) -> i32 = pick_fn("pick_start")?;
            return Ok(unsafe { f(min) });
        }
        let f: unsafe extern "C" fn(u32, u32) -> i32 = pick_fn("pick_range")
            .map_err(|_| "this runner has no size range for the pick (needs tint v14+)")?;
        Ok(unsafe { f(min, max) })
    }

    pub(super) fn pick_answer(colour: i32) -> Result<i32, String> {
        let f: unsafe extern "C" fn(i32) -> i32 = pick_fn("pick_answer")?;
        Ok(unsafe { f(colour) })
    }

    pub(super) fn pick_colours() -> Result<i32, String> {
        let f: unsafe extern "C" fn() -> i32 = pick_fn("pick_colours")?;
        Ok(unsafe { f() })
    }

    pub(super) fn pick_left(most: usize) -> Result<Vec<(u32, u32)>, String> {
        let f: unsafe extern "C" fn(*mut u32, u32) -> i32 = pick_fn("pick_left")?;
        let mut out = vec![0u32; 2 * most];
        // SAFETY: `out` holds 2 * most u32s.
        let n = unsafe { f(out.as_mut_ptr(), most as u32) }.clamp(0, most as i32) as usize;
        Ok(out[..2 * n].chunks(2).map(|c| (c[0], c[1])).collect())
    }

    pub(super) fn pick_stop() -> Result<i32, String> {
        let f: unsafe extern "C" fn() -> i32 = pick_fn("pick_stop")?;
        Ok(unsafe { f() })
    }

    pub(crate) fn clear(path: u32, index: u32) -> Result<i32, String> {
        let f = find("clear").ok_or(
            "this runner has no texture override (needs a runner with the texture override patch)",
        )?;
        // SAFETY: the export's signature.
        let f: Clear = unsafe { std::mem::transmute(f) };
        Ok(unsafe { f(path, index) })
    }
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

pub(crate) fn command<'a>(
    m: &Mod,
    mut w: impl Iterator<Item = &'a str> + Clone,
) -> Result<String, String> {
    let what = w.next();
    match what {
        Some("replace") if w.clone().next().is_some_and(|t| parse_id(t).is_none()) => {
            // A named sign: its near and far textures, the same picture.
            // A named sign, a texture's name or its 0x name hash.
            let ids = crate::script_texture::target_text(w.next().unwrap_or_default())?;
            let file = w.collect::<Vec<_>>().join(" ");
            let file = file.trim().trim_matches('"');
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let (wd, ht, rgba) = bmp(&bytes).map_err(|e| format!("{file}: {e}"))?;
            let mut lines = Vec::new();
            for ((path, index), role) in ids.0 {
                let n = runner::replace(path, index, wd, ht, &rgba)?;
                lines.push(format!("{role} {}: {n} repainted", named(path, index)));
            }
            return Ok(lines.join("; "));
        }
        Some("clear") if w.clone().next().is_some_and(|t| parse_id(t).is_none()) => {
            let ids = crate::script_texture::target_text(w.next().unwrap_or_default())?;
            for ((path, index), _) in &ids.0 {
                runner::clear(*path, *index)?;
            }
            return Ok(format!("{} texture(s) given back", ids.0.len()));
        }
        Some("replace") => {
            let (path, index) = w.next().and_then(parse_id).ok_or(USAGE)?;
            let words: Vec<&str> = w.collect();
            // A part: the last four words, x y w h in percent of the texture.
            let (file, rect) = match words
                .len()
                .checked_sub(4)
                .map(|at| (at, part(&words[at..])))
            {
                Some((at, Some(rect))) => (words[..at].join(" "), Some(rect)),
                _ => (words.join(" "), None),
            };
            let file = file.trim().trim_matches('"');
            if file.is_empty() {
                return Err(USAGE.into());
            }
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let (wd, ht, rgba) = bmp(&bytes).map_err(|e| format!("{file}: {e}"))?;
            let n = match rect {
                Some(rect) => runner::replace_region(path, index, wd, ht, &rgba, rect)?,
                None => runner::replace(path, index, wd, ht, &rgba)?,
            };
            return if n < 0 {
                Err(format!("the runner refused {path:08x}:{index} ({n})"))
            } else if let Some([x, y, w, h]) = rect {
                Ok(format!(
                    "{path:08x}:{index} part x {}% y {}% w {}% h {}% -> {file} ({wd}x{ht}): {n} texture(s) on screen repainted; tex clear {path:08x}:{index} undoes every part",
                    x as f32 / 100.0,
                    y as f32 / 100.0,
                    w as f32 / 100.0,
                    h as f32 / 100.0
                ))
            } else {
                Ok(format!(
                    "{path:08x}:{index} -> {file} ({wd}x{ht}): {n} texture(s) on screen repainted now, later loads painted too"
                ))
            };
        }
        Some("grid") => {
            let (path, index) = w.next().and_then(parse_id).ok_or(USAGE)?;
            let mut n = 0;
            for (rect, (gw, gh, rgba)) in grid() {
                n = n.max(runner::replace_region(path, index, gw, gh, &rgba, rect)?);
            }
            return Ok(format!(
                "{path:08x}:{index}: grid drawn ({n} texture(s) on screen): yellow lines every 10%, column numbers along the top, row numbers down the left. \
                 A part from column C to C2 and row R to R2 is tex replace {path:08x}:{index} <file.bmp> C*10 R*10 (C2-C+1)*10 (R2-R+1)*10. tex clear {path:08x}:{index} takes the grid away"
            ));
        }
        Some("name") => {
            // A texture's name or 0x hash: the game's hash and the runner id.
            let text = w.next().ok_or(USAGE)?;
            let hash = crate::script_texture::hash_of_text(text)?;
            return Ok(match id_of_hash(hash) {
                Ok((path, index)) => format!("{text}: {hash:#018x} = {path:08x}:{index}"),
                Err(why) => format!("{text}: {hash:#018x}, {why}"),
            });
        }
        Some("pick") => {
            return match pick_word(w.next()).ok_or(PICK_HELP)? {
                PickWord::Start(min, max) => {
                    let n = runner::pick_start(min, max)?;
                    let sizes = if max == u32::MAX {
                        format!("{min}+")
                    } else {
                        format!("{min}-{max}")
                    };
                    if n < 0 {
                        Err(format!(
                            "{} textures of {sizes} px on screen: too many to paint at once, narrow it, e.g. tex pick {min}-{}",
                            -n,
                            if max == u32::MAX {
                                min * 2 - 1
                            } else {
                                (min + max) / 2
                            }
                        ))
                    } else if n == 0 {
                        Err(format!("no streamed texture of {sizes} px on screen"))
                    } else {
                        pick_line(n)
                    }
                }
                PickWord::Colour(c) => pick_line(runner::pick_answer(c)?),
                PickWord::Stop => {
                    let n = runner::pick_stop()?;
                    Ok(format!("pick ended, {n} texture(s) given back"))
                }
            };
        }
        Some("clear") => {
            let (path, index) = w.next().and_then(parse_id).ok_or(USAGE)?;
            let n = runner::clear(path, index)?;
            return Ok(format!(
                "{path:08x}:{index}: override {} (the original comes back on screen)",
                if n > 0 { "removed" } else { "wasn't set" }
            ));
        }
        _ => {}
    }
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
        Some("ids") => Ok(ids(title, start_of(m, first.ok_or(USAGE)?, title)?)),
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
    fn name_hashes_are_the_games() {
        // The null texture every unbound slot names, and HexM's blank_mb.
        assert_eq!(name_hash("givemechecker"), 0x5d7a_3a87_cc19_967d);
        assert_eq!(name_hash("GiveMeChecker"), 0x5d7a_3a87_cc19_967d);
        assert_eq!(name_hash("blank_mb"), 0x5993_2052_cc65_cbee);
        // A backslash is read as `/`.
        assert_eq!(name_hash("a\\b"), name_hash("a/b"));
        // A model's name, 34 bytes: the key SixNG reads for its placements.
        assert_eq!(
            name_hash("lo_afm_04_sweettaylor_farm_sign_01"),
            0x3640_205d_2179_abae
        );
    }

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
    fn parts_and_grid() {
        assert_eq!(
            part(&["20", "10", "50", "40.5"]),
            Some([2000, 1000, 5000, 4050])
        );
        assert_eq!(part(&["20", "10", "0", "40"]), None);
        assert_eq!(part(&["a", "10", "5", "40"]), None);
        assert_eq!(part(&["120", "10", "5", "40"]), None);
        let g = grid();
        assert_eq!(g.len(), 22 + 19);
        assert!(
            g.iter()
                .all(|([x, y, w, h], (gw, gh, rgba))| x + w <= 10_000
                    && y + h <= 10_000
                    && rgba.len() == (gw * gh * 4) as usize)
        );
        let (_, _, one) = digit(1);
        assert_eq!(&one[(1 * 5 + 2) * 4..(1 * 5 + 2) * 4 + 3], &[0, 0, 0]);
    }

    #[test]
    fn pick_words_parse() {
        assert_eq!(pick_word(None), Some(PickWord::Start(128, u32::MAX)));
        assert_eq!(pick_word(Some("64")), Some(PickWord::Start(64, u32::MAX)));
        assert_eq!(pick_word(Some("128-255")), Some(PickWord::Start(128, 255)));
        assert_eq!(pick_word(Some("255-128")), None);
        assert_eq!(pick_word(Some("Magenta")), Some(PickWord::Colour(0)));
        assert_eq!(pick_word(Some("y")), Some(PickWord::Colour(3)));
        assert_eq!(pick_word(Some("none")), Some(PickWord::Colour(-1)));
        assert_eq!(pick_word(Some("stop")), Some(PickWord::Stop));
        assert_eq!(pick_word(Some("orange")), None);
    }

    #[test]
    fn ids_and_bmps_parse() {
        assert_eq!(parse_id("d0078bc8:12116"), Some((0xd007_8bc8, 12116)));
        assert_eq!(parse_id("d0078bc8"), None);
        let mut b = vec![0u8; 54];
        b[0..2].copy_from_slice(b"BM");
        b[10..14].copy_from_slice(&54u32.to_le_bytes());
        b[18..22].copy_from_slice(&2i32.to_le_bytes());
        b[22..26].copy_from_slice(&1i32.to_le_bytes());
        b[28..30].copy_from_slice(&24u16.to_le_bytes());
        b.extend_from_slice(&[255, 0, 0, 0, 0, 255, 0, 0]);
        assert_eq!(
            bmp(&b).unwrap(),
            (2, 1, vec![0, 0, 255, 255, 255, 0, 0, 255])
        );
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
