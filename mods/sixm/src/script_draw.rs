//! `draw.set(shapes)` and `draw.to_screen(x, y, z)`: any client resource's
//! own rectangles, circles, lines and text, on the screen or pinned to a
//! place in the world, painted by sixm's egui overlay
//! ([`crate::ui::drawings`]).
//!
//! A resource hands its whole list at once and it stays until the next
//! `draw.set`, `draw.set(nil)` or the resource stopping. Each frame the
//! shapes pinned to the world are projected again with
//! `GET_SCREEN_COORD_FROM_WORLD_COORD`, from the rendered camera: one
//! behind the camera, off the screen or past its `range` is not drawn.
//! The overlay draws over the game's frame, so a world shape is never
//! hidden by what stands in front of it.

use larp_mod_api::{Args, Mod, Vector3, natives as n};
use mlua::{Table, Value};

use crate::ui::drawings::{Align, Drawing, Drawn};

/// Shapes one resource may hand at once.
pub const MAX_SHAPES: usize = 256;
/// Of those, how many may be pinned to the world (each is projected every
/// frame).
pub const MAX_PINNED: usize = 64;
/// Characters of a text shape kept.
pub const MAX_TEXT: usize = 200;
/// The largest size, offset or width, in points.
pub const MAX_SIZE: f32 = 4000.0;
/// How far a world shape shows by default, and at most, in metres.
pub const DEFAULT_RANGE: f32 = 150.0;
pub const MAX_RANGE: f32 = 1000.0;
/// How much `size_at` may grow or shrink a world shape.
const SCALE: std::ops::RangeInclusive<f32> = 0.1..=4.0;
/// Largest world coordinate taken, as for `teleport.to`.
const MAX_COORD: f32 = 100_000.0;

/// Where a shape is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pos {
    /// A share of the screen, across and down (0 to 1).
    Screen(f32, f32),
    /// A place in the world.
    World([f32; 3]),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Rect {
        w: f32,
        h: f32,
        round: f32,
        fill: bool,
        width: f32,
    },
    Circle {
        r: f32,
        fill: bool,
        width: f32,
    },
    Line {
        to: Pos,
        width: f32,
    },
    Text {
        text: String,
        size: f32,
        align: Align,
    },
}

/// One shape as the script gave it.
#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub kind: Kind,
    pub at: Pos,
    /// Points to move it by from `at`.
    pub off: (f32, f32),
    pub colour: [u8; 4],
    /// World shapes: metres from the camera past which it is not drawn.
    pub range: f32,
    /// World shapes: the distance (metres) at which it has its given size;
    /// nearer is bigger and farther smaller. None: always its given size.
    pub size_at: Option<f32>,
}

fn bad(i: usize, why: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(format!("draw.set: shape {i}: {why}"))
}

/// `#rrggbb` or `#rrggbbaa` (the `#` may be left out).
pub fn colour(s: &str) -> Option<[u8; 4]> {
    let hex = s.strip_prefix('#').unwrap_or(s);
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if hex.len() == 8 { byte(6)? } else { 255 },
    ])
}

fn number(
    t: &Table,
    i: usize,
    key: &str,
    default: Option<f32>,
    range: std::ops::RangeInclusive<f32>,
) -> mlua::Result<f32> {
    let v: Option<f64> = t.get(key)?;
    let Some(v) = v else {
        return default.ok_or_else(|| bad(i, format!("{key} is missing")));
    };
    let v = v as f32;
    if !v.is_finite() || !range.contains(&v) {
        return Err(bad(
            i,
            format!("{key} must be from {} to {}", range.start(), range.end()),
        ));
    }
    Ok(v)
}

fn place(i: usize, v: Value, key: &str) -> mlua::Result<[f32; 3]> {
    let Value::Table(t) = v else {
        return Err(bad(i, format!("{key} is a table {{x, y, z}}")));
    };
    let mut out = [0.0; 3];
    for (slot, name) in out.iter_mut().zip(["x", "y", "z"]) {
        *slot = number(&t, i, name, None, -MAX_COORD..=MAX_COORD).map_err(|_| {
            bad(
                i,
                format!("{key}.{name} must be a number below {MAX_COORD} in size"),
            )
        })?;
    }
    Ok(out)
}

/// Where a shape is: `at = {x, y, z}` in the world, else `x, y` on the
/// screen.
fn pos(t: &Table, i: usize, at: &str, x: &str, y: &str) -> mlua::Result<Pos> {
    let world: Value = t.get(at)?;
    if !world.is_nil() {
        return Ok(Pos::World(place(i, world, at)?));
    }
    Ok(Pos::Screen(
        number(t, i, x, None, -1.0..=2.0)?,
        number(t, i, y, None, -1.0..=2.0)?,
    ))
}

fn shape(i: usize, t: &Table) -> mlua::Result<Shape> {
    let kind: String = t
        .get::<Option<String>>("kind")?
        .ok_or_else(|| bad(i, "kind is missing"))?;
    let at = pos(t, i, "at", "x", "y")?;
    let fill = t.get::<Option<bool>>("fill")?.unwrap_or(true);
    let width = number(t, i, "width", Some(2.0), 0.5..=64.0)?;
    let kind = match kind.as_str() {
        "rect" => Kind::Rect {
            w: number(t, i, "w", None, 0.0..=MAX_SIZE)?,
            h: number(t, i, "h", None, 0.0..=MAX_SIZE)?,
            round: number(t, i, "round", Some(0.0), 0.0..=MAX_SIZE)?,
            fill,
            width,
        },
        "circle" => Kind::Circle {
            r: number(t, i, "r", None, 0.0..=MAX_SIZE)?,
            fill,
            width,
        },
        "line" => {
            let to = pos(t, i, "to", "x2", "y2")?;
            if matches!(at, Pos::World(_)) != matches!(to, Pos::World(_)) {
                return Err(bad(
                    i,
                    "a line is either at and to (the world) or x, y, x2, y2 (the screen)",
                ));
            }
            Kind::Line { to, width }
        }
        "text" => {
            let text: String = t
                .get::<Option<String>>("text")?
                .ok_or_else(|| bad(i, "text is missing"))?;
            let align = match t.get::<Option<String>>("align")?.as_deref() {
                None | Some("center") | Some("centre") => Align::Center,
                Some("left") => Align::Left,
                Some("right") => Align::Right,
                Some(_) => return Err(bad(i, "align is left, center or right")),
            };
            Kind::Text {
                text: text
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_TEXT)
                    .collect(),
                size: number(t, i, "size", Some(16.0), 6.0..=128.0)?,
                align,
            }
        }
        other => {
            return Err(bad(
                i,
                format!("kind {other:?} is rect, circle, line or text"),
            ));
        }
    };
    let colour = match t
        .get::<Option<String>>("colour")?
        .or(t.get::<Option<String>>("color")?)
    {
        None => [255; 4],
        Some(c) => colour(&c).ok_or_else(|| bad(i, "colour is \"#rrggbb\" or \"#rrggbbaa\""))?,
    };
    let size_at: Option<f64> = t.get("size_at")?;
    let size_at = match size_at {
        None => None,
        Some(_) => Some(number(t, i, "size_at", None, 1.0..=MAX_RANGE)?),
    };
    Ok(Shape {
        kind,
        at,
        off: (
            number(t, i, "dx", Some(0.0), -MAX_SIZE..=MAX_SIZE)?,
            number(t, i, "dy", Some(0.0), -MAX_SIZE..=MAX_SIZE)?,
        ),
        colour,
        range: number(t, i, "range", Some(DEFAULT_RANGE), 1.0..=MAX_RANGE)?,
        size_at,
    })
}

/// `draw.set(list)`: the shapes, checked. A bad one raises, naming it
/// (from 1), and nothing changes.
pub fn parse(list: &Table) -> mlua::Result<Vec<Shape>> {
    let mut out = Vec::new();
    let mut pinned = 0;
    for (i, entry) in list.sequence_values::<Value>().enumerate() {
        let i = i + 1;
        if out.len() == MAX_SHAPES {
            return Err(mlua::Error::runtime(format!(
                "draw.set: at most {MAX_SHAPES} shapes"
            )));
        }
        let Value::Table(t) = entry? else {
            return Err(bad(i, "is not a table"));
        };
        let s = shape(i, &t)?;
        if matches!(s.at, Pos::World(_)) {
            pinned += 1;
            if pinned > MAX_PINNED {
                return Err(mlua::Error::runtime(format!(
                    "draw.set: at most {MAX_PINNED} shapes pinned to the world"
                )));
            }
        }
        out.push(s);
    }
    Ok(out)
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The shapes as they are drawn this frame, in order: world ones projected
/// by `project` (a share of the screen, or None when it is not on it) and
/// left out past their range from `camera`, or all of them with no camera.
pub fn resolve(
    shapes: &[Shape],
    camera: Option<[f32; 3]>,
    mut project: impl FnMut([f32; 3]) -> Option<(f32, f32)>,
) -> Vec<Drawing> {
    let mut out = Vec::with_capacity(shapes.len());
    for s in shapes {
        let world = match s.at {
            Pos::World(p) => Some(p),
            Pos::Screen(..) => None,
        };
        let (at, scale) = match s.at {
            Pos::Screen(x, y) => ((x, y), 1.0),
            Pos::World(p) => {
                let Some(cam) = camera else { continue };
                let d = distance(p, cam);
                if d > s.range {
                    continue;
                }
                let Some(at) = project(p) else { continue };
                let scale = s.size_at.map_or(1.0, |near| {
                    (near / d.max(0.1)).clamp(*SCALE.start(), *SCALE.end())
                });
                (at, scale)
            }
        };
        let shape = match &s.kind {
            Kind::Rect {
                w,
                h,
                round,
                fill,
                width,
            } => Drawn::Rect {
                at,
                w: *w,
                h: *h,
                round: *round,
                fill: *fill,
                width: *width,
                colour: s.colour,
            },
            Kind::Circle { r, fill, width } => Drawn::Circle {
                at,
                r: *r,
                fill: *fill,
                width: *width,
                colour: s.colour,
            },
            Kind::Line { to, width } => {
                let to = match *to {
                    Pos::Screen(x, y) => (x, y),
                    Pos::World(p) => match project(p) {
                        Some(to) => to,
                        None => continue,
                    },
                };
                Drawn::Line {
                    from: at,
                    to,
                    width: *width,
                    colour: s.colour,
                }
            }
            Kind::Text { text, size, align } => Drawn::Text {
                at,
                text: text.clone(),
                size: *size,
                align: *align,
                colour: s.colour,
            },
        };
        out.push(Drawing {
            shape,
            off: s.off,
            scale,
            world,
        });
    }
    out
}

/// How many frames ahead a pinned point is drawn, in hundredths (F9
/// `sixm drawlead <frames>`). The tick projects with the camera of the
/// frame before, and the overlay shows a frame or more after that, so a
/// point drawn where it was projected trails the world while the camera
/// turns or moves; led by its own last step it may keep up. 0 by default
/// until the right lead is known (it differs with frame generation).
static LEAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn lead_frames() -> f32 {
    LEAD.load(std::sync::atomic::Ordering::Relaxed) as f32 / 100.0
}

/// F9 `sixm drawlead [frames]`: shows or sets the lead (0 to 3 frames).
pub fn lead_command<'a>(mut w: impl Iterator<Item = &'a str>) -> Result<String, String> {
    if let Some(v) = w.next() {
        let frames: f32 = v.parse().map_err(|_| "drawlead <frames, 0 to 3>")?;
        if !(0.0..=3.0).contains(&frames) {
            return Err("drawlead <frames, 0 to 3>".into());
        }
        LEAD.store(
            (frames * 100.0).round() as u32,
            std::sync::atomic::Ordering::Relaxed,
        );
    }
    Ok(format!(
        "pinned drawings are led by {:.2} frames",
        lead_frames()
    ))
}
/// A step longer than this (a share of the screen) is a cut or a jump,
/// not motion: it is not led.
const MAX_STEP: f32 = 0.15;

/// `now`, moved on by `frames` times its step from `before`.
pub fn lead(before: Option<(f32, f32)>, now: (f32, f32), frames: f32) -> (f32, f32) {
    match before {
        Some((bx, by)) if frames > 0.0 && (now.0 - bx).hypot(now.1 - by) < MAX_STEP => {
            (now.0 + (now.0 - bx) * frames, now.1 + (now.1 - by) * frames)
        }
        _ => now,
    }
}

/// Each pinned point's projection in the last frame, by its coordinates.
#[derive(Default)]
pub struct Leads {
    before: std::collections::HashMap<[u32; 3], (f32, f32)>,
    now: std::collections::HashMap<[u32; 3], (f32, f32)>,
}

impl Leads {
    /// Where to draw `p`, projected at `raw` this frame.
    pub fn place(&mut self, p: [f32; 3], raw: Option<(f32, f32)>) -> Option<(f32, f32)> {
        let key = p.map(f32::to_bits);
        let raw = raw?;
        self.now.insert(key, raw);
        Some(lead(self.before.get(&key).copied(), raw, lead_frames()))
    }

    /// The frame is done: what was projected in it is the next one's before.
    pub fn end_frame(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }
}

/// Whether a projected point is one to draw at.
fn on_screen(x: f32, y: f32) -> bool {
    x.is_finite() && y.is_finite() && (-0.5..=1.5).contains(&x) && (-0.5..=1.5).contains(&y)
}

/// A place in the world as a share of the screen, or None where it is not
/// on it (behind the camera, or the native could not be called).
pub fn project(m: &Mod, p: [f32; 3]) -> Option<(f32, f32)> {
    let (mut x, mut y) = (f32::NAN, f32::NAN);
    let seen = m
        .call(
            n::GET_SCREEN_COORD_FROM_WORLD_COORD,
            &Args::new()
                .vector(Vector3::new(p[0], p[1], p[2]))
                .ptr(&mut x)
                .ptr(&mut y),
        )
        .is_some_and(|r| r.bool());
    (seen && on_screen(x, y)).then_some((x, y))
}

/// Where the game's camera is this frame.
pub fn camera(m: &Mod) -> Option<[f32; 3]> {
    let v = larp_mod_api::script::camera::get_final_rendered_cam_coord(m)?;
    [v.x, v.y, v.z]
        .iter()
        .all(|c| c.is_finite())
        .then_some([v.x, v.y, v.z])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &str) -> mlua::Result<Vec<Shape>> {
        let lua = mlua::Lua::new();
        let list: Table = lua.load(code).eval()?;
        parse(&list)
    }

    #[test]
    fn colours_are_hex_with_an_optional_alpha() {
        assert_eq!(colour("#ff8000"), Some([255, 128, 0, 255]));
        assert_eq!(colour("00000080"), Some([0, 0, 0, 128]));
        assert_eq!(colour("#fff"), None);
        assert_eq!(colour("#gg0000"), None);
        assert_eq!(colour("#ééé"), None);
    }

    #[test]
    fn shapes_on_the_screen_and_in_the_world_parse() {
        let shapes = run(r##"return {
            {kind="rect", x=0.5, y=0.1, w=300, h=40, colour="#000000a0", round=6},
            {kind="text", x=0.5, y=0.1, text="Hello\n there", size=20, align="left"},
            {kind="circle", at={x=1, y=2, z=3}, r=10, fill=false, size_at=10, range=50},
            {kind="line", at={x=0, y=0, z=0}, to={x=0, y=10, z=0}, width=4, color="#ff0000"},
        }"##)
        .unwrap();
        assert_eq!(shapes.len(), 4);
        assert_eq!(shapes[0].at, Pos::Screen(0.5, 0.1));
        assert_eq!(shapes[0].colour, [0, 0, 0, 160]);
        assert!(
            matches!(&shapes[1].kind, Kind::Text { text, align: Align::Left, .. } if text == "Hello there")
        );
        assert_eq!(shapes[2].at, Pos::World([1.0, 2.0, 3.0]));
        assert_eq!(shapes[2].size_at, Some(10.0));
        assert_eq!(shapes[2].range, 50.0);
        assert_eq!(shapes[3].colour, [255, 0, 0, 255]);
    }

    #[test]
    fn bad_shapes_raise_and_name_the_shape() {
        for (code, word) in [
            (
                r#"return {{kind="rect", x=0, y=0, w=1, h=1}, {kind="blob", x=0, y=0}}"#,
                "shape 2",
            ),
            (r#"return {{kind="rect", x=0, y=0, h=1}}"#, "w is missing"),
            (
                r#"return {{kind="rect", x=0/0, y=0, w=1, h=1}}"#,
                "x must be",
            ),
            (
                r#"return {{kind="text", x=0, y=0, text="a", align="up"}}"#,
                "align",
            ),
            (
                r#"return {{kind="line", at={x=0,y=0,z=0}, x2=1, y2=1}}"#,
                "either",
            ),
            (r#"return {{kind="circle", at={x=0,y=0}, r=1}}"#, "at.z"),
            (
                r#"return {{kind="rect", x=0, y=0, w=1, h=1, colour="red"}}"#,
                "colour",
            ),
            (r#"return {5}"#, "not a table"),
        ] {
            let e = run(code).unwrap_err().to_string();
            assert!(e.contains(word), "{code}: {e}");
        }
    }

    #[test]
    fn there_are_limits() {
        let many = format!(
            "return {{{}}}",
            "{kind='circle', x=0, y=0, r=1},".repeat(MAX_SHAPES + 1)
        );
        assert!(run(&many).unwrap_err().to_string().contains("at most"));
        let pinned = format!(
            "return {{{}}}",
            "{kind='circle', at={x=0,y=0,z=0}, r=1},".repeat(MAX_PINNED + 1)
        );
        assert!(run(&pinned).unwrap_err().to_string().contains("pinned"));
        let long = run(&format!(
            "return {{{{kind='text', x=0, y=0, text='{}'}}}}",
            "a".repeat(500)
        ))
        .unwrap();
        assert!(matches!(&long[0].kind, Kind::Text { text, .. } if text.len() == MAX_TEXT));
    }

    #[test]
    fn world_shapes_follow_the_projection_range_and_distance() {
        let shapes = run(r#"return {
            {kind="rect", x=0.1, y=0.1, w=10, h=10},
            {kind="circle", at={x=0, y=10, z=0}, r=10, size_at=5},
            {kind="circle", at={x=0, y=500, z=0}, r=10},
            {kind="circle", at={x=0, y=-10, z=0}, r=10},
            {kind="line", at={x=0, y=10, z=0}, to={x=0, y=-10, z=0}},
        }"#)
        .unwrap();
        // Only what is ahead (y > 0) is on the screen.
        let project = |p: [f32; 3]| (p[1] > 0.0).then_some((0.5, 0.5));
        let drawn = resolve(&shapes, Some([0.0; 3]), project);
        assert_eq!(drawn.len(), 2, "{drawn:?}");
        assert_eq!(drawn[0].scale, 1.0);
        assert!((drawn[1].scale - 0.5).abs() < 1e-6);
        assert!(matches!(
            drawn[1].shape,
            Drawn::Circle { at: (0.5, 0.5), .. }
        ));
        // No camera: only the screen's shapes.
        assert_eq!(resolve(&shapes, None, project).len(), 1);
    }

    /// The demo shipped to authors draws only shapes that parse, with and
    /// without a sign, and clears on a second `/drawdemo`.
    #[test]
    fn the_draw_demo_parses() {
        let lua = mlua::Lua::new();
        let sets = std::rc::Rc::new(std::cell::RefCell::new(Vec::<Option<usize>>::new()));
        let seen = sets.clone();
        let draw = lua.create_table().unwrap();
        let set = lua
            .create_function(move |_, list: Option<Table>| {
                seen.borrow_mut().push(match list {
                    Some(t) => Some(parse(&t)?.len()),
                    None => None,
                });
                Ok(true)
            })
            .unwrap();
        draw.set("set", set).unwrap();
        lua.globals().set("draw", draw).unwrap();
        lua.load(
            r#"
            local commands = {}
            function register_command(name, fn) commands[name] = fn end
            function now() return 3 end
            function me() return {id = 1, name = "Ann"} end
            function player(id) return {id = id, name = "Ann", pos = {x = 1, y = 2, z = 3}} end
            function set_interval() return 1 end
            function clear_timer() end
            function on() end
            ui = {notify = function() end}
            DEMO_COMMANDS = commands
            "#,
        )
        .exec()
        .unwrap();
        lua.load(include_str!("../../../examples/draw_demo/client.luau"))
            .exec()
            .unwrap();
        let run: mlua::Function = lua.load("return DEMO_COMMANDS.drawdemo").eval().unwrap();
        run.call::<()>((1, lua.create_sequence_from(Vec::<String>::new()).unwrap()))
            .unwrap();
        run.call::<()>((1, lua.create_sequence_from(Vec::<String>::new()).unwrap()))
            .unwrap();
        assert_eq!(*sets.borrow(), vec![Some(11), None]);
    }

    #[test]
    fn a_moving_point_is_led_by_its_last_step() {
        assert_eq!(lead(None, (0.5, 0.5), 1.0), (0.5, 0.5));
        let (x, y) = lead(Some((0.48, 0.5)), (0.5, 0.5), 1.0);
        assert!((x - 0.52).abs() < 1e-6 && (y - 0.5).abs() < 1e-6);
        let (x, _) = lead(Some((0.48, 0.5)), (0.5, 0.5), 0.5);
        assert!((x - 0.51).abs() < 1e-6);
        assert_eq!(lead(Some((0.48, 0.5)), (0.5, 0.5), 0.0), (0.5, 0.5));
        // A cut is not motion.
        assert_eq!(lead(Some((0.1, 0.5)), (0.5, 0.5), 1.0), (0.5, 0.5));
        // By default nothing is led.
        let mut leads = Leads::default();
        let p = [1.0, 2.0, 3.0];
        assert_eq!(leads.place(p, Some((0.4, 0.4))), Some((0.4, 0.4)));
        leads.end_frame();
        assert_eq!(leads.place(p, Some((0.42, 0.4))), Some((0.42, 0.4)));
        assert_eq!(leads.place([0.0; 3], None), None);
        // Gone for a frame: no lead from long ago.
        leads.end_frame();
        leads.end_frame();
        assert_eq!(leads.place(p, Some((0.5, 0.4))), Some((0.5, 0.4)));
    }

    #[test]
    fn projections_off_the_screen_are_not_drawn_at() {
        assert!(on_screen(0.5, 0.5) && on_screen(-0.2, 1.2));
        assert!(!on_screen(f32::NAN, 0.5) && !on_screen(3.0, 0.5));
    }
}
