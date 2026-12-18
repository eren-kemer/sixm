//! Who holds each texture's override: a resource, the F9 console or the
//! pick. Every paint and every give-back goes through one [`Book`], so one
//! holder's cleanup never takes away a newer holder's picture, a request
//! that fails part way puts back what was there, and a give-back the runner
//! failed is kept and tried again.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A texture by the runner's id: its store's path hash and its index there.
pub(crate) type Id = (u32, u32);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Holder {
    Console,
    Pick,
    Resource(String),
}

/// The runner's override exports, as the book uses them.
pub(crate) trait Runner {
    /// Paints all of `ids` with one picture, or none of them: the textures
    /// painted now, below 0 when refused.
    fn replace(&mut self, ids: &[Id], width: u32, height: u32, rgba: &[u8]) -> Result<i32, String>;
    /// Takes the overrides of `ids` away: how many had one.
    fn clear(&mut self, ids: &[Id]) -> Result<i32, String>;
}

/// RGBA rows, `width` x `height`. The book keeps each held texture's
/// picture, so a failed request can paint it back.
pub(crate) struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// One picture and the textures it goes on.
pub(crate) struct Paint {
    pub ids: Vec<Id>,
    pub picture: Arc<Picture>,
}

/// How long the book waits between tries of an owed give-back on its own.
const RETRY: Duration = Duration::from_secs(1);

#[derive(Default)]
pub(crate) struct Book {
    held: HashMap<Id, (Holder, Arc<Picture>)>,
    /// Give-backs the runner failed, by the holder that asked: tried again
    /// by [`Book::retry`] and before every later paint or give-back.
    owed: HashMap<Id, Holder>,
    /// When `retry` tries the owed give-backs next.
    next_try: Option<Instant>,
}

impl Book {
    pub(crate) fn holder(&self, id: Id) -> Option<&Holder> {
        self.held.get(&id).map(|(h, _)| h)
    }

    /// What `who` holds, sorted.
    pub(crate) fn held_by(&self, who: &Holder) -> Vec<Id> {
        let mut ids: Vec<Id> = self
            .held
            .iter()
            .filter(|(_, (h, _))| h == who)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// Tries the owed give-backs again. An id someone painted since is no
    /// longer owed (paint takes it out).
    fn settle(&mut self, r: &mut dyn Runner) {
        if self.owed.is_empty() {
            return;
        }
        let ids: Vec<Id> = self.owed.keys().copied().collect();
        if r.clear(&ids).is_ok_and(|n| n >= 0) {
            self.owed.clear();
            self.next_try = None;
        }
    }

    /// Tries the owed give-backs again, at most once a [`RETRY`]: called
    /// every frame, so a failed give-back (a stopped resource's) is not
    /// left until someone paints or clears again.
    pub(crate) fn retry(&mut self, r: &mut dyn Runner, now: Instant) {
        if self.owed.is_empty() || self.next_try.is_some_and(|t| now < t) {
            return;
        }
        self.next_try = Some(now + RETRY);
        self.settle(r);
    }

    /// Paints for `who`, one runner call per picture. A texture another
    /// holder has is taken over, except by the pick, which leaves it. If a
    /// later picture fails, what this call painted is put back as it was
    /// (the earlier holder's picture, or none) and the error says so. The
    /// textures painted now.
    pub(crate) fn paint(
        &mut self,
        r: &mut dyn Runner,
        who: &Holder,
        paints: &[Paint],
    ) -> Result<i32, String> {
        self.settle(r);
        // What each texture this call painted had before it, first touch.
        let mut before: Vec<(Id, Option<(Holder, Arc<Picture>)>)> = Vec::new();
        let mut painted = 0;
        for p in paints {
            let ids: Vec<Id> = p
                .ids
                .iter()
                .copied()
                .filter(|id| {
                    *who != Holder::Pick || matches!(self.holder(*id), None | Some(Holder::Pick))
                })
                .collect();
            if ids.is_empty() {
                continue;
            }
            let pic = &p.picture;
            let why = match r.replace(&ids, pic.width, pic.height, &pic.rgba) {
                Ok(n) if n >= 0 => {
                    for id in &ids {
                        self.owed.remove(id);
                        let old = self.held.insert(*id, (who.clone(), pic.clone()));
                        if !before.iter().any(|(b, _)| b == id) {
                            before.push((*id, old));
                        }
                    }
                    painted += n;
                    continue;
                }
                Ok(n) => format!("the runner refused {} ({n})", list(&ids)),
                Err(why) => why,
            };
            if before.is_empty() {
                return Err(why);
            }
            let n = before.len();
            return Err(match self.undo(r, who, before) {
                0 => format!("{why}; the {n} texture(s) this call had painted are put back"),
                lost => format!(
                    "{why}; the {n} texture(s) this call had painted are put back, but {lost} earlier picture(s) could not be and are cleared"
                ),
            });
        }
        Ok(painted)
    }

    /// Puts back what `who` painted over in a failed call: the earlier
    /// holder's picture, or none. The pick's colours are not put back (the
    /// pick no longer follows a texture someone took). How many earlier
    /// pictures the runner refused; those are cleared.
    fn undo(
        &mut self,
        r: &mut dyn Runner,
        who: &Holder,
        before: Vec<(Id, Option<(Holder, Arc<Picture>)>)>,
    ) -> usize {
        let mut clear: Vec<Id> = Vec::new();
        // The earlier pictures, one runner call each.
        let mut back: Vec<(Holder, Arc<Picture>, Vec<Id>)> = Vec::new();
        for (id, old) in before {
            match old {
                None | Some((Holder::Pick, _)) => clear.push(id),
                Some((h, pic)) => match back
                    .iter_mut()
                    .find(|(bh, bp, _)| *bh == h && Arc::ptr_eq(bp, &pic))
                {
                    Some((_, _, ids)) => ids.push(id),
                    None => back.push((h, pic, vec![id])),
                },
            }
        }
        let mut lost = 0;
        for (h, pic, ids) in back {
            if r.replace(&ids, pic.width, pic.height, &pic.rgba)
                .is_ok_and(|n| n >= 0)
            {
                for id in ids {
                    self.held.insert(id, (h.clone(), pic.clone()));
                }
            } else {
                lost += ids.len();
                clear.extend(ids);
            }
        }
        let _ = self.give_back(r, &clear, Some(who));
        lost
    }

    /// Gives back those of `ids` that `who` holds; with no `who` (the F9
    /// console's clear), whoever holds them. How many had an override. A
    /// give-back the runner fails is owed, and tried again later.
    pub(crate) fn give_back(
        &mut self,
        r: &mut dyn Runner,
        ids: &[Id],
        who: Option<&Holder>,
    ) -> Result<usize, String> {
        self.settle(r);
        let mine: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|id| match (self.holder(*id), who) {
                (Some(h), Some(w)) => h == w,
                (_, None) => true,
                (None, Some(_)) => false,
            })
            .collect();
        if mine.is_empty() {
            return Ok(0);
        }
        let asked: Vec<(Id, Holder)> = mine
            .iter()
            .map(|id| {
                (
                    *id,
                    self.held
                        .remove(id)
                        .map(|(h, _)| h)
                        .or_else(|| who.cloned())
                        .unwrap_or(Holder::Console),
                )
            })
            .collect();
        let why = match r.clear(&mine) {
            Ok(n) if n >= 0 => return Ok(n as usize),
            Ok(n) => format!("the runner refused to give back {} ({n})", list(&mine)),
            Err(why) => why,
        };
        self.owed.extend(asked);
        Err(format!("{why} (tried again within a second)"))
    }

    #[cfg(test)]
    fn owed(&self) -> usize {
        self.owed.len()
    }
}

fn list(ids: &[Id]) -> String {
    let mut s: Vec<String> = ids
        .iter()
        .take(4)
        .map(|(p, i)| format!("{p:08x}:{i}"))
        .collect();
    if ids.len() > 4 {
        s.push(format!("and {} more", ids.len() - 4));
    }
    s.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A runner that keeps what is painted (by the picture's first byte),
    /// and fails when told to.
    #[derive(Default)]
    struct Fake {
        painted: HashMap<Id, u8>,
        fail_replace_after: Option<usize>,
        fail_clear: bool,
        replaces: usize,
        clears: usize,
    }
    impl Runner for Fake {
        fn replace(&mut self, ids: &[Id], _: u32, _: u32, rgba: &[u8]) -> Result<i32, String> {
            if self.fail_replace_after.is_some_and(|k| self.replaces >= k) {
                return Ok(-1);
            }
            self.replaces += 1;
            for id in ids {
                self.painted.insert(*id, rgba[0]);
            }
            Ok(ids.len() as i32)
        }
        fn clear(&mut self, ids: &[Id]) -> Result<i32, String> {
            self.clears += 1;
            if self.fail_clear {
                return Err("no runner".into());
            }
            Ok(ids
                .iter()
                .filter(|id| self.painted.remove(id).is_some())
                .count() as i32)
        }
    }

    const X: Id = (1, 1);
    const Y: Id = (1, 2);

    fn pic(colour: u8) -> Arc<Picture> {
        Arc::new(Picture {
            width: 1,
            height: 1,
            rgba: vec![colour, 0, 0, 255],
        })
    }
    fn with(colour: u8, ids: &[Id]) -> Paint {
        Paint {
            ids: ids.to_vec(),
            picture: pic(colour),
        }
    }
    fn on(ids: &[Id]) -> Vec<Paint> {
        vec![with(1, ids)]
    }
    fn res(name: &str) -> Holder {
        Holder::Resource(name.into())
    }

    #[test]
    fn a_stopping_resource_leaves_a_newer_picture() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &on(&[X])).unwrap();
        b.paint(&mut r, &Holder::Console, &on(&[X])).unwrap();
        let a = b.held_by(&res("a"));
        assert_eq!(b.give_back(&mut r, &a, Some(&res("a"))), Ok(0));
        assert!(r.painted.contains_key(&X), "the console's picture stays");
        assert_eq!(b.holder(X), Some(&Holder::Console));
        // Another resource can't clear it either; the console can.
        assert_eq!(b.give_back(&mut r, &[X], Some(&res("b"))), Ok(0));
        assert_eq!(b.give_back(&mut r, &[X], None), Ok(1));
        assert!(r.painted.is_empty() && b.holder(X).is_none());
    }

    #[test]
    fn a_failed_give_back_is_kept_and_tried_again() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &on(&[X, Y])).unwrap();
        r.fail_clear = true;
        assert!(b.give_back(&mut r, &[X, Y], Some(&res("a"))).is_err());
        assert_eq!(b.owed(), 2);
        assert!(b.held_by(&res("a")).is_empty());
        // Painted again meanwhile: that one is no longer owed.
        r.fail_clear = false;
        b.paint(&mut r, &res("b"), &on(&[Y])).unwrap();
        assert_eq!(b.owed(), 0);
        assert!(!r.painted.contains_key(&X) && r.painted.contains_key(&Y));
    }

    #[test]
    fn a_failed_give_back_is_tried_again_on_its_own() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &on(&[X])).unwrap();
        r.fail_clear = true;
        assert!(b.give_back(&mut r, &[X], Some(&res("a"))).is_err());
        let t = Instant::now();
        b.retry(&mut r, t);
        assert_eq!((r.clears, b.owed()), (2, 1), "tried, still failing");
        // Not again within the second, however often the frame asks.
        b.retry(&mut r, t + RETRY / 2);
        assert_eq!(r.clears, 2);
        // The runner works again: the next try clears it, with no one
        // painting or clearing meanwhile.
        r.fail_clear = false;
        b.retry(&mut r, t + RETRY);
        assert_eq!((r.clears, b.owed()), (3, 0));
        assert!(r.painted.is_empty());
        // Nothing owed: no runner calls.
        b.retry(&mut r, t + RETRY * 5);
        assert_eq!(r.clears, 3);
    }

    #[test]
    fn the_pick_leaves_what_others_hold() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &on(&[X])).unwrap();
        assert_eq!(b.paint(&mut r, &Holder::Pick, &on(&[X, Y])), Ok(1));
        assert_eq!(b.holder(X), Some(&res("a")));
        // The pick ending gives back only its own.
        assert_eq!(b.give_back(&mut r, &[X, Y], Some(&Holder::Pick)), Ok(1));
        assert!(r.painted.contains_key(&X) && !r.painted.contains_key(&Y));
        // A resource may take over a picked texture.
        b.paint(&mut r, &Holder::Pick, &on(&[Y])).unwrap();
        b.paint(&mut r, &res("a"), &on(&[Y])).unwrap();
        assert_eq!(b.give_back(&mut r, &[Y], Some(&Holder::Pick)), Ok(0));
        assert!(r.painted.contains_key(&Y));
    }

    #[test]
    fn a_failing_second_picture_gives_the_first_back() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        r.fail_replace_after = Some(1);
        let why = b
            .paint(&mut r, &res("a"), &[with(1, &[X]), with(2, &[Y])])
            .unwrap_err();
        assert!(why.contains("put back"), "{why}");
        assert!(r.painted.is_empty());
        assert!(b.held_by(&res("a")).is_empty());
        // Refused on the first picture: nothing changed, no note.
        let why = b.paint(&mut r, &res("a"), &on(&[X])).unwrap_err();
        assert!(!why.contains("put back"), "{why}");
    }

    #[test]
    fn a_failed_request_puts_back_the_earlier_picture() {
        // a painted X with picture 7. b paints X, then fails on Y: X shows
        // a's picture again, and a holds it.
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &[with(7, &[X])]).unwrap();
        struct FailY<'a>(&'a mut Fake);
        impl Runner for FailY<'_> {
            fn replace(&mut self, ids: &[Id], w: u32, h: u32, p: &[u8]) -> Result<i32, String> {
                if ids.contains(&Y) {
                    return Ok(-1);
                }
                self.0.replace(ids, w, h, p)
            }
            fn clear(&mut self, ids: &[Id]) -> Result<i32, String> {
                self.0.clear(ids)
            }
        }
        let why = b
            .paint(
                &mut FailY(&mut r),
                &res("b"),
                &[with(1, &[X]), with(2, &[Y])],
            )
            .unwrap_err();
        assert!(
            why.contains("put back") && !why.contains("could not"),
            "{why}"
        );
        assert_eq!(r.painted.get(&X), Some(&7), "a's picture is back");
        assert_eq!(b.holder(X), Some(&res("a")));
        assert!(b.held_by(&res("b")).is_empty());
        // a stopping still gives it back.
        assert_eq!(b.give_back(&mut r, &[X], Some(&res("a"))), Ok(1));
        assert!(r.painted.is_empty());
    }

    #[test]
    fn an_earlier_picture_the_runner_refuses_is_cleared() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &[with(7, &[X])]).unwrap();
        // The second picture and the repaint both refused.
        r.fail_replace_after = Some(2);
        let why = b
            .paint(&mut r, &res("b"), &[with(1, &[X]), with(2, &[Y])])
            .unwrap_err();
        assert!(why.contains("1 earlier picture(s) could not be"), "{why}");
        assert!(r.painted.is_empty() && b.holder(X).is_none());
    }
}
