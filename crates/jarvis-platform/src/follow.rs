//! Compares a text that comes bit by bit with one that is known already, line by line.
//!
//! This is how typing is checked, and how it goes on after a stop: what comes after the
//! end of the known text is still to be typed.
#![cfg_attr(not(windows), allow(dead_code))]

use std::cmp::Ordering;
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
/// How many lines must be seen again before typing goes on after them, unless there are
/// fewer. The end of the text may be a heading or a signature that comes elsewhere too.
const ENOUGH: usize = 8;
/// How many places are looked at closely.
const MOST_PLACES: usize = 200;
/// How many of the last lines tell whether the end of the known text was really reached.
const LAST: usize = 5;

/// How many lines must be the same to go on although the known text ends with other ones.
/// Two records of one form may share many.
const SURE: usize = 20;

/// What the comparison is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// Two texts of which every character is known. Each space and empty line matters.
    Exact,
    /// What comes was read from a picture, which doesn't show spaces and empty lines
    /// exactly. It should begin where the known text does.
    Check,
    /// To type what comes after the known text. The place must be certain.
    GoOn,
    /// The same, where what comes is read from its very beginning. So if the known text
    /// fits there, that is the place, even if the same lines come again later.
    GoOnFromStart,
}

/// How a line went that was compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Went {
    Same,
    Changed,
    /// Lines were missing or added.
    Gap,
}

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
    /// Whether a line is more than misread, as in another record of the same form.
    pub other: bool,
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

    /// Whether both texts begin at the same line, and have the same lines except for what
    /// recognition may get wrong. After typing at a wrong place that can't be.
    pub fn same_lines(&self) -> bool {
        let off = self.missing + self.extra + self.above;
        off == 0 && !self.other && self.same > 0 && self.changed < MOST_DIFFERENT
    }

    /// The same where this many lines come before the known text.
    pub fn moved(mut self, by: usize) -> Self {
        self.changed_at.iter_mut().for_each(|line| *line += by);
        self.extra_at.iter_mut().for_each(|line| *line += by);
        self.missing_after.iter_mut().filter(|line| **line > 0).for_each(|line| *line += by);
        self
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
    goal: Goal,
    /// Lines that came and aren't compared yet.
    lines: VecDeque<Line>,
    /// Empty lines since the last one of `lines`.
    blank: usize,
    /// A line that isn't finished.
    open: String,
    started: bool,
    /// Which known line is next, once that was found out.
    at: Option<usize>,
    last: VecDeque<Went>,
    /// Whether the very last known line was seen, even if with a mistake.
    end_seen: bool,
    /// Lines that came since the last one that was the same, for `go_back`.
    recent: Vec<Line>,
    /// Whether another line had come before those.
    other_before: bool,
    /// Whether typing begins again after the last line that was the same.
    pub went_back: bool,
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
    pub fn new(known: &str, goal: Goal, most_above: usize) -> Self {
        let exact = goal == Goal::Exact;
        let mut follower = Self {
            known: Vec::new(),
            numbers: Vec::new(),
            known_end: 0,
            goal,
            lines: VecDeque::new(),
            blank: 0,
            open: String::new(),
            started: exact, // Even no text is one empty line.
            at: exact.then_some(0),
            last: VecDeque::new(),
            end_seen: false,
            recent: Vec::new(),
            other_before: false,
            went_back: false,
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
        let exact = self.goal == Goal::Exact;
        let key = key(&text, exact);
        if key.is_empty() && !exact {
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
        self.go_back();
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
        let is_last = |used: usize| at + used == self.known.len();
        if self.lines[0].key == self.known[at].key {
            self.end_seen = is_last(1);
            self.recent.clear();
            self.lines.pop_front();
            self.differences.same += 1;
            self.remember(Went::Same, 1);
            return 1;
        }
        let (came, known) = self.next_same(at).unwrap_or((1, 1));
        self.end_seen = came == known
            && is_last(known)
            && is_misread(&self.known[at + known - 1].key, &self.lines[came - 1].key);
        let changed = came.min(known);
        if self.recent.is_empty() {
            self.other_before = self.differences.other;
        }
        self.differences.other |= self.goal != Goal::Exact
            && !self.differences.other
            && self.has_other(came, &self.known[at..at + known]);
        self.recent.extend(self.lines.drain(..came));
        for number in &self.numbers[at..at + changed] {
            note(&mut self.differences.changed_at, *number);
        }
        self.differences.changed += changed;
        self.remember(Went::Changed, changed);
        if came > known {
            let after = if at + changed == 0 { 0 } else { self.numbers[at + changed - 1] };
            note(&mut self.differences.missing_after, after);
            self.differences.missing += came - known;
            self.remember(Went::Gap, 1);
        } else if known > came {
            note(&mut self.differences.extra_at, self.numbers[at + changed]);
            self.differences.extra += known - came;
            self.remember(Went::Gap, 1);
        }
        known
    }

    /// Whether one of the next `came` lines is another one than all that it could be.
    fn has_other(&self, came: usize, known: &[Line]) -> bool {
        let came: Vec<_> = self.lines.iter().take(came).collect();
        let is_alike = |came: &Line, known: &Line| is_alike(&known.key, &came.key);
        match came.len().cmp(&known.len()) {
            Ordering::Equal => came.iter().zip(known).any(|(came, known)| !is_alike(came, known)),
            // Some lines were missed, so which one belongs to which isn't known.
            Ordering::Less => {
                came.iter().any(|came| !known.iter().any(|known| is_alike(came, known)))
            }
            Ordering::Greater => {
                known.iter().any(|known| !came.iter().any(|came| is_alike(came, known)))
            }
        }
    }

    fn remember(&mut self, went: Went, count: usize) {
        for _ in 0..count.min(LAST) {
            self.last.truncate(LAST - 1);
            self.last.push_front(went);
        }
    }

    /// Whether the known text was followed to its very end, so that what comes next
    /// belongs right after it. A line that is another one, not a misread one, means that
    /// this is another text, such as the next record of the same form.
    pub fn reached_end(&self) -> bool {
        if self.went_back {
            return true;
        }
        let same = self.last.iter().filter(|went| **went == Went::Same).count();
        self.at == Some(self.known.len())
            && self.end_seen
            && !self.differences.other
            && self.differences.changed < MOST_DIFFERENT
            && !self.last.contains(&Went::Gap)
            && same * 2 >= self.last.len()
    }

    /// Whether the known text begins as the other one does, but then has text of its own.
    fn has_own_end(&self) -> bool {
        self.goal == Goal::GoOnFromStart
            && self.at == Some(self.known.len())
            && !self.reached_end()
            && !self.other_before
            && self.differences.above == 0
            && self.differences.same >= SURE
            && self.differences.changed < MOST_DIFFERENT
    }

    /// After such an own end, the lines that came since the last sure one come again. So one
    /// may be there twice, but none is missing.
    fn go_back(&mut self) {
        if !self.lines.is_empty() && self.has_own_end() {
            self.went_back = true;
            for line in self.recent.drain(..).rev() {
                self.lines.push_front(line);
            }
        }
    }

    /// Whether all that came is in the known text, before an end of its own.
    pub fn has_all(&self) -> bool {
        self.has_own_end() && self.recent.is_empty() && self.lines.is_empty()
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

    /// How many of the lines are the same as the known ones `shift` further on, and how
    /// many are side by side then.
    fn fit(&self, shift: isize) -> (usize, usize) {
        let first = (-shift).max(0) as usize;
        let known = &self.known[(shift.max(0) as usize).min(self.known.len())..];
        let pairs = self.lines.iter().take(START).skip(first).zip(known);
        let same = pairs.clone().filter(|(came, known)| came.key == known.key).count();
        (same, pairs.count())
    }

    /// Which lines that came are the same as which known ones, as how many of each come
    /// before. An error if that can't be told.
    fn place(&self) -> Result<Option<(usize, usize)>, String> {
        let unclear = || {
            "The same lines come more than once, so I can't tell which place in the text this is."
                .to_string()
        };
        let (same, together) = self.fit(0);
        let from_start = matches!(self.goal, Goal::Check | Goal::GoOnFromStart);
        if from_start && self.differences.above == 0 && same > 0 && same * 2 >= together {
            return Ok(Some((0, 0)));
        }
        let long = self.lines.iter().take(START).filter(|line| line.key.len() >= 4).count();
        let mut wanted: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, line) in self.lines.iter().enumerate().take(START) {
            if line.key.len() >= 4 || long < 3 {
                wanted.entry(&line.key).or_default().push(index);
            }
        }
        let mut votes: HashMap<isize, usize> = HashMap::new();
        for (known, line) in self.known.iter().enumerate() {
            for index in wanted.get(line.key.as_str()).into_iter().flatten() {
                *votes.entry(known as isize - *index as isize).or_default() += 1;
            }
        }
        // The best ones are enough: if many are as good, the place is unclear anyway.
        let mut votes: Vec<_> = votes.into_iter().filter(|(_, votes)| *votes > 0).collect();
        votes.sort_by_key(|(shift, votes)| (std::cmp::Reverse(*votes), shift.unsigned_abs()));
        let fits = |shift: isize| {
            let (same, together) = self.fit(shift);
            // One or two lines could be anywhere, unless both texts begin with them.
            let enough = same >= 3 || shift == 0 && same == self.known.len();
            (enough && same * 2 >= together).then_some((shift, same, together))
        };
        let mut places: Vec<_> =
            votes.iter().take(MOST_PLACES).filter_map(|(shift, _)| fits(*shift)).collect();
        // Few lines may be left of the known text in what came.
        for shift in (1..=6).map(|left| self.known.len() as isize - left) {
            let (same, together) = self.fit(shift);
            let is_new = shift > 0 && places.iter().all(|(known, ..)| *known != shift);
            if is_new && same > 0 && same * 2 >= together {
                places.push((shift, same, together));
            }
        }
        places.sort_by_key(|(shift, same, _)| (std::cmp::Reverse(*same), shift.unsigned_abs()));
        let Some(&(shift, same, together)) = places.first() else {
            // Two readings of the same lines may differ a little in most of them.
            let pairs = self.lines.iter().take(START).zip(&self.known);
            let alike = pairs.filter(|(came, known)| is_alike(&known.key, &came.key)).count();
            let fits = self.goal == Goal::Check && self.differences.above == 0;
            return Ok((fits && alike > 0 && alike * 2 >= together).then_some((0, 0)));
        };
        // A line that recognition missed splits one place in two that share no lines.
        let is_part = |(other, count, _): &(isize, usize, usize)| {
            other.abs_diff(shift) <= 2 && same + count <= together
        };
        let unsure = match self.goal {
            Goal::GoOn | Goal::GoOnFromStart => {
                // What is read from its very beginning can't begin further on.
                let is_late = self.goal == Goal::GoOnFromStart && shift > 0;
                is_late
                    || shift != 0 && same < ENOUGH.min(self.known.len())
                    || places[1..].iter().any(|one| !is_part(one))
            }
            _ => places[1..].iter().any(|one| one.1 * 5 >= same * 4 && !is_part(one)),
        };
        if unsure {
            return Err(unclear());
        }
        Ok(Some(((-shift).max(0) as usize, shift.max(0) as usize)))
    }
}

/// Whether two lines differ by no more than recognition may get wrong. A line that goes on
/// after the known one isn't that: its rest would be lost.
fn is_misread(known: &str, came: &str) -> bool {
    let is_other = !is_alike(known, came);
    let (known, came): (Vec<_>, Vec<_>) = (known.chars().collect(), came.chars().collect());
    let most = (known.len() / 10).max(1);
    if known.len() < 4 || known.len() > 2_000 || known.len().abs_diff(came.len()) > most {
        return false;
    }
    // "Item 31" isn't "item 30" misread, though "w0rds" is "words" misread.
    if came.starts_with(&known) || is_other {
        return false;
    }
    distance(&known, &came) <= most
}

/// Whether two lines may be readings of the same one: all words are the same or nearly so.
/// "IMG_2015.jpg" and "IMG_2016.jpg", "Option J" and "Option K", or "Test: positive" and
/// "Test: negative" are different things, even in a long line.
fn is_alike(known: &str, came: &str) -> bool {
    // A bullet may be read as a letter.
    let bullet = |one: &str, other: &str| {
        let ((sign, one), (letter, other)) =
            (one.split_once(char::is_whitespace)?, other.split_once(char::is_whitespace)?);
        let is_bullet = !sign.contains(char::is_alphanumeric)
            && letter.chars().count() == 1
            && letter.contains(char::is_alphabetic);
        is_bullet.then(|| is_near(&letters(one), &letters(other)))
    };
    is_near(&letters(known), &letters(came))
        || bullet(known, came) == Some(true)
        || bullet(came, known) == Some(true)
}

#[derive(Clone, Copy)]
struct Letter {
    /// The same for letters that look the same on a screen.
    shape: char,
    /// Digits, and what is between them. No mistake is allowed in a number.
    number: bool,
    word: usize,
}

/// The letters and digits of a line. Recognition often loses or adds spaces and signs, so
/// those matter only between two digits, as a plus or minus, or as a box that is ticked.
fn letters(line: &str) -> Vec<Letter> {
    let mut letters: Vec<Letter> = Vec::new();
    let line: Vec<_> = line.chars().collect();
    let (mut between, mut spaced, mut word) = (Vec::new(), false, 0);
    for (index, &letter) in line.iter().enumerate() {
        let parts = letter.is_ascii_punctuation() || "–—…•·।".contains(letter);
        if letter.is_whitespace() || parts && letter != '|' {
            word += 1;
        }
        if letter.is_whitespace() {
            spaced = true;
            continue;
        }
        let is_open = |at: Option<&char>| at.is_none_or(|next| next.is_whitespace());
        let (before, after) = (index.checked_sub(1).map(|at| &line[at]), line.get(index + 1));
        let is_sign = matches!(letter, '+' | '-')
            && if is_open(before) {
                after.is_some_and(|next| next.is_numeric())
                    && !letters.last().is_some_and(|last| last.number)
            } else {
                // A grade or blood group. Any other word may have a dash after it.
                let start = line[..index].iter().rposition(|one| one.is_whitespace());
                let grade = &line[start.map_or(0, |at| at + 1)..index];
                is_open(after) && grade.len() <= 2 && grade.iter().all(|one| one.is_uppercase())
            };
        if is_sign || "☐☑☒✓✔✗✘".contains(letter) {
            letters.push(Letter { shape: letter, number: true, word });
            continue;
        }
        if !letter.is_alphanumeric() && letter != '|' {
            between.push(match letter {
                ',' => '.',
                '–' | '—' => '-',
                _ => letter,
            });
            continue;
        }
        let number = letter.is_numeric();
        if number && letters.last().is_some_and(|last| last.number) {
            if between.is_empty() && spaced {
                between.push(' ');
            }
            letters.extend(between.iter().map(|sign| Letter { shape: *sign, number, word }));
        }
        between.clear();
        spaced = false;
        let shape = match letter {
            'I' | 'i' | 'l' | '|' => '1',
            'O' | 'o' => '0',
            'B' => '8',
            _ => letter.to_lowercase().next().unwrap_or(letter),
        };
        // "rn" looks like "m", "vv" like "w", and "cl" like "d".
        let two = match (letters.last(), shape) {
            (Some(last), 'n') if last.word == word && last.shape == 'r' => Some('m'),
            (Some(last), 'v') if last.word == word && last.shape == 'v' => Some('w'),
            (Some(last), _)
                if matches!(letter, 'l' | 'I') && last.word == word && last.shape == 'c' =>
            {
                Some('d')
            }
            _ => None,
        };
        if two.is_some() {
            letters.pop();
        }
        letters.push(Letter { shape: two.unwrap_or(shape), number, word });
    }
    letters
}

/// Whether at most one letter differs in each word, as in "increase" and "incrcase" but
/// not "decrease". None may in a word of one letter or one that is mostly a number.
fn is_near(known: &[Letter], came: &[Letter]) -> bool {
    /// How far apart the same letter may be in both, where some were lost.
    const APART: usize = 32;
    if known.iter().map(|one| one.shape).eq(came.iter().map(|one| one.shape)) {
        return true;
    }
    if known.len().max(came.len()) > 2_000 || known.len().abs_diff(came.len()) > APART {
        return false;
    }
    // The fewest changes from here to the end, in a band around the diagonal.
    let width = 2 * APART + 3;
    let mut fewest = vec![u16::MAX / 2; (known.len() + 1) * width];
    let index = |a: usize, b: usize| a * width + b + APART + 1 - a;
    let in_band = |a: usize, b: usize| a.abs_diff(b) <= APART;
    for a in (0..=known.len()).rev() {
        for b in (a.saturating_sub(APART)..=came.len().min(a + APART)).rev() {
            let (more_a, more_b) = (a < known.len(), b < came.len());
            let mut least = if more_a || more_b { u16::MAX / 2 } else { 0 };
            if more_a && more_b {
                let changed = u16::from(known[a].shape != came[b].shape);
                least = fewest[index(a + 1, b + 1)] + changed;
            }
            if more_a && in_band(a + 1, b) {
                least = least.min(fewest[index(a + 1, b)] + 1);
            }
            if more_b && in_band(a, b + 1) {
                least = least.min(fewest[index(a, b + 1)] + 1);
            }
            fewest[index(a, b)] = least;
        }
    }
    // How many letters of each word were changed, lost or added.
    let words = |text: &[Letter]| vec![0usize; text.last().map_or(0, |one| one.word + 1)];
    let (mut known_words, mut came_words) = (words(known), words(came));
    let (mut a, mut b) = (0, 0);
    while a < known.len() || b < came.len() {
        let left = fewest[index(a, b)];
        let (one, other) = (known.get(a), came.get(b));
        if let (Some(one), Some(other)) = (one, other)
            && fewest[index(a + 1, b + 1)] + u16::from(one.shape != other.shape) == left
        {
            if one.shape != other.shape {
                if one.number || other.number {
                    return false;
                }
                known_words[one.word] += 1;
                came_words[other.word] += 1;
            }
            (a, b) = (a + 1, b + 1);
            continue;
        }
        let from_known = one.filter(|_| in_band(a + 1, b) && fewest[index(a + 1, b)] + 1 == left);
        let Some(alone) = from_known.or(other) else { return false };
        if alone.number {
            return false;
        }
        if from_known.is_some() {
            known_words[alone.word] += 1;
            a += 1;
        } else {
            came_words[alone.word] += 1;
            b += 1;
        }
    }
    let good = |text: &[Letter], words: &[usize]| {
        let mut sizes = vec![(0, 0); words.len()];
        for one in text {
            sizes[one.word].0 += 1;
            sizes[one.word].1 += usize::from(one.number);
        }
        words.iter().zip(sizes).all(|(changed, (size, digits))| {
            *changed <= usize::from(size >= 2 && digits * 2 < size)
        })
    };
    good(known, &known_words) && good(came, &came_words)
}

/// How many letters must change to turn one line into the other.
fn distance(known: &[char], came: &[char]) -> usize {
    let mut row: Vec<_> = (0..=came.len()).collect();
    for (index, one) in known.iter().enumerate() {
        let mut corner = std::mem::replace(&mut row[0], index + 1);
        for (at, other) in came.iter().enumerate() {
            let best = (corner + usize::from(one != other)).min(row[at] + 1).min(row[at + 1] + 1);
            corner = std::mem::replace(&mut row[at + 1], best);
        }
    }
    row[came.len()]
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

    fn compared(known: &[String], other: &[String], goal: Goal) -> Differences {
        let mut follower = Follower::new(&known.join("\r\n"), goal, usize::MAX);
        follow(&mut follower, &other.join("\r\n"), 17).expect("found");
        follower.differences
    }

    #[test]
    fn the_same_text_has_no_differences() {
        let text = numbered(1, 300);
        for goal in [Goal::Exact, Goal::Check] {
            let found = compared(&text, &text, goal);
            assert!(found.none() && found.same == 300, "{found:?}");
        }
    }

    #[test]
    fn says_which_lines_differ_or_are_missing() {
        for goal in [Goal::Exact, Goal::Check] {
            let right = numbered(1, 300);
            let mut left = right.clone();
            left[99].push('x');
            left.remove(199); // Line 200.
            left.insert(249, "mine".into());
            let found = compared(&left, &right, goal);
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
        for goal in [Goal::Exact, Goal::Check] {
            let found = compared(&numbered(1, 100), &numbered(1, 300), goal);
            assert_eq!((found.missing, &found.missing_after[..]), (200, &[100][..]));
            let found = compared(&numbered(1, 300), &numbered(1, 100), goal);
            assert_eq!((found.extra, &found.extra_at[..]), (200, &[101][..]));
        }
    }

    #[test]
    fn goes_on_after_the_end() {
        let text = numbered(1, 400).join("\r\n");
        let known = numbered(1, 200).join("\r\n");
        // From the beginning, from the last view, and from a little before the end.
        for from in [1, 100, 170, 193] {
            let view = numbered(from, 400).join("\r\n");
            let mut follower = Follower::new(&known, Goal::GoOn, 0);
            let rest = follow(&mut follower, &view, 23).expect("found");
            assert_eq!(known.clone() + &rest, text, "{from}");
            assert!(follower.reached_end());
        }
        // So few lines could be a heading that comes elsewhere too.
        assert_eq!(typed_after(&numbered(1, 200), &numbered(195, 400)), None);
    }

    #[test]
    fn empty_lines_between_are_kept() {
        let known = numbered(1, 100).join("\r\n");
        for (end, between) in [("", "\r\n\r\n\r\n"), ("\r\n", "\r\n\r\n"), ("\r\n\r\n\r\n", "")] {
            let mut follower = Follower::new(&(known.clone() + end), Goal::GoOn, 0);
            let view = numbered(80, 100).join("\r\n") + "\r\n\r\n\r\nnext\r\n\r\nlast";
            let rest = follow(&mut follower, &view, 5).expect("found");
            assert_eq!(rest, format!("{between}next\r\n\r\nlast"));
        }
    }

    #[test]
    fn another_text_or_a_gap_is_refused() {
        let known = numbered(1, 200).join("\r\n");
        for from in [201, 260, 5000] {
            let mut follower = Follower::new(&known, Goal::GoOn, 100);
            let view = numbered(from, from + 400).join("\r\n");
            assert!(follow(&mut follower, &view, 23).is_err(), "{from}");
        }
        // The same few lines again and again could be any place.
        let again = numbered(1, 5).join("\r\n") + "\r\n";
        let mut follower = Follower::new(&again.repeat(40), Goal::GoOn, 0);
        assert!(follow(&mut follower, &again.repeat(30), 23).is_err());
    }

    #[test]
    fn a_mistake_at_the_end_is_not_the_end() {
        let known = numbered(1, 200).join("\r\n") + "\r\none\r\ntwo\r\nthree\r\nfour\r\nfive";
        let mut follower = Follower::new(&known, Goal::GoOn, 0);
        let _ = follow(&mut follower, &numbered(150, 400).join("\r\n"), 23);
        assert!(!follower.reached_end());
    }

    /// What would be typed, or `None` if it is refused.
    fn typed_after(known: &[String], view: &[String]) -> Option<String> {
        typed_after_for(Goal::GoOn, known, view)
    }

    fn typed_after_for(goal: Goal, known: &[String], view: &[String]) -> Option<String> {
        let mut follower = Follower::new(&known.join("\r\n"), goal, 300);
        let rest = follow(&mut follower, &view.join("\r\n"), 29).ok()?;
        follower.reached_end().then_some(rest)
    }

    #[test]
    fn repeated_sections_are_not_confused() {
        let mut text = [numbered(1, 195), numbered(1, 195), numbered(1, 195)].concat();
        text.push("the end".into());
        for from in 60..199 {
            // Either the right rest, or nothing.
            let rest = typed_after(&text[..200], &text[from..]);
            let right = String::from("\r\n") + &text[200..].join("\r\n");
            assert!(rest.is_none_or(|rest| rest == right), "{from}");
        }
        assert_eq!(typed_after(&text[..200], &text[195..]), None);
    }

    #[test]
    fn text_of_ones_own_at_the_end_is_not_typed_after() {
        let text = numbered(1, 400);
        for own in [&["mine"][..], &["mine", "and mine"], &["201 words of"], &["}"]] {
            let mut known = text[..200].to_vec();
            known.extend(own.iter().map(|line| line.to_string()));
            assert_eq!(typed_after(&known, &text), None, "{own:?}");
            assert_eq!(typed_after(&known, &text[150..]), None, "{own:?}");
        }
        // The last line was cut short.
        let mut known = text[..200].to_vec();
        known[199].truncate(12);
        assert_eq!(typed_after(&known, &text), None);
        // One letter was misread.
        let mut known = text[..200].to_vec();
        known[199] = known[199].replace("words", "w0rds");
        assert!(typed_after(&known, &text).is_some_and(|rest| rest.starts_with("\r\n201 ")));
    }

    #[test]
    fn from_the_start_an_own_end_is_kept_and_no_line_is_lost() {
        let text = numbered(1, 400);
        let right = |from: usize| Some("\r\n".to_string() + &text[from..].join("\r\n"));
        let typed = |known: &[String]| typed_after_for(Goal::GoOnFromStart, known, &text);
        for own in [&["mine"][..], &["mine", "and mine"], &["mine", ""], &["}"]] {
            let mut known = text[..200].to_vec();
            known.extend(own.iter().map(|line| line.to_string()));
            let rest = typed(&known).expect("goes on");
            assert_eq!(rest.trim_start(), right(200).unwrap_or_default().trim_start(), "{own:?}");
        }
        // The last line was cut short, so it comes again.
        let mut known = text[..200].to_vec();
        known[199].truncate(12);
        assert_eq!(typed(&known), right(199));
        // Too little is the same, or another line came earlier.
        let mut known = text[..10].to_vec();
        known.push("mine".into());
        assert_eq!(typed(&known), None);
        let mut known = text[..200].to_vec();
        known[50] = "Somebody else".into();
        known.push("mine".into());
        assert_eq!(typed(&known), None);
        // All of it is there, and more.
        let mut known = text.clone();
        known.push("mine".into());
        let mut follower = Follower::new(&known.join("\r\n"), Goal::GoOnFromStart, 300);
        assert_eq!(follow(&mut follower, &text.join("\r\n"), 29), Ok(String::new()));
        assert!(follower.has_all() && !follower.reached_end());
    }

    #[test]
    fn a_numbered_line_that_was_missed_is_not_the_next_one() {
        for name in ["item N", "Order 00N shipped", "IMG_20N.jpg"] {
            let text: Vec<_> = (1..=80).map(|n| name.replace('N', &n.to_string())).collect();
            let mut view = text.clone();
            view.remove(29);
            assert_eq!(typed_after(&text[..30], &view), None, "{name}");
        }
        for (one, other) in [
            ("Option J", "Option K"),
            ("Section A:", "Section B:"),
            ("Appendix (A)", "Appendix (B)"),
        ] {
            assert!(!is_misread(one, other), "{one}");
        }
        assert!(is_misread("Option words", "Option w0rds"));
    }

    #[test]
    fn misread_lines_are_alike_and_other_ones_are_not() {
        for (one, other) in [
            ("This is a test", "Thisis a test"),
            ("When I", "When l"),
            ("• first of all", "e first of all"),
            ("• first of all", "first of all"),
            ("- a", "a"),
            ("Total 1,234", "Total 1.234"),
            ("Room 10", "Room l0"),
            ("turn the corner", "turn the comer"),
            ("turn the corner", "turn thecomer"),
            ("This is a test", "Thisisa test"),
            ("Monday - Friday", "Monday-Friday"),
            ("Smith & Sons", "Smith&Sons"),
            ("10 - 20", "10-20"),
            ("Please close file", "Please dose file"),
            ("- 5 apples", "5 apples"),
            ("Monday - Friday", "Monday- Friday"),
            ("Name- John", "Name-John"),
            ("click here", "cIick here"),
            ("wind and weather", "vvind and weathcr"),
            ("यह एक परीक्षा है", "यह एकपरीक्षा है"),
            ("words", "w0rds"),
        ] {
            assert!(is_alike(one, other) && is_alike(other, one), "{one}");
        }
        for (one, other) in [
            ("Emergency contact name: Tom", "Emergency contact name: Ann"),
            ("Known allergies to medicines: none", "Known allergies to medicines: latex"),
            ("Patient takes blood thinners: yes", "Patient takes blood thinners: no"),
            ("Emergency contact name: Tom", "Emergency contact name: Ann Lee"),
            ("Emergency contact name: Tom", "Emergency contact name:"),
            ("Option J", "Option K"),
            ("Item 30", "Item 31"),
            ("Result of the second sample: positive", "Result of the second sample: negative"),
            ("Your application was accepted", "Your application was rejected"),
            ("Sex of the patient: male", "Sex of the patient: female"),
            ("The order is complete", "The order is incomplete"),
            ("Place of birth: Denver", "Place of birth: Dover"),
            ("Next visit on Monday", "Next visit on Sunday"),
            ("Dose 1.5 mg", "Dose 15 mg"),
            ("Every Tuesday", "Every Thursday"),
            ("Expect an increase", "Expect a decrease"),
            ("Hypertension", "Hypotension"),
            ("Flat 12A", "Flat 12B"),
            ("Flat 12A", "Flat 12"),
            ("Unit 1a", "Unit 1b"),
            ("Balance -50", "Balance 50"),
            ("Blood group A+", "Blood group A-"),
            ("Blood group AB+", "Blood group AB-"),
            ("☑ Smoker", "☐ Smoker"),
            ("Open Monday–Friday", "Open Sunday–Friday"),
            ("Answer…yes—confirmed", "Answer…no—confirmed"),
            ("Born 3/11/1984", "Born 31/1/1984"),
            ("Rows 3 14", "Rows 31 4"),
            ("Children: -", "Children: 7"),
            ("जन्म १९६१", "जन्म १९८४"),
            ("పుట్టిన ౧౯౬౧", "పుట్టిన ౧౯౮౪"),
            ("IMG_2015.jpg", "IMG_2016.jpg"),
        ] {
            assert!(!is_alike(one, other) && !is_alike(other, one), "{one}");
        }
    }

    #[test]
    fn a_misread_line_does_not_stop_going_on() {
        for (one, other) in [
            ("This is a test", "Thisisa test"),
            ("When I", "When l"),
            ("Monday - Friday", "Monday-Friday"),
        ] {
            let mut text = numbered(1, 400);
            text[50] = one.into();
            let mut view = text.clone();
            view[50] = other.into();
            let rest = typed_after(&text[..200], &view).expect("goes on");
            let typed = text[..200].join("\r\n") + &rest;
            assert_eq!(typed, text.join("\r\n"));
            assert!(same_lines(&view, &typed));
            view.remove(51); // Beside a misread one, a line was missed.
            assert!(typed_after(&text[..200], &view).is_some());
            assert!(!same_lines(&view, &typed));
        }
    }

    #[test]
    fn readings_with_many_small_mistakes_are_still_compared() {
        let left: Vec<_> = (0..200).map(|n| format!("When I count the lines {n}")).collect();
        let right: Vec<_> = left.iter().map(|line| line.replace("I count", "lcount")).collect();
        let mut half = left.clone();
        half[..80].clone_from_slice(&right[..80]);
        assert_eq!(compared(&left, &half, Goal::Check).changed, 80);
    }

    /// Whether the check says that both have the same lines.
    fn same_lines(source: &[String], typed: &str) -> bool {
        let mut follower = Follower::new(typed, Goal::Check, usize::MAX);
        let read = follow(&mut follower, &source.join("\r\n"), 29);
        read.is_ok() && follower.differences.same_lines()
    }

    #[test]
    fn the_check_finds_a_hole_where_typing_went_on() {
        // The header of a form comes again further down, where the person had scrolled to.
        let header = ["Name of person", "Date of birth", "Address line"].map(String::from);
        let form = [&header[..], &numbered(1, 70), &header, &numbered(71, 370)].concat();
        let hole = [&header[..], &form[76..]].concat().join("\r\n");
        assert!(!same_lines(&form, &hole));
        assert!(same_lines(&form, &form.join("\r\n")));
        // The check reads one letter of each header wrong.
        let misread: Vec<_> = form.iter().map(|line| line.replace("birth", "blrth")).collect();
        assert!(!same_lines(&misread, &hole));
        assert!(same_lines(&misread, &form.join("\r\n")));
        // A long section comes again.
        let section = numbered(1, 100);
        let text = [&section[..], &numbered(201, 300), &section, &numbered(1001, 13_000)].concat();
        let hole = [&text[..100], &text[300..]].concat().join("\r\n");
        assert!(!same_lines(&text, &hole));
        // Every second line is the same.
        for (first, second) in [(40, 40), (40, 300), (100, 100)] {
            let records = |from: usize, to: usize| -> Vec<_> {
                (from..to).flat_map(|n| [format!("Customer {n}"), "Country India".into()]).collect()
            };
            let rest = records(first, first + second);
            let text = [&header[..], &records(0, first), &header, &rest].concat();
            let hole = [&header[..], &rest].concat().join("\r\n");
            assert!(!same_lines(&text, &hole), "{first} {second}");
        }
    }

    /// A filled form. Only the values differ from one person to the next.
    fn record(name: &str, born: &str, city: &str, blood: &str) -> Vec<String> {
        let labels = "Clinic of the north;Patient record;Emergency contact name: ;Born: ;Address;City: ;Phone at \
                      home;Phone at work;Insurance;Allergies: none;Blood group: ;Smoker: \
                      no;Medicines: none;Last visit;Next visit;Doctor in charge;Signature;End of \
                      record";
        let mut lines: Vec<_> = labels.split(';').map(String::from).collect();
        for (line, value) in [(2, name), (3, born), (5, city), (10, blood)] {
            lines[line].push_str(value);
        }
        lines
    }

    #[test]
    fn two_records_of_one_form_are_not_mixed() {
        let one = record("Ada Marlow", "3 May 1961", "Denver", "A");
        let other = record("Tom Reyes", "17 June 1984", "Boulder", "O");
        let both = [&one[..], &other].concat();
        for cut in 3..18 {
            for goal in [Goal::GoOn, Goal::GoOnFromStart] {
                // Another record shows now, or it comes first.
                for source in [&one, &both] {
                    let Some(rest) = typed_after_for(goal, &other[..cut], source) else { continue };
                    let typed = other[..cut].join("\r\n") + &rest;
                    let is_right = typed == source.join("\r\n");
                    assert!(is_right || !same_lines(source, &typed), "{cut}: {typed}");
                }
                // A few wrong letters don't matter.
                let mut misread = one.clone();
                misread[1] = "Patlent record".into();
                let rest = typed_after_for(goal, &one[..cut], &misread);
                let few = cut == 3 && goal == Goal::GoOn; // Then it starts from the top.
                assert_eq!(rest.is_none(), few, "{cut}");
            }
        }
    }

    #[test]
    fn the_beginning_is_not_taken_for_the_end_of_the_typed_text() {
        let header = ["Name of person", "Date of birth", "Address line"].map(String::from);
        let text = [&header[..], &numbered(1, 100), &header, &numbered(101, 400)].concat();
        let known = &text[73..106]; // Typing began in the middle, and ended after a header.
        for goal in [Goal::GoOn, Goal::GoOnFromStart] {
            let mut follower = Follower::new(&known.join("\r\n"), goal, 0);
            let went = follow(&mut follower, &text.join("\r\n"), 29);
            assert!(went.is_err() || !follower.reached_end());
        }
        let twice = [known, &text[3..]].concat().join("\r\n");
        assert!(!same_lines(&text, &twice));
    }

    #[test]
    fn from_the_start_repeated_sections_are_clear() {
        let text = [numbered(1, 195), numbered(1, 195), numbered(1, 195)].concat();
        for cut in [30, 195, 200, 400] {
            let known = text[..cut].join("\r\n");
            let mut follower = Follower::new(&known, Goal::GoOnFromStart, usize::MAX);
            let rest = follow(&mut follower, &text.join("\r\n"), 29).expect("found");
            assert!(follower.reached_end());
            assert_eq!(known + &rest, text.join("\r\n"), "{cut}");
        }
    }

    #[test]
    fn readings_that_differ_in_most_lines_are_compared_from_the_start() {
        let (left, mut right) = (numbered(1, 200), numbered(1, 200));
        right[..80].iter_mut().for_each(|line| *line = line.replace('w', "vv"));
        let found = compared(&left, &right, Goal::Check);
        assert_eq!((found.changed, found.missing, found.extra, found.above), (80, 0, 0, 0));
    }

    #[test]
    fn a_last_line_that_was_missed_is_not_found_elsewhere() {
        let mut text = numbered(1, 400);
        (text[199], text[202]) = ("}".into(), "}".into());
        let mut view = text[150..].to_vec();
        view.remove(49);
        assert_eq!(typed_after(&text[..200], &view), None);
    }

    #[test]
    fn a_few_lines_are_a_beginning_only_at_the_beginning() {
        let mut text = numbered(1, 400);
        text[39] = "Introduction".into();
        assert_eq!(typed_after(&["Introduction".into()], &text), None);
        assert!(typed_after(&text[..1], &text).is_some_and(|rest| rest.starts_with("\r\n2 ")));
        assert!(typed_after(&text[..2], &text).is_some_and(|rest| rest.starts_with("\r\n3 ")));
    }

    #[test]
    fn a_view_that_ends_before_the_known_text_is_not_its_end() {
        let text = numbered(1, 200);
        assert_eq!(typed_after(&text, &text[149..180]), None);
        assert_eq!(typed_after(&text, &text[149..]), Some(String::new()));
    }

    #[test]
    fn lines_above_the_beginning_are_counted() {
        let mut follower = Follower::new(&numbered(150, 300).join("\r\n"), Goal::Check, 1000);
        follow(&mut follower, &numbered(1, 300).join("\r\n"), 40).expect("found");
        assert!(follower.differences.none());
        assert_eq!(follower.differences.above, 149);
    }

    #[test]
    fn a_wholly_different_text_ends_soon() {
        let left: Vec<_> = (0..20_000).map(|n| format!("left {n}")).collect();
        let right: Vec<_> = (0..20_000).map(|n| format!("right {n}")).collect();
        let found = compared(&left, &right, Goal::Exact);
        assert!(found.said("left", "right").ends_with("I stopped counting there."), "{found:?}");
    }

    proptest! {
        #[test]
        fn any_lines_can_be_compared(one in "\\PC{0,60}", other in "\\PC{0,60}") {
            prop_assert!(is_alike(&one, &one));
            is_alike(&one, &other);
        }

        #[test]
        fn exact_comparison_finds_any_difference(
            left in "([ab] ?|\n|\r\n){0,30}", right in "([ab] ?|\n|\r\n){0,30}", size in 1usize..6
        ) {
            let plain = |text: &str| text.replace("\r\n", "\n");
            let mut follower = Follower::new(&left, Goal::Exact, 0);
            follow(&mut follower, &right, size).expect("compared");
            let same = plain(&left) == plain(&right);
            prop_assert_eq!(follower.differences.none(), same);
        }
        #[test]
        fn any_text_checked_against_itself_is_the_same(
            text in proptest::collection::vec("[ab{}0-9]{0,4}", 1..90), again in 1usize..6
        ) {
            let text: Vec<_> = std::iter::repeat_n(text, again).flatten().collect();
            prop_assume!(text.iter().any(|line| !line.is_empty()));
            let found = compared(&text, &text, Goal::Check);
            prop_assert!(found.none() && found.above == 0, "{:?}", found);
        }
        /// Texts with many lines that are the same, seen from any place, also after a gap.
        /// Going on types the right rest or nothing, or the check says that it went wrong.
        #[test]
        fn going_on_never_leaves_a_hole_unsaid(
            lines in proptest::collection::vec(0usize..12, 20..200), cut in 1usize..200,
            from in 0usize..200, missed in proptest::collection::vec(0usize..400, 0..3),
            begin in 0usize..100, from_start in any::<bool>()
        ) {
            let text: Vec<_> = lines.iter().map(|n| format!("line {}", n * n)).collect();
            let cut = cut.min(text.len());
            let begin = if begin < cut { begin } else { 0 };
            let from = if from_start { 0 } else { from.min(text.len() - 1) };
            let mut view = text[from..].to_vec();
            for line in missed {
                if line < view.len() && view.len() > 1 {
                    view.remove(line); // Recognition missed a line.
                }
            }
            let goal = if from_start { Goal::GoOnFromStart } else { Goal::GoOn };
            let rest = typed_after_for(goal, &text[begin..cut], &view);
            if let Some(rest) = rest.filter(|rest| !rest.is_empty()) {
                let typed = text[begin..cut].join("\r\n") + &rest;
                let is_right = typed == text.join("\r\n");
                prop_assert!(is_right || !same_lines(&text, &typed), "{typed}");
            }
        }
        #[test]
        fn any_split_of_a_text_goes_on_whole(cut in ENOUGH..300, from in 0usize..250) {
            let text = numbered(1, 300);
            let from = from.min(cut - ENOUGH);
            let known = text[..cut].join("\r\n");
            let mut follower = Follower::new(&known, Goal::GoOn, 0);
            let rest = follow(&mut follower, &text[from..].join("\r\n"), 31).expect("found");
            prop_assert_eq!(known + &rest, text.join("\r\n"));
        }
    }
}
