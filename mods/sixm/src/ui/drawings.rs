//! The resources' own drawings (`draw.set`), painted with egui under
//! everything else sixm draws: rectangles, circles, lines and text, each
//! where [`crate::script_draw`] placed it this frame.

use sixm_egui::egui::{self, Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, pos2, vec2};

/// Where text sits against its point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// One shape to draw this frame. Points are shares of the screen (0 to 1
/// across and down); sizes are in egui points, so they follow the
/// interface's size setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn {
    /// Centred on `at`.
    Rect {
        at: (f32, f32),
        w: f32,
        h: f32,
        round: f32,
        fill: bool,
        width: f32,
        colour: [u8; 4],
    },
    Circle {
        at: (f32, f32),
        r: f32,
        fill: bool,
        width: f32,
        colour: [u8; 4],
    },
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        colour: [u8; 4],
    },
    Text {
        at: (f32, f32),
        text: String,
        size: f32,
        align: Align,
        colour: [u8; 4],
    },
}

fn colour([r, g, b, a]: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// A shape as placed this frame: moved by `off` (points) from its point,
/// and every size and the offset multiplied by `scale` (1 on the screen;
/// smaller farther away for a world shape with `size_at`).
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub shape: Drawn,
    pub off: (f32, f32),
    pub scale: f32,
    /// The place in the world its point was projected from, for a shape
    /// pinned to one: each present moves it to where that place is then.
    pub world: Option<[f32; 3]>,
}

fn place(screen: Rect, (x, y): (f32, f32), off: egui::Vec2) -> Pos2 {
    pos2(
        screen.left() + x * screen.width(),
        screen.top() + y * screen.height(),
    ) + off
}

/// The rectangle a [`Drawn::Rect`] covers on `screen`.
fn rect_on(screen: Rect, at: (f32, f32), off: egui::Vec2, w: f32, h: f32) -> Rect {
    Rect::from_center_size(place(screen, at, off), vec2(w, h))
}

/// The shapes that make up `d` on `screen`; `painter` lays out text.
fn shapes(painter: &egui::Painter, screen: Rect, d: &Drawing) -> Vec<Shape> {
    let s = d.scale;
    let off = vec2(d.off.0, d.off.1) * s;
    match &d.shape {
        Drawn::Rect {
            at,
            w,
            h,
            round,
            fill,
            width,
            colour: c,
        } => {
            let r = rect_on(screen, *at, off, w * s, h * s);
            vec![if *fill {
                Shape::rect_filled(r, round * s, colour(*c))
            } else {
                Shape::rect_stroke(
                    r,
                    round * s,
                    Stroke::new(width * s, colour(*c)),
                    egui::StrokeKind::Inside,
                )
            }]
        }
        Drawn::Circle {
            at,
            r,
            fill,
            width,
            colour: c,
        } => {
            let centre = place(screen, *at, off);
            vec![if *fill {
                Shape::circle_filled(centre, r * s, colour(*c))
            } else {
                Shape::circle_stroke(centre, r * s, Stroke::new(width * s, colour(*c)))
            }]
        }
        Drawn::Line {
            from,
            to,
            width,
            colour: c,
        } => vec![Shape::line_segment(
            [place(screen, *from, off), place(screen, *to, off)],
            Stroke::new(width * s, colour(*c)),
        )],
        Drawn::Text {
            at,
            text,
            size,
            align,
            colour: c,
        } => {
            let anchor = match align {
                Align::Left => Align2::LEFT_CENTER,
                Align::Center => Align2::CENTER_CENTER,
                Align::Right => Align2::RIGHT_CENTER,
            };
            let font = FontId::proportional((size * s).max(4.0));
            let galley = painter.layout_no_wrap(text.clone(), font, colour(*c));
            let rect = anchor.anchor_size(place(screen, *at, off), galley.size());
            vec![Shape::galley(rect.min, galley, colour(*c))]
        }
    }
}

/// Draws the screen's shapes of `list` in order (later over earlier),
/// under nameplates, panels and the race HUD. Those pinned to the world
/// are [`pinned`]'s.
pub fn paint(ui: &egui::Ui, list: &[Drawing]) {
    if list.iter().all(|d| d.world.is_some()) {
        return;
    }
    let screen = ui.max_rect();
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("sixm-drawings"),
    ));
    for d in list.iter().filter(|d| d.world.is_none()) {
        painter.extend(shapes(&painter, screen, d));
    }
}

/// A shape pinned to the world, laid out: its shapes, its place, and where
/// on the screen (a share) that place was when they were laid out.
pub struct Pinned {
    pub shapes: Vec<Shape>,
    pub world: [f32; 3],
    pub at: (f32, f32),
}

/// The shapes of `list` pinned to the world, in order, each to be a
/// primitive of its own (moved at each present by `sixm_egui`).
pub fn pinned(ui: &egui::Ui, list: &[Drawing]) -> Vec<Pinned> {
    let screen = ui.max_rect();
    let painter = ui.painter();
    list.iter()
        .filter_map(|d| {
            let world = d.world?;
            let at = match d.shape {
                Drawn::Rect { at, .. } | Drawn::Circle { at, .. } | Drawn::Text { at, .. } => at,
                Drawn::Line { from, .. } => from,
            };
            Some(Pinned {
                shapes: shapes(painter, screen, d),
                world,
                at,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1920.0, 1080.0));

    #[test]
    fn a_rect_is_centred_on_its_share_of_the_screen() {
        let r = rect_on(SCREEN, (0.5, 0.25), egui::Vec2::ZERO, 200.0, 100.0);
        assert_eq!(r.center(), pos2(960.0, 270.0));
        assert_eq!(r.size(), vec2(200.0, 100.0));
        let moved = rect_on(SCREEN, (0.5, 0.25), vec2(10.0, -20.0), 200.0, 100.0);
        assert_eq!(moved.center(), pos2(970.0, 250.0));
    }

    #[test]
    fn every_kind_paints() {
        let ctx = egui::Context::default();
        let list = [
            Drawn::Rect {
                at: (0.5, 0.5),
                w: 10.0,
                h: 10.0,
                round: 2.0,
                fill: true,
                width: 2.0,
                colour: [255; 4],
            },
            Drawn::Rect {
                at: (0.5, 0.5),
                w: 10.0,
                h: 10.0,
                round: 0.0,
                fill: false,
                width: 2.0,
                colour: [255; 4],
            },
            Drawn::Circle {
                at: (0.2, 0.2),
                r: 5.0,
                fill: false,
                width: 1.0,
                colour: [255; 4],
            },
            Drawn::Line {
                from: (0.0, 0.0),
                to: (1.0, 1.0),
                width: 3.0,
                colour: [255; 4],
            },
            Drawn::Text {
                at: (0.5, 0.1),
                text: "Hi".into(),
                size: 16.0,
                align: Align::Right,
                colour: [255; 4],
            },
        ]
        .map(|shape| Drawing {
            shape,
            off: (4.0, -4.0),
            scale: 0.5,
            world: None,
        });
        let mut pins = 0;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint(ui, &list);
            let mut world = list.clone();
            world[0].world = Some([1.0, 2.0, 3.0]);
            world[4].world = Some([1.0, 2.0, 3.0]);
            let p = pinned(ui, &world);
            pins = p.len();
            assert_eq!(p[0].at, (0.5, 0.5));
            assert_eq!(p[1].at, (0.5, 0.1));
            assert!(p.iter().all(|p| !p.shapes.is_empty()));
        });
        output.textures_delta.clear();
        assert_eq!(pins, 2);
        assert!(output.shapes.len() >= list.len(), "{}", output.shapes.len());
    }

    #[test]
    fn colours_keep_their_alpha() {
        assert_eq!(colour([255, 0, 0, 255]), Color32::RED);
        assert_eq!(colour([0, 0, 0, 0]).a(), 0);
    }
}
