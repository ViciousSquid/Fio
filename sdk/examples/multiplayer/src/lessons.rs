//! What the bots learn of an arena. Fio counts who walks where over its
//! navigation, so the busy places are known; here is how it went at each:
//! who killed there, and who was killed. The two together say where it is
//! worth going.
//!
//! What is known of a place is never sure, and a place that went badly once
//! may be a good one. So each is given a chance now and then, by what is
//! known: a draw from all the shares of wins that its count allows (Thompson
//! sampling). One tried often gets about what it earned; one hardly tried may
//! get anything.

use std::collections::{BTreeMap, BTreeSet};

/// As near as this to a place, it happened there.
const THERE: f64 = 450.0;
/// Of so many fights at a place each side is halved: the newer count more.
const MOST: u32 = 60;
/// More places than this are not kept in mind.
const PLACES: usize = 64;

/// A place on the arena's floor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub at: [f64; 3],
    /// How busy it is, 0 to 1, or 0 when it is none of the busiest now.
    pub heat: f32,
    pub won: u32,
    pub lost: u32,
    /// What the last draw gave it, 0 to 1.
    pub chance: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lessons {
    /// The busiest first, then those that were.
    pub places: Vec<Place>,
    /// The supplies somebody has come across, by their UUIDs. Nobody is told
    /// where they are: who has seen one says so to the others.
    pub supplies: BTreeSet<String>,
    /// The fights since the book was last written: where, and whether won.
    pub fresh: Vec<([f64; 3], bool)>,
}

/// What Fio remembers for the bots from one play to the next, on this
/// computer: a page for each arena. The longer they play, the more is in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pages: BTreeMap<String, Lessons>,
}

/// The first line of a book: another than this is not read.
const TITLE: &str = "What the bots know 1";

impl Book {
    pub fn read(text: &str) -> Book {
        let mut book = Book::default();
        let mut lines = text.lines();
        if lines.next() != Some(TITLE) {
            return book;
        }
        let mut page = None;
        for line in lines {
            let words: Vec<&str> = line.split('\t').collect();
            if let ["arena", name] = words[..] {
                page = Some(book.pages.entry(name.into()).or_default());
            } else if let (Some(page), ["supply", id]) = (&mut page, &words[..]) {
                page.supplies.insert(id.to_string());
            } else if let (Some(page), ["place", x, y, z, won, lost]) = (&mut page, &words[..]) {
                let at = [x, y, z].map(|n| n.parse().unwrap_or(f64::NAN));
                let (won, lost) = (won.parse().unwrap_or(0), lost.parse().unwrap_or(0));
                let sound = at.iter().all(|n: &f64| n.is_finite()) && won.max(lost) <= MOST;
                if sound && page.places.len() < PLACES {
                    page.places.push(Place {
                        at,
                        won,
                        lost,
                        ..Place::default()
                    });
                }
            }
        }
        book
    }

    pub fn text(&self) -> String {
        let mut text = format!("{TITLE}\n");
        for (arena, page) in &self.pages {
            text += &format!("arena\t{arena}\n");
            for id in &page.supplies {
                text += &format!("supply\t{id}\n");
            }
            for p in page.places.iter().filter(|p| p.won + p.lost > 0) {
                let [x, y, z] = p.at;
                text += &format!("place\t{x}\t{y}\t{z}\t{}\t{}\n", p.won, p.lost);
            }
        }
        text
    }

    /// All that is known of an arena, for a play that begins there.
    pub fn page(&self, arena: &str) -> Lessons {
        self.pages.get(arena).cloned().unwrap_or_default()
    }

    /// Write down what is new in `now`. Only that: `now` may be from a saved
    /// game older than the book, and nothing is to be forgotten for it.
    pub fn add(&mut self, arena: &str, now: &mut Lessons) {
        let page = self.pages.entry(arena.into()).or_default();
        page.supplies.extend(now.supplies.iter().cloned());
        for (at, won) in now.fresh.drain(..) {
            // (`now` knows the place, or it would not be in there.)
            if !page.places.iter().any(|p| p.at == at) && page.places.len() < PLACES {
                page.places.push(Place {
                    at,
                    ..Place::default()
                });
            }
            if let Some(p) = page.places.iter_mut().find(|p| p.at == at) {
                p.note(won);
            }
        }
    }
}

impl Place {
    fn note(&mut self, won: bool) {
        *if won { &mut self.won } else { &mut self.lost } += 1;
        if self.won.max(self.lost) > MOST {
            (self.won, self.lost) = (self.won / 2, self.lost / 2);
        }
    }
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum();
    d.sqrt()
}

impl Lessons {
    /// These are the busiest now. `random` gives numbers from 0 to 1.
    pub fn look(&mut self, busiest: &[([f64; 3], f32)], mut random: impl FnMut() -> f64) {
        let mut old = std::mem::take(&mut self.places);
        for &(at, heat) in busiest {
            let was = old.iter().position(|p| p.at == at).map(|i| old.remove(i));
            self.places.push(Place {
                at,
                heat,
                ..was.unwrap_or_default()
            });
        }
        // (One nobody fought at has nothing to remember.)
        old.retain(|p| p.won + p.lost > 0);
        self.places
            .extend(old.into_iter().map(|p| Place { heat: 0.0, ..p }));
        self.places.truncate(PLACES);
        for p in self.places.iter_mut().filter(|p| p.heat > 0.0) {
            p.chance = draw(p.won, p.lost, &mut random);
        }
    }

    /// Somebody at `at` won a fight, or lost it.
    pub fn fought(&mut self, at: [f64; 3], won: bool) {
        let near = self.places.iter_mut().map(|p| (far(p.at, at), p));
        let near = near.filter(|n| n.0 <= THERE);
        let Some((_, p)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return;
        };
        p.note(won);
        self.fresh.push((p.at, won));
    }

    /// The busy ones.
    pub fn busy(&self) -> impl Iterator<Item = &Place> {
        self.places.iter().filter(|p| p.heat > 0.0)
    }
}

/// One draw of how good a place is that has won and lost so often: the
/// Beta(won + 1, lost + 1) distribution, which is where the (won + 1)th of
/// won + lost + 1 random numbers lies. Only comparisons: every machine draws
/// the same.
fn draw(won: u32, lost: u32, random: &mut impl FnMut() -> f64) -> f32 {
    let mut all: Vec<f64> = (0..=won + lost).map(|_| random()).collect();
    all.sort_unstable_by(f64::total_cmp);
    all[won as usize] as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Random enough for a test, and always the same.
    fn numbers() -> impl FnMut() -> f64 {
        let mut n = 7u64;
        move || {
            n = n
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (n >> 40) as f64 / f64::from(1 << 24)
        }
    }

    const A: [f64; 3] = [0.0; 3];
    const B: [f64; 3] = [1000.0, 0.0, 0.0];

    #[test]
    fn a_place_that_pays_is_given_more_chances_but_never_all() {
        let (mut l, mut random) = (Lessons::default(), numbers());
        l.look(&[(A, 1.0), (B, 0.9)], &mut random);
        for _ in 0..8 {
            l.fought([30.0, 96.0, 0.0], true);
            l.fought([1100.0, 96.0, 0.0], false);
        }
        l.fought([500.0, 0.0, 0.0], true); // at neither
        assert_eq!((l.places[0].won, l.places[1].lost), (8, 8));
        let mut better = [0; 2];
        for _ in 0..2000 {
            l.look(&[(A, 1.0), (B, 0.9)], &mut random);
            better[usize::from(l.places[1].chance > l.places[0].chance)] += 1;
        }
        assert!(better[0] > 1900 && better[1] < 100, "{better:?}");
        // Not known yet: as likely the one as the other.
        let (mut l, mut better) = (Lessons::default(), 0);
        for _ in 0..2000 {
            l.look(&[(A, 1.0), (B, 0.9)], &mut random);
            better += i32::from(l.places[1].chance > l.places[0].chance);
        }
        assert!((900..1100).contains(&better), "{better}");
    }

    #[test]
    fn a_book_only_grows_and_an_old_game_takes_nothing_from_it() {
        let (mut book, mut random) = (Book::default(), numbers());
        let mut first = book.page("courtyard");
        first.look(&[(A, 1.0), (B, 0.5)], &mut random);
        let saved = first.clone();
        (0..5).for_each(|_| first.fought(A, true));
        first.supplies.insert("5f5f".into());
        book.add("courtyard", &mut first);
        book.add("courtyard", &mut first);
        assert_eq!(book.page("courtyard").places[0].won, 5, "once each");
        // The saved game is loaded, and played otherwise.
        let mut again = saved;
        again.fought(B, false);
        book.add("courtyard", &mut again);
        let book = Book::read(&book.text());
        let page = book.page("courtyard");
        assert_eq!(page.supplies.len(), 1);
        let known: Vec<_> = page.places.iter().map(|p| (p.at, p.won, p.lost)).collect();
        assert_eq!(known, [(A, 5, 0), (B, 0, 1)]);
        assert_eq!(book.page("fortress"), Lessons::default());
        assert_eq!(Book::read(&book.text()), book);
        // Nonsense, and another version's, is left out.
        for odd in [
            "",
            "x",
            "What the bots know 2\narena\ta\nplace\t1\t2\t3\t4\t5",
        ] {
            assert_eq!(Book::read(odd), Book::default());
        }
        let odd = format!("{TITLE}\nplace\t1\t2\t3\t4\t5\narena\ta\nplace\tx\t2\t3\t4\t5\nplace\n");
        assert_eq!(Book::read(&odd).page("a"), Lessons::default());
    }

    #[test]
    fn what_is_no_longer_busy_is_remembered_if_there_was_a_fight() {
        let (mut l, mut random) = (Lessons::default(), numbers());
        l.look(&[(A, 1.0), (B, 0.5)], &mut random);
        l.fought(B, true);
        l.look(&[], &mut random);
        assert_eq!((l.places.len(), l.busy().count()), (1, 0));
        l.look(&[(B, 0.8)], &mut random);
        assert_eq!((l.places[0].won, l.places[0].heat), (1, 0.8));
        // What was long ago counts less and less.
        (0..200).for_each(|_| l.fought(B, false));
        let p = l.places[0];
        assert!(p.won == 0 && (MOST / 2..=MOST).contains(&p.lost), "{p:?}");
    }
}
