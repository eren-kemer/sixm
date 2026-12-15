//! `texture.*` for client scripts: a resource's picture on a world texture
//! (a sign, a billboard), seen by this player only. It needs a runner with
//! the texture override patch (`larp_texture_*` exports, `crate::tex_probe`);
//! elsewhere every call answers nil and why.
//!
//! A target is a texture id `"<path hash>:<index>"` (find one with F9
//! `tex pick`), the texture's name as the game knows it (`"blank_mb"`) or
//! that name's 64-bit hash (`"0x59932052cc65cbee"`), a list of them, a sign's pair `{near = id, far = id}` (its
//! close-up texture and its far model's), or a named sign `"sign:<name>"`
//! from [`SIGNS`]. An image is a bundle file holding a BMP (uncompressed,
//! 24 or 32 bits) as base64 text, the bundle being text only; with a pair or
//! a sign, `{near = file, far = file}` gives the far model its own picture.
//!
//! What a resource painted is given back when it stops.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use base64::Engine;
use mlua::{Lua, Table, Value};

use crate::tex_probe::{bmp, parse_id, runner};

/// Signs known by name: (name, near id, far ids from nearest to farthest).
/// A far model can hold the whole sign in one texture, so a replace of it
/// covers posts and frame too. A sign can have several far models.
pub(crate) const SIGNS: &[(&str, &str, &[&str])] =
    &[("sweet_taylor_farms", "d0078bc8:12116", &["e9236582:14228"])];
// Left out on purpose: its very far model, 39a68302:2604, is an atlas the
// sign takes only part of (maybe shared with other far signs). A whole
// replace would be wrong there; a part needs per-texture fitting (later).

/// Textures one resource may hold painted at once.
const MOST_IDS: usize = 64;
/// The largest picture, a side.
const MOST_SIDE: u32 = 2048;

/// Who painted each texture last.
static OWNERS: Mutex<Option<HashMap<(u32, u32), String>>> = Mutex::new(None);

fn with_owners<R>(f: impl FnOnce(&mut HashMap<(u32, u32), String>) -> R) -> R {
    f(OWNERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new))
}

/// What a target names: (id, its role: "near", "far" or "").
#[derive(Debug, PartialEq)]
pub(crate) struct Ids(pub Vec<((u32, u32), &'static str)>);

/// The game's name hash a text names: `0x` and up to 16 hex digits, or a
/// texture's name (letters, digits, `_`, `-`, `.`, `/` and backslashes).
pub(crate) fn hash_of_text(text: &str) -> Result<u64, String> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16)
            .map_err(|_| format!("{text:?} is no 64-bit hash (0x and 1 to 16 hex digits)"));
    }
    let name_char = |c: char| c.is_ascii_alphanumeric() || "_-./\\".contains(c);
    if text.is_empty() || text.len() > 255 || !text.chars().all(name_char) {
        return Err(format!(
            "{text:?} is no texture id (path:index), 0x hash or texture name"
        ));
    }
    Ok(crate::tex_probe::name_hash(text))
}

/// A texture by its runner id (`path:index`), its game hash (`0x...`) or
/// its name, as the runner's id.
fn id(text: &str) -> Result<(u32, u32), String> {
    if let Some(id) = parse_id(text.trim()) {
        return Ok(id);
    }
    crate::tex_probe::id_of_hash(hash_of_text(text)?).map_err(|e| format!("{}: {e}", text.trim()))
}

/// A sign by name (`sign:` and any case).
pub(crate) fn sign(name: &str) -> Option<Ids> {
    let name = name.strip_prefix("sign:").unwrap_or(name);
    let (_, near, fars) = SIGNS
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name))?;
    let mut v = vec![(parse_id(near)?, "near")];
    for far in *fars {
        v.push((parse_id(far)?, "far"));
    }
    Some(Ids(v))
}

/// A target as text: `sign:<name>` or one id.
pub(crate) fn target_text(text: &str) -> Result<Ids, String> {
    if text.starts_with("sign:") {
        return sign(text).ok_or_else(|| {
            format!(
                "no sign {text:?} (known: {})",
                SIGNS.iter().map(|s| s.0).collect::<Vec<_>>().join(", ")
            )
        });
    }
    Ok(Ids(vec![(id(text)?, "")]))
}

fn target(v: &Value) -> Result<Ids, String> {
    match v {
        Value::String(s) => target_text(&s.to_str().map_err(|e| e.to_string())?),
        Value::Table(t) => {
            let near: Option<String> = t.get("near").map_err(|e| e.to_string())?;
            let far: Value = t.get("far").map_err(|e| e.to_string())?;
            if near.is_some() || !far.is_nil() {
                let mut out = Vec::new();
                if let Some(n) = near {
                    out.push((id(&n)?, "near"));
                }
                // One far model's id, or a list of them (a sign with several).
                match far {
                    Value::Nil => {}
                    Value::String(f) => {
                        out.push((id(&f.to_str().map_err(|e| e.to_string())?)?, "far"))
                    }
                    Value::Table(fs) => {
                        for f in fs.sequence_values::<String>() {
                            out.push((id(&f.map_err(|e| e.to_string())?)?, "far"));
                        }
                    }
                    _ => return Err("far is an id or a list of ids".into()),
                }
                if out.len() > MOST_IDS {
                    return Err(format!("more than {MOST_IDS} textures"));
                }
                return Ok(Ids(out));
            }
            let mut out = Vec::new();
            for item in t.clone().sequence_values::<String>() {
                out.push((id(&item.map_err(|e| e.to_string())?)?, ""));
            }
            if out.is_empty() {
                return Err("an empty target".into());
            }
            if out.len() > MOST_IDS {
                return Err(format!("more than {MOST_IDS} textures"));
            }
            Ok(Ids(out))
        }
        _ => Err(
            "a target is an id, a texture name or 0x hash, a list of them, {near=, far=} or \"sign:<name>\"".into(),
        ),
    }
}

/// A bundle file's picture: base64 (an optional `data:...;base64,` first)
/// of a BMP, as RGBA rows.
pub(crate) fn picture(text: &str) -> Result<(u32, u32, Vec<u8>), String> {
    let text = text.trim();
    let text = text.split_once(";base64,").map_or(text, |(_, b)| b);
    let clean: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(clean)
        .map_err(|e| format!("not base64: {e}"))?;
    let (w, h, rgba) = bmp(&bytes)?;
    if w > MOST_SIDE || h > MOST_SIDE {
        return Err(format!("{w}x{h}: at most {MOST_SIDE} a side"));
    }
    Ok((w, h, rgba))
}

/// Gives back every texture `resource` painted (it stopped).
pub(crate) fn release(resource: &str) {
    let mine: Vec<(u32, u32)> = with_owners(|o| {
        let mine: Vec<_> = o
            .iter()
            .filter(|(_, r)| *r == resource)
            .map(|(k, _)| *k)
            .collect();
        for k in &mine {
            o.remove(k);
        }
        mine
    });
    for (path, index) in mine {
        let _ = runner::clear(path, index);
    }
}

/// `texture.replace(target, picture)` for resource `owner`, its bundle `files`.
pub(crate) fn replace(
    lua: &Lua,
    owner: &str,
    files: &BTreeMap<String, String>,
    t: Value,
    image: Value,
) -> mlua::Result<mlua::MultiValue> {
    let answer = (|| -> Result<usize, String> {
        let ids = target(&t)?;
        let file_of = |role: &str| -> Result<String, String> {
            match &image {
                Value::String(s) => Ok(s.to_str().map_err(|e| e.to_string())?.to_string()),
                Value::Table(i) => {
                    if role.is_empty() {
                        return Err(
                            "{near=, far=} pictures need a sign or a {near=, far=} target".into(),
                        );
                    }
                    let f: Option<String> = i.get(role).map_err(|e| e.to_string())?;
                    f.ok_or_else(|| format!("no {role} picture"))
                }
                _ => Err("a picture is a bundle file (base64 BMP) or {near=, far=}".into()),
            }
        };
        let mine = with_owners(|o| {
            o.iter()
                .filter(|(k, r)| *r == owner && !ids.0.iter().any(|(i, _)| i == *k))
                .count()
        });
        if mine + ids.0.len() > MOST_IDS {
            return Err(format!(
                "a resource holds at most {MOST_IDS} textures painted"
            ));
        }
        let mut painted = 0;
        let mut decoded: HashMap<String, (u32, u32, Vec<u8>)> = HashMap::new();
        for ((path, index), role) in ids.0 {
            let file = file_of(role)?;
            if !decoded.contains_key(&file) {
                let text = files
                    .get(&file)
                    .ok_or_else(|| format!("{file}: not in the resource's files"))?;
                decoded.insert(
                    file.clone(),
                    picture(text).map_err(|e| format!("{file}: {e}"))?,
                );
            }
            let (w, h, rgba) = &decoded[&file];
            let n = runner::replace(path, index, *w, *h, rgba)?;
            if n < 0 {
                return Err(format!("the runner refused {path:08x}:{index}"));
            }
            with_owners(|o| o.insert((path, index), owner.to_string()));
            painted += n as usize;
        }
        Ok(painted)
    })();
    answer_lua(lua, answer)
}

/// `texture.clear(target?)` for resource `owner`.
pub(crate) fn clear(lua: &Lua, owner: &str, t: Value) -> mlua::Result<mlua::MultiValue> {
    let answer = (|| -> Result<usize, String> {
        let ids: Vec<(u32, u32)> = match t {
            Value::Nil => with_owners(|o| {
                o.iter()
                    .filter(|(_, r)| *r == owner)
                    .map(|(k, _)| *k)
                    .collect()
            }),
            t => target(&t)?.0.into_iter().map(|(k, _)| k).collect(),
        };
        let mut n = 0;
        for (path, index) in ids {
            with_owners(|o| o.remove(&(path, index)));
            n += usize::from(runner::clear(path, index)? > 0);
        }
        Ok(n)
    })();
    answer_lua(lua, answer)
}

/// `texture.signs()`.
pub(crate) fn signs(lua: &Lua) -> mlua::Result<Table> {
    let t: Table = lua.create_table()?;
    for (name, near, fars) in SIGNS {
        let s = lua.create_table()?;
        s.set("near", *near)?;
        // Every far model's id, nearest first; `far` alone when there is one.
        if let [far] = fars {
            s.set("far", *far)?;
        } else if !fars.is_empty() {
            s.set("far", lua.create_sequence_from(fars.iter().copied())?)?;
        }
        t.set(*name, s)?;
    }
    Ok(t)
}

/// A number, or nil and why.
fn answer_lua(lua: &Lua, answer: Result<usize, String>) -> mlua::Result<mlua::MultiValue> {
    use mlua::IntoLuaMulti;
    match answer {
        Ok(n) => n.into_lua_multi(lua),
        Err(why) => (Value::Nil, why).into_lua_multi(lua),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_and_pictures() {
        assert_eq!(
            target_text("d0078bc8:12116").unwrap(),
            Ids(vec![((0xd007_8bc8, 12116), "")])
        );
        let farm = target_text("sign:Sweet_Taylor_Farms").unwrap();
        assert_eq!(
            farm,
            Ids(vec![
                ((0xd007_8bc8, 12116), "near"),
                ((0xe923_6582, 14228), "far")
            ])
        );
        assert!(target_text("sign:nope").is_err());
        // Not resolved outside the game: no texture list to look in.
        assert!(target_text("nope").is_err());
        assert!(target_text("no pe").is_err());
        // A 1x1 24-bit BMP, red.
        let mut b = vec![0u8; 58];
        b[0..2].copy_from_slice(b"BM");
        b[10] = 54;
        b[14] = 40;
        b[18] = 1;
        b[22] = 1;
        b[26] = 1;
        b[28] = 24;
        b[54..57].copy_from_slice(&[0, 0, 255]);
        let text = format!(
            "data:image/bmp;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&b)
        );
        let (w, h, rgba) = picture(&text).unwrap();
        assert_eq!((w, h), (1, 1));
        assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
        assert!(picture("!!!").is_err());
    }

    #[test]
    fn hashes_and_names() {
        assert_eq!(
            hash_of_text("0x59932052cc65cbee").unwrap(),
            0x5993_2052_cc65_cbee
        );
        assert_eq!(
            hash_of_text("0XB0E662FA42A9FB79").unwrap(),
            0xb0e6_62fa_42a9_fb79
        );
        assert_eq!(hash_of_text("Blank_MB").unwrap(), 0x5993_2052_cc65_cbee);
        assert!(hash_of_text("0x").is_err());
        assert!(hash_of_text("0x1234567890abcdef0").is_err());
        assert!(hash_of_text("two words").is_err());
        assert!(hash_of_text("").is_err());
    }

    #[test]
    fn lua_targets() {
        let lua = Lua::new();
        let pair: Value = lua
            .load(r#"return {near = "d0078bc8:12116", far = "e9236582:14228"}"#)
            .eval()
            .unwrap();
        assert_eq!(target(&pair).unwrap().0.len(), 2);
        let lods: Value = lua
            .load(r#"return {near = "d0078bc8:12116", far = {"e9236582:14228", "0ef4382c:2095"}}"#)
            .eval()
            .unwrap();
        assert_eq!(target(&lods).unwrap().0[2], ((0x0ef4_382c, 2095), "far"));
        let list: Value = lua
            .load(r#"return {"d0078bc8:12116", "0ef4382c:2095"}"#)
            .eval()
            .unwrap();
        assert_eq!(target(&list).unwrap().0[1], ((0x0ef4_382c, 2095), ""));
        let empty: Value = lua.load("return {}").eval().unwrap();
        assert!(target(&empty).is_err());
    }
}
