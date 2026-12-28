//! Compares a text that comes bit by bit with one that is known already, line by line.
//!
//! This is how typing is checked, and how it goes on after a stop: what comes after the
//! end of the known text is still to be typed.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{HashMap, VecDeque};

use crate::retype::counted;

/// How many lines may be missing or added in one place.
const AHEAD: usize = 40;
/// How many lines are used to find the place in the known text.
const START: usize = 60;
/// Lines that differ. With more, it is another text.
const MOST_DIFFERENT: usize = 10_000;
/// How many places to name.
const NAMED: usize = 5;
/// How many of the last lines tell whether the end of the known text was really reached.
const LAST: usize = 5;

#[derive(Clone, Debug)]
struct Line {
    /// Empty lines before it, where those don't count as lines.
    blank: usize,
    text: String,
    /// What is compared.
    key: String,
}

/// What differs. Line numbers are those of the known text, from 1.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Differences {
    pub same: usize,
    pub changed: usize,
    pub changed_at: Vec<usize>,
    /// Lines that the known text lacks, and after which of its lines the first ones do.
    pub missing: usize,
    pub missing_after: Vec<usize>,
    /// Lines that only the known text has.
    pub extra: usize,
    pub extra_at: Vec<usize>,
    /// Lines that came before the known text begins.
    pub above: usize,
}

fn note(places: &mut Vec<usize>, place: usize) {
    if places.len() < NAMED && !places.contains(&place) {
        places.push(place);
    }
}

fn named(places: &[usize], count: usize) -> String {
    let list: Vec<_> = places.iter().map(|place| place.to_string()).collect();
    let more = if count > places.len() { " and more" } else { "" };
    let word = if count == 1 { "line" } else { "lines" };
    format!("{word} {}{more}", list.join(", "))
}

impl Differences {
    pub fn none(&self) -> bool {
        self.changed + self.missing + self.extra == 0
    }

    /// In plain words, for the window that holds the known text and the other one.
    pub fn said(&self, known: &str, other: &str) -> String {
        let mut parts = Vec::new();
        if self.changed > 0 {
            let (count, places) =
                (counted(self.changed, "line"), named(&self.changed_at, self.changed));
            let differ = if self.changed == 1 { "differs" } else { "differ" };
            parts.push(format!("{count} {differ} ({places} of the {known} window)"));
        }
        if self.missing > 0 {
            let count = counted(self.missing, "line");
            let after = self.missing_after.first().copied().unwrap_or(0);
            let is = if self.missing == 1 { "is" } else { "are" };
            let place = match after {
                0 => "at the beginning".into(),
                line => format!("the first after line {line}"),
            };
            parts.push(format!("{count} of the {other} window {is} missing ({place})"));
        }
        if self.extra > 0 {
            let count = counted(self.extra, "line");
            let is = if self.extra == 1 { "is" } else { "are" };
            let first = self.extra_at.first().copied().unwrap_or(1);
            parts.push(format!("{count} {is} only in the {known} window (from line {first})"));
        }
        let more = if self.changed >= MOST_DIFFERENT { " I stopped counting there." } else { "" };
        format!("{}.{more}", parts.join(", and "))
    }
}

pub struct Follower {
    known: Vec<Line>,
    /// The line number of each known line.
    numbers: Vec<usize>,
    /// How many empty lines the known text ends with.
    known_end: usize,
    /// Whether every space and empty line matters. A picture doesn't show them exactly.
    exact: bool,
    /// Lines that came and aren't compared yet.
    lines: VecDeque<Line>,
    /// Empty lines since the last one of `lines`.
    blank: usize,
    /// A line that isn't finished.
    open: String,
    started: bool,
    /// Which known line is next, once that was found out.
    at: Option<usize>,
    /// Whether the last lines were the same.
    last: VecDeque<bool>,
    /// How many lines may come before the known text begins.
    most_above: usize,
    pub differences: Differences,
}

/// The text as lines, without what ends them.
fn split(text: &str) -> impl Iterator<Item = &str> {
    // Windows writes "\r\n", and rich text areas "\r".
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some(end) = text.find(['\r', '\n']) else {
            rest = None;
            return Some(text);
        };
        let size = if text[end..].starts_with("\r\n") { 2 } else { 1 };
        rest = Some(&text[end + size..]);
        Some(&text[..end])
    })
}

fn key(text: &str, exact: bool) -> String {
    if exact { text.into() } else { text.split_whitespace().collect::<Vec<_>>().join(" ") }
}

impl Follower {
    pub fn new(known: &str, exact: bool, most_above: usize) -> Self {
        let mut follower = Self {
            known: Vec::new(),
            numbers: Vec::new(),
            known_end: 0,
            exact,
            lines: VecDeque::new(),
            blank: 0,
            open: String::new(),
            started: exact, // Even no text is one empty line.
            at: exact.then_some(0),
            last: VecDeque::new(),
            most_above,
            differences: Differences::default(),
        };
        for (number, text) in split(known).enumerate() {
            let key = key(text, exact);
            if key.is_empty() && !exact {
                follower.known_end += 1;
                continue;
            }
            follower.known.push(Line { blank: 0, text: String::new(), key });
            follower.numbers.push(number + 1);
            follower.known_end = 0;
        }
        follower
    }

    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    fn push(&mut self, text: String) {
        let key = key(&text, self.exact);
        if key.is_empty() && !self.exact {
            self.blank += 1;
            return;
        }
        let blank = std::mem::take(&mut self.blank);
        self.lines.push_back(Line { blank, text, key });
    }

    /// Takes more text, and returns what comes after the end of the known text.
    pub fn add(&mut self, text: &str) -> Result<String, String> {
        self.started = true;
        // A line ending may come in two parts.
        self.open.push_str(text);
        let whole = std::mem::take(&mut self.open);
        let end = whole.strip_suffix('\r').unwrap_or(&whole).rfind(['\r', '\n']);
        let end = end.map_or(0, |end| end + 1);
        self.open = whole[end..].into();
        if end > 0 {
            let whole = whole[..end].strip_suffix('\n').unwrap_or(&whole[..end]);
            let whole = whole.strip_suffix('\r').unwrap_or(whole);
            split(whole).for_each(|line| self.push(line.into()));
        }
        self.go(false)
    }

    /// The same for the end of the text.
    pub fn finish(&mut self) -> Result<String, String> {
        if self.started {
            let last = std::mem::take(&mut self.open);
            self.push(last.trim_end_matches('\r').into());
            self.started = false;
        }
        self.go(true)
    }

    fn go(&mut self, ended: bool) -> Result<String, String> {
        while self.at.is_none() {
            if self.lines.len() < START && !ended {
                return Ok(String::new());
            }
            if let Some((skip, at)) = self.place()? {
                self.lines.drain(..skip);
                self.differences.above += skip;
                if at > 0 {
                    self.differences.extra += at;
                    note(&mut self.differences.extra_at, self.numbers[0]);
                }
                self.at = Some(at);
            } else {
                // Half of them stay, because the known text may begin among those.
                self.differences.above += START / 2;
                if self.lines.len() <= START / 2 || self.differences.above > self.most_above {
                    return Err("I can't find the text of one window in the other.".into());
                }
                self.lines.drain(..START / 2);
            }
        }
        while let Some(at) = self.at
            && at < self.known.len()
            && !self.lines.is_empty()
            && (self.lines.len() > AHEAD + 2 || ended)
            && self.differences.changed < MOST_DIFFERENT
        {
            self.at = Some(at + self.step(at));
        }
        let at = self.at.unwrap_or(0);
        if self.differences.changed >= MOST_DIFFERENT {
            self.lines.clear();
            return Ok(String::new());
        }
        if at < self.known.len() {
            if ended {
                self.differences.extra += self.known.len() - at;
                note(&mut self.differences.extra_at, self.numbers[at]);
                self.at = Some(self.known.len());
            }
            return Ok(String::new());
        }
        let mut rest = String::new();
        for line in self.lines.drain(..) {
            self.differences.missing += 1;
            note(&mut self.differences.missing_after, self.numbers.last().copied().unwrap_or(0));
            let blank = (line.blank + 1).saturating_sub(std::mem::take(&mut self.known_end));
            rest.push_str(&"\r\n".repeat(blank));
            rest.push_str(&line.text);
        }
        Ok(rest)
    }

    /// Compares the next line, and returns how many known lines that used up.
    fn step(&mut self, at: usize) -> usize {
        if self.lines[0].key == self.known[at].key {
            self.lines.pop_front();
            self.differences.same += 1;
            self.remember(true, 1);
            return 1;
        }
        let (came, known) = self.next_same(at).unwrap_or((1, 1));
        self.lines.drain(..came);
        let changed = came.min(known);
        for number in &self.numbers[at..at + changed] {
            note(&mut self.differences.changed_at, *number);
        }
        self.differences.changed += changed;
        if came > known {
            let after = if at + changed == 0 { 0 } else { self.numbers[at + changed - 1] };
            note(&mut self.differences.missing_after, after);
            self.differences.missing += came - known;
        } else if known > came {
            note(&mut self.differences.extra_at, self.numbers[at + changed]);
            self.differences.extra += known - came;
        }
        self.remember(false, came.max(known));
        known
    }

    fn remember(&mut self, same: bool, count: usize) {
        for _ in 0..count.min(LAST) {
            self.last.truncate(LAST - 1);
            self.last.push_front(same);
        }
    }

    /// Whether the known text was followed to its very end, so that what comes next
    /// belongs after it.
    pub fn reached_end(&self) -> bool {
        self.at == Some(self.known.len())
            && self.differences.changed < MOST_DIFFERENT
            && self.last.iter().filter(|same| **same).count() * 2 > self.last.len()
    }

    /// How many lines to leave out on both sides until two lines in a row are the same
    /// again. The fewest will do.
    fn next_same(&self, at: usize) -> Option<(usize, usize)> {
        let same = |came: usize, known: usize| {
            self.lines.get(came).zip(self.known.get(known)).is_some_and(|(a, b)| a.key == b.key)
        };
        let fits = |came: usize, known: usize| {
            let is_last = came + 1 >= self.lines.len() || known + 1 >= self.known.len();
            let long = self.lines.get(came).is_some_and(|line| line.key.len() >= 4)
                || self.lines.get(came + 1).is_some_and(|line| line.key.len() >= 4);
            same(came, known) && (is_last || long && same(came + 1, known + 1))
        };
        (1..=AHEAD * 2).find_map(|sum| {
            let ways = sum.saturating_sub(AHEAD)..=sum.min(AHEAD);
            // A changed line is likelier than one that is missing here and one added there.
            ways.map(|came| (came, sum - came))
                .filter(|(came, known)| fits(*came, at + known))
                .min_by_key(|(came, known)| came.abs_diff(*known))
        })
    }

    /// Which lines that came are the same as which known ones, as how many of each come
    /// before. An error if there is more than one such place.
    fn place(&self) -> Result<Option<(usize, usize)>, String> {
        let mut wanted: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, line) in self.lines.iter().enumerate().take(START) {
            if line.key.len() >= 4 {
                wanted.entry(&line.key).or_default().push(index);
            }
        }
        let mut votes: HashMap<isize, usize> = HashMap::new();
        for (known, line) in self.known.iter().enumerate() {
            for index in wanted.get(line.key.as_str()).into_iter().flatten() {
                *votes.entry(known as isize - *index as isize).or_default() += 1;
            }
        }
        let count = self.lines.len().min(START);
        let good = |shift: isize, same: usize| {
            // How many lines are side by side when shifted like this.
            let first = (-shift).max(0) as usize;
            let known_left = self.known.len() - shift.max(0) as usize;
            let together = count.saturating_sub(first).min(known_left);
            let enough = 3.min(self.known.len());
            same >= enough && (same >= 8 || same * 2 >= together)
        };
        let mut places: Vec<_> =
            votes.into_iter().filter(|(shift, same)| good(*shift, *same)).collect();
        places.sort_by_key(|(shift, same)| (std::cmp::Reverse(*same), shift.unsigned_abs()));
        let Some(&(shift, same)) = places.first() else { return Ok(None) };
        if places.get(1).is_some_and(|(_, other)| other * 5 >= same * 4) {
            return Err("The same lines come more than once, so I can't tell which place in the \
                        text this is."
                .into());
        }
        Ok(Some(((-shift).max(0) as usize, shift.max(0) as usize)))
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn numbered(from: usize, to: usize) -> Vec<String> {
        (from..=to).map(|n| format!("{n} words of line {}", n * 7919 % 1000)).collect()
    }

    /// Gives the text in small pieces.
    fn follow(follower: &mut Follower, text: &str, size: usize) -> Result<String, String> {
        let mut rest = String::new();
        let letters: Vec<_> = text.chars().collect();
        for piece in letters.chunks(size) {
            rest.push_str(&follower.add(&piece.iter().collect::<String>())?);
        }
        Ok(rest + &follower.finish()?)
    }

    fn compared(known: &[String], other: &[String], exact: bool) -> Differences {
        let mut follower = Follower::new(&known.join("\r\n"), exact, usize::MAX);
        follow(&mut follower, &other.join("\r\n"), 17).expect("found");
        follower.differences
    }

    #[test]
    fn the_same_text_has_no_differences() {
        let text = numbered(1, 300);
        for exact in [true, false] {
            let found = compared(&text, &text, exact);
            assert!(found.none() && found.same == 300, "{found:?}");
        }
    }

    #[test]
    fn says_which_lines_differ_or_are_missing() {
        for exact in [true, false] {
            let right = numbered(1, 300);
            let mut left = right.clone();
            left[99].push('x');
            left.remove(199); // Line 200.
            left.insert(249, "mine".into());
            let found = compared(&left, &right, exact);
            assert_eq!((found.changed, &found.changed_at[..]), (1, &[100][..]));
            assert_eq!((found.missing, &found.missing_after[..]), (1, &[199][..]));
            assert_eq!((found.extra, &found.extra_at[..]), (1, &[250][..]));
            assert_eq!(
                found.said("left", "right"),
                "1 line differs (line 100 of the left window), and 1 line of the right window is \
                 missing (the first after line 199), and 1 line is only in the left window (from \
                 line 250)."
            );
        }
    }

    #[test]
    fn a_text_that_ends_early_or_late_is_noticed() {
        for exact in [true, false] {
            let found = compared(&numbered(1, 100), &numbered(1, 300), exact);
            assert_eq!((found.missing, &found.missing_after[..]), (200, &[100][..]));
            let found = compared(&numbered(1, 300), &numbered(1, 100), exact);
            assert_eq!((found.extra, &found.extra_at[..]), (200, &[101][..]));
        }
    }

    #[test]
    fn goes_on_after_the_end() {
        let text = numbered(1, 400).join("\r\n");
        let known = numbered(1, 200).join("\r\n");
        // From the beginning, from the last view, and from a little before the end.
        for from in [1, 100, 170, 196] {
            let view = numbered(from, 400).join("\r\n");
            let mut follower = Follower::new(&known, false, 0);
            let rest = follow(&mut follower, &view, 23).expect("found");
            assert_eq!(known.clone() + &rest, text, "{from}");
            assert!(follower.reached_end());
        }
    }

    #[test]
    fn empty_lines_between_are_kept() {
        let known = numbered(1, 100).join("\r\n");
        for (end, between) in [("", "\r\n\r\n\r\n"), ("\r\n", "\r\n\r\n"), ("\r\n\r\n\r\n", "")] {
            let mut follower = Follower::new(&(known.clone() + end), false, 0);
            let view = numbered(80, 100).join("\r\n") + "\r\n\r\n\r\nnext\r\n\r\nlast";
            let rest = follow(&mut follower, &view, 5).expect("found");
            assert_eq!(rest, format!("{between}next\r\n\r\nlast"));
        }
    }

    #[test]
    fn another_text_or_a_gap_is_refused() {
        let known = numbered(1, 200).join("\r\n");
        for from in [201, 260, 5000] {
            let mut follower = Follower::new(&known, false, 100);
            let view = numbered(from, from + 400).join("\r\n");
            assert!(follow(&mut follower, &view, 23).is_err(), "{from}");
        }
        // The same few lines again and again could be any place.
        let again = numbered(1, 5).join("\r\n") + "\r\n";
        let mut follower = Follower::new(&again.repeat(40), false, 0);
        assert!(follow(&mut follower, &again.repeat(30), 23).is_err());
    }

    #[test]
    fn a_mistake_at_the_end_is_not_the_end() {
        let known = numbered(1, 200).join("\r\n") + "\r\none\r\ntwo\r\nthree\r\nfour\r\nfive";
        let mut follower = Follower::new(&known, false, 0);
        let _ = follow(&mut follower, &numbered(150, 400).join("\r\n"), 23);
        assert!(!follower.reached_end());
    }

    #[test]
    fn lines_above_the_beginning_are_counted() {
        let mut follower = Follower::new(&numbered(150, 300).join("\r\n"), false, 1000);
        follow(&mut follower, &numbered(1, 300).join("\r\n"), 40).expect("found");
        assert!(follower.differences.none());
        assert_eq!(follower.differences.above, 149);
    }

    #[test]
    fn a_wholly_different_text_ends_soon() {
        let left: Vec<_> = (0..20_000).map(|n| format!("left {n}")).collect();
        let right: Vec<_> = (0..20_000).map(|n| format!("right {n}")).collect();
        let found = compared(&left, &right, true);
        assert!(found.said("left", "right").ends_with("I stopped counting there."), "{found:?}");
    }

    proptest! {
        #[test]
        fn exact_comparison_finds_any_difference(
            left in "([ab] ?|\n|\r\n){0,30}", right in "([ab] ?|\n|\r\n){0,30}", size in 1usize..6
        ) {
            let plain = |text: &str| text.replace("\r\n", "\n");
            let mut follower = Follower::new(&left, true, 0);
            follow(&mut follower, &right, size).expect("compared");
            let same = plain(&left) == plain(&right);
            prop_assert_eq!(follower.differences.none(), same);
        }
        #[test]
        fn any_split_of_a_text_goes_on_whole(cut in 5usize..300, from in 0usize..250) {
            let text = numbered(1, 300);
            let from = from.min(cut - 5);
            let known = text[..cut].join("\r\n");
            let mut follower = Follower::new(&known, false, 0);
            let rest = follow(&mut follower, &text[from..].join("\r\n"), 31).expect("found");
            prop_assert_eq!(known + &rest, text.join("\r\n"));
        }
    }
}
