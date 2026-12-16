//! `tex`: a picture of your own on a world texture, for you only. The
//! pixels go to the runner's texture override exports (`larp_texture_*`,
//! version 2: Vodka or Jaxe with the patch), which paint the texture where
//! the runner uploads it. Nothing in title memory changes. A runner without
//! the exports answers every command with why.
//!
//! A texture is named by the runner's id, `<path hash>:<index>`: the hash
//! of the texture store's path and the texture's place in that store.
//! `tex pick` finds the id of a texture on screen by colouring.

pub(crate) const USAGE: &str = "tex replace <path:index> <file.bmp> | tex clear <path:index> | tex pick [min px, 128 | min-max] then tex pick magenta|green|cyan|yellow|none, tex pick stop (find a texture by its colour). Needs a runner with the texture override patch";

/// The pick's colours, in the order the pick paints them.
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
            "found {path:08x}:{index} (magenta now). Next: tex replace {path:08x}:{index} <file.bmp>, or tex pick stop to give it back"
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
            .map(|(p, i)| format!("{p:08x}:{i}"))
            .collect();
        line += &format!(" ({})", ids.join(", "));
    }
    Ok(line)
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

/// The runner's texture override exports (`larp_texture_*`, version 2:
/// list, override and clear, each override or clear taking a list of
/// (path, index) ids), and the pick built on them.
pub(crate) mod runner {
    use std::sync::Mutex;

    /// The export version this speaks.
    const VERSION: u32 = 2;
    const NONE: &str =
        "this runner has no texture override (needs a runner with the larp_texture patch)";

    type Version = unsafe extern "C" fn() -> u32;
    type List = unsafe extern "C" fn(u32, u32, *mut Listed, u32) -> i32;
    type Override = unsafe extern "C" fn(*const u32, u32, *const u8, u32, u32) -> i32;
    type Clear = unsafe extern "C" fn(*const u32, u32) -> i32;

    /// One texture of `larp_texture_list` (the runner's `LarpTexture`).
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Listed {
        path: u32,
        index: u32,
        width: u32,
        height: u32,
        format: u32,
        overridden: u32,
    }

    fn find(what: &str) -> Option<usize> {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let name = format!("larp_texture_{what}\0");
        // SAFETY: the process's own module; a NUL-terminated name.
        unsafe {
            let exe = GetModuleHandleW(std::ptr::null());
            GetProcAddress(exe, name.as_ptr()).map(|f| f as usize)
        }
    }

    /// The export `what` as `T`, once the runner says it speaks [`VERSION`].
    fn export<T: Copy>(what: &str) -> Result<T, String> {
        let v = find("api_version").ok_or(NONE)?;
        // SAFETY: the export's signature.
        let v: Version = unsafe { std::mem::transmute(v) };
        let have = unsafe { v() };
        if have != VERSION {
            return Err(format!(
                "this runner's texture override is version {have}, this SixM speaks {VERSION} (update the runner build)"
            ));
        }
        let f = find(what).ok_or(NONE)?;
        // SAFETY: T is the export's fn type; same size as a pointer.
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }

    fn flat(ids: &[(u32, u32)]) -> Vec<u32> {
        ids.iter().flat_map(|&(p, i)| [p, i]).collect()
    }

    /// Paints `ids` with an image (`rgba`: `width` x `height`). The textures
    /// painted now (0: the runner paints them over the next frames).
    pub(crate) fn replace_many(
        ids: &[(u32, u32)],
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<i32, String> {
        let f: Override = export("override")?;
        let ids = flat(ids);
        // SAFETY: the export's contract; `rgba` holds width * height * 4 bytes.
        Ok(unsafe {
            f(
                ids.as_ptr(),
                (ids.len() / 2) as u32,
                rgba.as_ptr(),
                width,
                height,
            )
        })
    }

    /// Paints one texture with an image; it leaves a pick that runs.
    pub(crate) fn replace(
        path: u32,
        index: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> Result<i32, String> {
        pick_forget((path, index));
        replace_many(&[(path, index)], width, height, rgba)
    }

    /// Takes the overrides of `ids` away. The number that had one.
    pub(crate) fn clear_many(ids: &[(u32, u32)]) -> Result<i32, String> {
        if ids.is_empty() {
            return Ok(0);
        }
        let f: Clear = export("clear")?;
        let ids = flat(ids);
        // SAFETY: the export's contract.
        Ok(unsafe { f(ids.as_ptr(), (ids.len() / 2) as u32) })
    }

    pub(crate) fn clear(path: u32, index: u32) -> Result<i32, String> {
        clear_many(&[(path, index)])
    }

    fn list(min: u32, max: u32) -> Result<Vec<Listed>, String> {
        let f: List = export("list")?;
        // SAFETY: a null list of none asks only for the count.
        let n = unsafe { f(min, max, std::ptr::null_mut(), 0) }.max(0) as usize;
        let mut out = vec![Listed::default(); n + 64];
        // SAFETY: `out` holds that many.
        let got = unsafe { f(min, max, out.as_mut_ptr(), out.len() as u32) }.max(0) as usize;
        out.truncate(got.min(out.len()));
        Ok(out)
    }

    /// A colour picture's DXGI format: BC1, BC2, BC3, BC7, RGBA8, BGRA8
    /// (a sign's art is never a normal map, mask or HDR texture).
    fn colour_format(f: u32) -> bool {
        matches!(f, 27..=29 | 70..=78 | 87 | 90 | 91 | 97..=99)
    }

    /// The pick: every streamed colour texture on screen painted in one of
    /// four colours; each answer keeps that colour's textures (split again)
    /// and gives the rest back, until one is left.
    struct Pick {
        groups: Vec<Vec<(u32, u32)>>,
        left: Vec<(u32, u32)>,
    }
    static PICK: Mutex<Option<Pick>> = Mutex::new(None);
    /// Magenta, green, cyan, yellow.
    const COLOURS: [[u8; 4]; 4] = [
        [255, 0, 255, 255],
        [0, 255, 0, 255],
        [0, 255, 255, 255],
        [255, 255, 0, 255],
    ];
    /// More than this is too much to paint (and copy aside) at once.
    const MOST: usize = 12_000;

    /// Round the list, so neighbours in a file (often a model's set) land in
    /// different colours.
    fn groups(left: &[(u32, u32)]) -> Vec<Vec<(u32, u32)>> {
        let n = left.len().min(COLOURS.len());
        let mut g = vec![Vec::new(); n];
        for (i, id) in left.iter().enumerate() {
            g[i % n].push(*id);
        }
        g
    }

    fn paint(groups: &[Vec<(u32, u32)>]) -> Result<(), String> {
        for (g, ids) in groups.iter().enumerate() {
            replace_many(ids, 1, 1, &COLOURS[g])?;
        }
        Ok(())
    }

    /// Starts a pick (ending one that runs). The textures in it, or minus
    /// their number when there are too many.
    pub(super) fn pick_start(min: u32, max: u32) -> Result<i32, String> {
        pick_stop()?;
        let mut left: Vec<(u32, u32)> = list(min, max)?
            .into_iter()
            .filter(|t| t.overridden == 0 && colour_format(t.format))
            .map(|t| (t.path, t.index))
            .collect();
        left.sort_unstable();
        left.dedup();
        if left.len() > MOST {
            return Ok(-(left.len() as i32));
        }
        let groups = groups(&left);
        paint(&groups)?;
        let n = left.len() as i32;
        *PICK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Pick { groups, left });
        Ok(n)
    }

    /// The colour the thing looked at has (0-3), or -1 for none of them
    /// (ends the pick). The textures left.
    pub(super) fn pick_answer(colour: i32) -> Result<i32, String> {
        let mut g = PICK.lock().unwrap_or_else(|e| e.into_inner());
        let Some(p) = g.as_mut() else { return Ok(0) };
        let Some(chosen) = usize::try_from(colour)
            .ok()
            .and_then(|c| p.groups.get(c))
            .cloned()
        else {
            drop(g);
            pick_stop()?;
            return Ok(0);
        };
        let gone: Vec<(u32, u32)> = p
            .left
            .iter()
            .filter(|id| !chosen.contains(id))
            .copied()
            .collect();
        p.left = chosen;
        p.groups = groups(&p.left);
        let n = p.left.len() as i32;
        let groups = p.groups.clone();
        drop(g);
        clear_many(&gone)?;
        paint(&groups)?;
        Ok(n)
    }

    pub(super) fn pick_colours() -> Result<i32, String> {
        Ok(PICK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map_or(0, |p| p.groups.len() as i32))
    }

    pub(super) fn pick_left(most: usize) -> Result<Vec<(u32, u32)>, String> {
        Ok(PICK
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|p| p.left.iter().take(most).copied().collect())
            .unwrap_or_default())
    }

    /// Ends the pick: every texture it painted gets its texels back.
    pub(super) fn pick_stop() -> Result<i32, String> {
        let taken = PICK.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(p) = taken else { return Ok(0) };
        clear_many(&p.left)?;
        Ok(p.left.len() as i32)
    }

    /// A texture the user overrides by hand leaves the pick.
    fn pick_forget(id: (u32, u32)) {
        if let Some(p) = PICK.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            p.left.retain(|x| *x != id);
            for g in &mut p.groups {
                g.retain(|x| *x != id);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn groups_go_round_the_list() {
            let ids: Vec<(u32, u32)> = (0..6).map(|i| (1, i)).collect();
            let g = groups(&ids);
            assert_eq!(g.len(), 4);
            assert_eq!(g[0], vec![(1, 0), (1, 4)]);
            assert_eq!(g[3], vec![(1, 3)]);
            assert_eq!(groups(&ids[..2]).len(), 2);
        }

        #[test]
        fn colour_formats() {
            for f in [28, 71, 72, 74, 77, 87, 91, 98] {
                assert!(colour_format(f), "{f}");
            }
            for f in [80, 83, 95, 10, 61] {
                assert!(!colour_format(f), "{f}");
            }
        }
    }
}

pub(crate) fn command<'a>(mut w: impl Iterator<Item = &'a str>) -> Result<String, String> {
    match w.next() {
        Some("replace") => {
            let (path, index) = w.next().and_then(parse_id).ok_or(USAGE)?;
            let file = w.collect::<Vec<_>>().join(" ");
            let file = file.trim().trim_matches('"');
            if file.is_empty() {
                return Err(USAGE.into());
            }
            let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let (wd, ht, rgba) = bmp(&bytes).map_err(|e| format!("{file}: {e}"))?;
            let n = runner::replace(path, index, wd, ht, &rgba)?;
            if n < 0 {
                Err(format!("the runner refused {path:08x}:{index} ({n})"))
            } else {
                Ok(format!(
                    "{path:08x}:{index} -> {file} ({wd}x{ht}): {n} texture(s) on screen repainted now, later loads painted too"
                ))
            }
        }
        Some("clear") => {
            let (path, index) = w.next().and_then(parse_id).ok_or(USAGE)?;
            let n = runner::clear(path, index)?;
            Ok(format!(
                "{path:08x}:{index}: override {} (the original comes back on screen)",
                if n > 0 { "removed" } else { "wasn't set" }
            ))
        }
        Some("pick") => match pick_word(w.next()).ok_or(PICK_HELP)? {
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
        },
        _ => Err(USAGE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
