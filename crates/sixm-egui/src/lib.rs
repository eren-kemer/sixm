//! egui drawn into the game's own frames.
//!
//! The mod has no window or graphics device of its own, so this hooks the
//! swap chain's presents ([`hook`]) and draws the last interface it was
//! handed with a small D3D12 painter ([`paint`]). The interface is built
//! and tessellated on the game's thread ([`submit`]); the present only
//! draws triangles.
//!
//! The mod is reloaded while the game runs, so everything hooked here is
//! put back by [`uninstall`].
//!
//! The way a mod that arrives after the swap chain was made finds its
//! presents and its queue (a swap chain of our own for the vtable, then the
//! queue from the chain or from the next lists executed) follows
//! GotTwoApples' `gottwoapples-hookhub/src/present_host.rs` by TideOPL
//! (GPL-3.0-or-later).

#[cfg(windows)]
mod hook;
#[cfg(windows)]
mod paint;

pub use egui;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

/// One interface to draw until the next is handed over.
pub struct Frame {
    pub primitives: Vec<egui::ClippedPrimitive>,
    pub textures: egui::TexturesDelta,
    pub pixels_per_point: f32,
    /// Primitives pinned to a place in the world, moved at each present to
    /// where the [`Projector`] puts that place in the frame presented.
    pub pins: Vec<Pin>,
}

/// One primitive pinned to the world: `primitive` (an index into
/// [`Frame::primitives`]) was laid out with `world` at `at`, a share of the
/// screen across and down. Each present moves it by however far `world`
/// is from there in the frame being presented, and leaves it out where
/// that place is not on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    pub primitive: usize,
    pub world: [f32; 3],
    pub at: (f32, f32),
}

/// Where a place in the world is in the frame being presented, as a share
/// of the screen; None where it is not on it. Called on the presenting
/// thread, so it must not call into the game.
pub type Projector = fn([f32; 3]) -> Option<(f32, f32)>;

pub(crate) static PROJECTOR: Mutex<Option<Projector>> = Mutex::new(None);

/// Sets (or, with None, takes away) the [`Projector`] the presents move
/// pinned primitives with. Without one they stay where they were laid out.
pub fn set_projector(projector: Option<Projector>) {
    *PROJECTOR.lock().unwrap_or_else(|e| e.into_inner()) = projector;
}

/// How far, in points, each primitive moves in this frame: `None` for one
/// to leave out, (0, 0) for one that is not pinned. `screen` is the frame's
/// size in points.
pub fn moves(count: usize, pins: &[Pin], screen: (f32, f32), project: Option<Projector>) -> Vec<Option<(f32, f32)>> {
    let mut out = vec![Some((0.0, 0.0)); count];
    let Some(project) = project else { return out };
    for pin in pins {
        let Some(slot) = out.get_mut(pin.primitive) else { continue };
        *slot = project(pin.world).map(|(x, y)| ((x - pin.at.0) * screen.0, (y - pin.at.1) * screen.1));
    }
    out
}

pub(crate) struct Pending {
    pub primitives: std::sync::Arc<Vec<egui::ClippedPrimitive>>,
    pub pins: std::sync::Arc<Vec<Pin>>,
    pub pixels_per_point: f32,
    /// Texture changes not yet taken by the painter, oldest first.
    pub textures: Vec<egui::TexturesDelta>,
}

pub(crate) static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
/// Something is to be drawn: read by every present, so kept apart from the lock.
pub(crate) static SHOWN: AtomicBool = AtomicBool::new(false);
pub(crate) static DRAWN: AtomicU64 = AtomicU64::new(0);
pub(crate) static WIDTH: AtomicU32 = AtomicU32::new(0);
pub(crate) static HEIGHT: AtomicU32 = AtomicU32::new(0);
pub(crate) static WINDOW: AtomicUsize = AtomicUsize::new(0);
pub(crate) static ERROR: Mutex<Option<String>> = Mutex::new(None);
/// Presents drawn into, and the time they took on the present's thread.
pub(crate) static TIMED: AtomicU64 = AtomicU64::new(0);
pub(crate) static NANOS: AtomicU64 = AtomicU64::new(0);
/// Textures (or parts of them) sent to the GPU, and their bytes.
pub(crate) static SENT: AtomicU64 = AtomicU64::new(0);
pub(crate) static SENT_BYTES: AtomicU64 = AtomicU64::new(0);

/// What drawing has cost since [`install`]: take two and subtract.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Presents drawn into.
    pub frames: u64,
    /// Their time on the present's thread, in all.
    pub nanos: u64,
    /// Textures, or the changed parts of them, sent to the GPU.
    pub sent: u64,
    pub sent_bytes: u64,
}

impl Stats {
    /// What `self` has more than `before`.
    pub fn since(self, before: Stats) -> Stats {
        Stats {
            frames: self.frames.saturating_sub(before.frames),
            nanos: self.nanos.saturating_sub(before.nanos),
            sent: self.sent.saturating_sub(before.sent),
            sent_bytes: self.sent_bytes.saturating_sub(before.sent_bytes),
        }
    }
}

pub fn stats() -> Stats {
    Stats {
        frames: TIMED.load(Ordering::Relaxed),
        nanos: NANOS.load(Ordering::Relaxed),
        sent: SENT.load(Ordering::Relaxed),
        sent_bytes: SENT_BYTES.load(Ordering::Relaxed),
    }
}

pub(crate) fn fail(why: String) {
    let mut error = ERROR.lock().unwrap_or_else(|e| e.into_inner());
    if error.is_none() {
        *error = Some(why);
    }
}

/// What the drawing layer has seen so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The presents are hooked.
    pub hooked: bool,
    /// Frames drawn into since [`install`].
    pub drawn: u64,
    /// The frame's size in pixels, once a present was seen.
    pub size: Option<(u32, u32)>,
    /// The game's window (an `HWND`), once a present was seen.
    pub window: usize,
    /// The first thing that went wrong.
    pub error: Option<String>,
}

pub fn status() -> Status {
    let (w, h) = (
        WIDTH.load(Ordering::Relaxed),
        HEIGHT.load(Ordering::Relaxed),
    );
    Status {
        hooked: installed(),
        drawn: DRAWN.load(Ordering::Relaxed),
        size: (w > 0 && h > 0).then_some((w, h)),
        window: WINDOW.load(Ordering::Relaxed),
        error: ERROR.lock().unwrap_or_else(|e| e.into_inner()).clone(),
    }
}

/// Hooks the presents. Safe to call again.
pub fn install() -> Result<(), String> {
    #[cfg(windows)]
    {
        hook::install().inspect_err(|e| fail(e.clone()))
    }
    #[cfg(not(windows))]
    {
        Err("sixm-egui draws on Windows only".into())
    }
}

pub fn installed() -> bool {
    #[cfg(windows)]
    {
        hook::installed()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Puts back what [`install`] hooked and frees what the painter made. Call
/// before the mod is unloaded.
pub fn uninstall() {
    SHOWN.store(false, Ordering::Release);
    #[cfg(windows)]
    hook::uninstall();
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Hands over the interface to draw from the next present on.
pub fn submit(frame: Frame) {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let mut textures = pending.take().map(|p| p.textures).unwrap_or_default();
    if !frame.textures.is_empty() {
        textures.push(frame.textures);
    }
    let shown = !frame.primitives.is_empty();
    *pending = Some(Pending {
        primitives: std::sync::Arc::new(frame.primitives),
        pins: std::sync::Arc::new(frame.pins),
        pixels_per_point: frame.pixels_per_point,
        textures,
    });
    SHOWN.store(shown, Ordering::Release);
}

/// Draws nothing from the next present on. Texture changes handed over are kept.
pub fn hide() {
    if !SHOWN.swap(false, Ordering::AcqRel) {
        return;
    }
    if let Some(p) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        p.primitives = std::sync::Arc::new(Vec::new());
        p.pins = std::sync::Arc::new(Vec::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ahead(p: [f32; 3]) -> Option<(f32, f32)> {
        (p[1] > 0.0).then_some((0.6, 0.5))
    }

    #[test]
    fn pinned_primitives_move_to_the_presented_place() {
        let pins = [
            Pin { primitive: 1, world: [0.0, 5.0, 0.0], at: (0.5, 0.5) },
            Pin { primitive: 2, world: [0.0, -5.0, 0.0], at: (0.5, 0.5) },
            Pin { primitive: 9, world: [0.0, 5.0, 0.0], at: (0.5, 0.5) },
        ];
        let m = moves(3, &pins, (1000.0, 500.0), Some(ahead));
        assert_eq!(m[0], Some((0.0, 0.0)));
        let (dx, dy) = m[1].unwrap();
        assert!((dx - 100.0).abs() < 1e-3 && dy.abs() < 1e-3);
        assert_eq!(m[2], None);
        // No projector: all stay.
        assert!(moves(3, &pins, (1000.0, 500.0), None).iter().all(|m| *m == Some((0.0, 0.0))));
    }
}
