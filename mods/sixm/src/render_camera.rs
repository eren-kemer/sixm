//! The camera of the frame being drawn, read from the title's viewport
//! records (`g_frame_viewports_q`, as `larp_game::hooks::Viewports` has
//! them), so that each present can put shapes pinned to the world where
//! their places are in the frame it shows ([`sixm_egui::set_projector`]).
//!
//! A resource's tick projects with `GET_SCREEN_COORD_FROM_WORLD_COORD`,
//! from the camera of a frame already drawn; the overlay is shown a frame
//! or more later, so a shape placed then trails the world while the camera
//! turns. The record the drawing threads use is the frame presented.
//!
//! The offsets are one build's (BLAKE3 b99f876b..., checked against
//! larp_game in the tests), used only once [`crate::pool::title`] found
//! that build. Every read goes through `ReadProcessMemory`
//! ([`crate::pool::copy`]), which fails on a bad address instead of
//! faulting; nothing is written.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The records, and the size of one.
const VIEWPORTS: usize = 0xA94_BBB0;
const RECORD: usize = 0x730;
/// The dword that picks the record the drawing threads use.
const DRAW_INDEX: usize = 0xA21_0D14;
/// In a record: the camera (16 floats: the rows right, up, back and
/// position) and near, far, vertical field of view (degrees) and aspect.
const CAMERA: usize = 0xC0;
const PERSPECTIVE: usize = 0x6D0;
/// More records than the title keeps (it swaps two).
const MOST_RECORDS: usize = 64;

static TITLE: AtomicUsize = AtomicUsize::new(0);

/// Hands the projector to the overlay once the title is found; again is
/// nothing.
pub fn start() {
    if TITLE.load(Ordering::Relaxed) != 0 {
        return;
    }
    if let Some(title) = crate::pool::title() {
        TITLE.store(title, Ordering::Relaxed);
        sixm_egui::set_projector(Some(project));
    }
}

/// Before unloading: the overlay projects no more.
pub fn stop() {
    sixm_egui::set_projector(None);
    TITLE.store(0, Ordering::Relaxed);
}

fn floats<const N: usize>(at: usize) -> Option<[f32; N]> {
    let mut bytes = vec![0u8; N * 4];
    if !crate::pool::copy(at, &mut bytes) {
        return None;
    }
    let mut out = [0.0; N];
    for (f, b) in out.iter_mut().zip(bytes.chunks_exact(4)) {
        *f = f32::from_le_bytes(b.try_into().ok()?);
    }
    Some(out)
}

/// The camera and perspective of the frame being drawn.
pub fn now() -> Option<([f32; 16], [f32; 4])> {
    let title = TITLE.load(Ordering::Relaxed);
    if title == 0 {
        return None;
    }
    let mut index = [0u8; 4];
    if !crate::pool::copy(title + DRAW_INDEX, &mut index) {
        return None;
    }
    let i = u32::from_le_bytes(index) as usize;
    if i >= MOST_RECORDS {
        return None;
    }
    let record = title + VIEWPORTS + i * RECORD;
    Some((floats(record + CAMERA)?, floats(record + PERSPECTIVE)?))
}

/// Where `p` is on the screen (a share across and down) through `camera`
/// and `perspective`; None behind the near plane, far off the screen or
/// for a record that makes no sense.
pub fn through(camera: &[f32; 16], perspective: &[f32; 4], p: [f32; 3]) -> Option<(f32, f32)> {
    let row = |r: usize| [camera[r * 4], camera[r * 4 + 1], camera[r * 4 + 2]];
    let (right, up, back, at) = (row(0), row(1), row(2), row(3));
    let d = [p[0] - at[0], p[1] - at[1], p[2] - at[2]];
    let dot = |a: [f32; 3]| a[0] * d[0] + a[1] * d[1] + a[2] * d[2];
    let [near, _far, fov, aspect] = *perspective;
    let ahead = -dot(back);
    if !(fov > 1.0 && fov < 179.0 && aspect > 0.1 && aspect < 10.0) || !near.is_finite() {
        return None;
    }
    if ahead <= near.max(0.01) {
        return None;
    }
    let half = (fov.to_radians() / 2.0).tan();
    let x = 0.5 + 0.5 * dot(right) / (ahead * half * aspect);
    let y = 0.5 - 0.5 * dot(up) / (ahead * half);
    (x.is_finite() && y.is_finite() && (-0.5..=1.5).contains(&x) && (-0.5..=1.5).contains(&y))
        .then_some((x, y))
}

/// The overlay's projector: called at each present, on its thread.
fn project(p: [f32; 3]) -> Option<(f32, f32)> {
    let (camera, perspective) = now()?;
    through(&camera, &perspective, p)
}

/// F9 `sixm drawcam`: the camera of the frame being drawn, and where a place
/// 3 m ahead of it is through it and through the game's own native, which
/// should agree (the native's camera is a frame older).
pub fn command(m: &larp_mod_api::Mod) -> Result<String, String> {
    start();
    let (camera, perspective) = now().ok_or("the frame's camera can't be read (another build?)")?;
    let at = [camera[12], camera[13], camera[14]];
    let ahead = [
        at[0] - camera[8] * 3.0,
        at[1] - camera[9] * 3.0,
        at[2] - camera[10] * 3.0 + 0.5,
    ];
    Ok(format!(
        "camera ({:.2}, {:.2}, {:.2}) fov {:.2} aspect {:.3}\n3 m ahead: record {:?}, native {:?}",
        at[0],
        at[1],
        at[2],
        perspective[2],
        perspective[3],
        through(&camera, &perspective, ahead),
        crate::script_draw::project(m, ahead),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looking north (+y) from the origin: right +x, up +z, back -y.
    const NORTH: [f32; 16] = [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, -1.0, 0.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    const LENS: [f32; 4] = [0.1, 1000.0, 90.0, 2.0];

    #[test]
    fn places_ahead_project_and_behind_do_not() {
        let (x, y) = through(&NORTH, &LENS, [0.0, 10.0, 0.0]).unwrap();
        assert!((x - 0.5).abs() < 1e-6 && (y - 0.5).abs() < 1e-6);
        // 45 degrees up is the top edge (vertical field 90).
        let (_, y) = through(&NORTH, &LENS, [0.0, 10.0, 10.0]).unwrap();
        assert!(y.abs() < 1e-5, "{y}");
        // Right by the aspect: the right edge.
        let (x, _) = through(&NORTH, &LENS, [20.0, 10.0, 0.0]).unwrap();
        assert!((x - 1.0).abs() < 1e-5, "{x}");
        assert_eq!(through(&NORTH, &LENS, [0.0, -10.0, 0.0]), None);
        assert_eq!(
            through(&NORTH, &[0.1, 1000.0, f32::NAN, 2.0], [0.0, 10.0, 0.0]),
            None
        );
    }

    #[test]
    fn offsets_are_larp_games() {
        const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
        let v = larp_game::hooks::hooks(BUILD)
            .and_then(|h| h.viewports)
            .unwrap();
        assert_eq!(
            (v.table, v.record, v.index[1], v.camera, v.perspective),
            (VIEWPORTS, RECORD, DRAW_INDEX, CAMERA, PERSPECTIVE)
        );
    }
}
