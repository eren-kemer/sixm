//! Who holds each texture's override: a resource, the F9 console or the
//! pick. Every paint and every give-back goes through one [`Book`], so one
//! holder's cleanup never takes away a newer holder's picture, and a
//! give-back the runner failed is kept and tried again.

use std::collections::HashMap;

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

/// One picture and the textures it goes on.
pub(crate) struct Paint<'a> {
    pub ids: Vec<Id>,
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

#[derive(Default)]
pub(crate) struct Book {
    held: HashMap<Id, Holder>,
    /// Give-backs the runner failed, by the holder that asked: tried again
    /// before every later paint or give-back.
    owed: HashMap<Id, Holder>,
}

impl Book {
    pub(crate) fn holder(&self, id: Id) -> Option<&Holder> {
        self.held.get(&id)
    }

    /// What `who` holds, sorted.
    pub(crate) fn held_by(&self, who: &Holder) -> Vec<Id> {
        let mut ids: Vec<Id> = self
            .held
            .iter()
            .filter(|(_, h)| *h == who)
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
        }
    }

    /// Paints for `who`, one runner call per picture. A texture another
    /// holder has is taken over, except by the pick, which leaves it. If a
    /// later picture fails, the textures this call painted are given back
    /// and the error says so. The textures painted now.
    pub(crate) fn paint(
        &mut self,
        r: &mut dyn Runner,
        who: &Holder,
        paints: &[Paint],
    ) -> Result<i32, String> {
        self.settle(r);
        let mut done: Vec<Id> = Vec::new();
        let mut painted = 0;
        for p in paints {
            let ids: Vec<Id> = p
                .ids
                .iter()
                .copied()
                .filter(|id| {
                    *who != Holder::Pick || matches!(self.held.get(id), None | Some(Holder::Pick))
                })
                .collect();
            if ids.is_empty() {
                continue;
            }
            let why = match r.replace(&ids, p.width, p.height, p.rgba) {
                Ok(n) if n >= 0 => {
                    for id in &ids {
                        self.owed.remove(id);
                        self.held.insert(*id, who.clone());
                    }
                    done.extend(ids);
                    painted += n;
                    continue;
                }
                Ok(n) => format!("the runner refused {} ({n})", list(&ids)),
                Err(why) => why,
            };
            if done.is_empty() {
                return Err(why);
            }
            let _ = self.give_back(r, &done, Some(who));
            return Err(format!(
                "{why}; the {} texture(s) this call had painted are given back",
                done.len()
            ));
        }
        Ok(painted)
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
            .filter(|id| match (self.held.get(id), who) {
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
        Err(format!("{why} (tried again later)"))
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
    use std::collections::HashSet;

    /// A runner that keeps what is painted, and fails when told to.
    #[derive(Default)]
    struct Fake {
        painted: HashSet<Id>,
        fail_replace_after: Option<usize>,
        fail_clear: bool,
        replaces: usize,
    }
    impl Runner for Fake {
        fn replace(&mut self, ids: &[Id], _: u32, _: u32, _: &[u8]) -> Result<i32, String> {
            if self.fail_replace_after.is_some_and(|k| self.replaces >= k) {
                return Ok(-1);
            }
            self.replaces += 1;
            self.painted.extend(ids);
            Ok(ids.len() as i32)
        }
        fn clear(&mut self, ids: &[Id]) -> Result<i32, String> {
            if self.fail_clear {
                return Err("no runner".into());
            }
            Ok(ids.iter().filter(|id| self.painted.remove(id)).count() as i32)
        }
    }

    const X: Id = (1, 1);
    const Y: Id = (1, 2);
    const PX: [u8; 4] = [1, 2, 3, 4];

    fn on(ids: &[Id]) -> Vec<Paint<'static>> {
        vec![Paint {
            ids: ids.to_vec(),
            width: 1,
            height: 1,
            rgba: &PX,
        }]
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
        assert!(r.painted.contains(&X), "the console's picture stays");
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
        assert!(!r.painted.contains(&X) && r.painted.contains(&Y));
    }

    #[test]
    fn the_pick_leaves_what_others_hold() {
        let (mut b, mut r) = (Book::default(), Fake::default());
        b.paint(&mut r, &res("a"), &on(&[X])).unwrap();
        assert_eq!(b.paint(&mut r, &Holder::Pick, &on(&[X, Y])), Ok(1));
        assert_eq!(b.holder(X), Some(&res("a")));
        // The pick ending gives back only its own.
        assert_eq!(b.give_back(&mut r, &[X, Y], Some(&Holder::Pick)), Ok(1));
        assert!(r.painted.contains(&X) && !r.painted.contains(&Y));
        // A resource may take over a picked texture.
        b.paint(&mut r, &Holder::Pick, &on(&[Y])).unwrap();
        b.paint(&mut r, &res("a"), &on(&[Y])).unwrap();
        assert_eq!(b.give_back(&mut r, &[Y], Some(&Holder::Pick)), Ok(0));
        assert!(r.painted.contains(&Y));
    }

    #[test]
    fn a_failing_second_picture_gives_the_first_back() {
        let (mut b, mut r) = (
            Book::default(),
            Fake {
                fail_replace_after: Some(1),
                ..Fake::default()
            },
        );
        let paints = vec![
            Paint {
                ids: vec![X],
                width: 1,
                height: 1,
                rgba: &PX,
            },
            Paint {
                ids: vec![Y],
                width: 1,
                height: 1,
                rgba: &PX,
            },
        ];
        let why = b.paint(&mut r, &res("a"), &paints).unwrap_err();
        assert!(why.contains("given back"), "{why}");
        assert!(r.painted.is_empty());
        assert!(b.held_by(&res("a")).is_empty());
        // Refused on the first picture: nothing changed, no note.
        let why = b.paint(&mut r, &res("a"), &on(&[X])).unwrap_err();
        assert!(!why.contains("given back"), "{why}");
    }
}
