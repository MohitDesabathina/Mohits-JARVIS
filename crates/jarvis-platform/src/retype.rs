//! Enters a long text in a page block by block, and checks the result.
#![cfg_attr(not(windows), allow(dead_code))]

use std::hash::{DefaultHasher, Hasher};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

use jarvis_core::retype::Side;

use crate::follow::{Differences, Follower, Goal};

/// UTF-16 units in one block. Larger ones are faster, but a stop waits for the
/// block under way.
const BLOCK: usize = 4 << 20;
/// About 2 million lines of 60 letters.
pub const MOST: usize = 128 << 20;

const RETURN: u16 = b'\r' as u16;
const NEWLINE: u16 = b'\n' as u16;

/// Where a text area is on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub left: i32,
    pub right: i32,
}

/// Window borders may overlap this much.
const BORDER: i32 = 40;

/// The left and the right one, if there are exactly two and they are side by side.
pub fn side_by_side(places: &[Place], names: &[String]) -> Result<(usize, usize), String> {
    let [one, two] = places else {
        let seen = if names.is_empty() { "none".into() } else { names.join(", ") };
        return Err(format!(
            "I need exactly two windows side by side, and I see: {seen}. Minimize any others."
        ));
    };
    if one.right - BORDER <= two.left {
        Ok((0, 1))
    } else if two.right - BORDER <= one.left {
        Ok((1, 0))
    } else {
        Err("The two windows overlap. Put them side by side, then ask again.".into())
    }
}

/// The text area of a window, in UTF-16.
pub trait Page {
    fn length(&self) -> Result<usize, String>;
    fn read(&self) -> Result<Vec<u16>, String>;
    /// Adds text where this many places, as the text area counts them, come after it.
    fn insert(&self, text: &[u16], tail: usize) -> Result<(), String>;
    /// The place of the cursor, or the end of what is selected.
    fn cursor(&self) -> Result<usize, String>;
    /// The place at the end of the text. The cursor stays where it is.
    fn end(&self) -> Result<usize, String>;
    fn counting(&self) -> Counting;
    fn remember(&self, mark: Mark);
    fn remembered(&self) -> Option<Mark>;
}

/// What a text area counts to say where in its text something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counting {
    /// Bytes of UTF-8.
    Bytes,
    /// UTF-16 units.
    Units,
    /// The same, with each line ending as one. The end may count as one more.
    Joined,
}

impl Counting {
    fn places(self, text: &[u16]) -> usize {
        match self {
            Self::Bytes => char::decode_utf16(text.iter().copied())
                .map(|letter| letter.map_or(3, char::len_utf8))
                .sum(),
            Self::Units => text.len(),
            Self::Joined => plain(text).count(),
        }
    }

    /// Whether `end` can be the place at the end of the text. If not, places in it can't be
    /// told, as in a file with broken letters.
    fn fits(self, text: &[u16], end: usize) -> bool {
        let places = self.places(text);
        end == places || self == Self::Joined && end == places + 1
    }

    /// How many units come before a place. `None` if that is inside a letter or line ending.
    fn index(self, text: &[u16], place: usize) -> Option<usize> {
        let at = match self {
            Self::Bytes => {
                let (mut bytes, mut units) = (0, 0);
                for letter in char::decode_utf16(text.iter().copied()) {
                    if bytes >= place {
                        break;
                    }
                    let letter = letter.ok()?;
                    (bytes, units) = (bytes + letter.len_utf8(), units + letter.len_utf16());
                }
                (bytes == place).then_some(units)?
            }
            Self::Units => place,
            // Beyond the last letter there is only the end.
            Self::Joined => cut(text, place).unwrap_or(text.len()),
        };
        let is = |at: usize, unit| text.get(at) == Some(&unit);
        let splits = at > 0 && is(at - 1, RETURN) && is(at, NEWLINE);
        (at <= text.len() && !splits).then_some(at)
    }
}

/// Which part of a text area JARVIS typed, to go on there. It holds none of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mark {
    /// How much comes before it and how much it is, with each line ending as one.
    head: usize,
    typed: usize,
    /// Of both. If they changed, the mark is worth nothing. What comes after may change.
    hash: u64,
    /// The size and hash with one more block, which the window took too long for. It may
    /// have come later.
    late: Option<(usize, u64)>,
    /// Of only what was typed.
    own: u64,
    /// The size and hash of what came after.
    after: (usize, u64),
}

impl Mark {
    /// Where the typed part begins and ends in a text, with each line ending as one, and the
    /// hash of what came after it before.
    fn find(&self, there: &[u16]) -> Option<(usize, usize, u64)> {
        let hash = |part: Option<&[u16]>| part.map(|part| hash(part.iter().copied()));
        let (size, after) = self.after;
        // One's own text may begin as the late block does. Then more would be missing.
        let late = self.late.filter(|(typed, was)| {
            let to = self.head + typed;
            hash(there.get(..to)) == Some(*was) && hash(there.get(to..)) == Some(after)
        });
        if let Some((typed, _)) = late {
            return Some((self.head, self.head + typed, after));
        }
        let to = self.head + self.typed;
        if hash(there.get(..to)) == Some(self.hash) {
            return Some((self.head, to, after));
        }
        // Text above it may have changed. Then it is as far from the end as before.
        let to = there.len().checked_sub(size)?;
        let from = to.checked_sub(self.typed).filter(|_| self.typed > 0)?;
        let is_same =
            hash(there.get(from..to)) == Some(self.own) && hash(there.get(to..)) == Some(after);
        is_same.then_some((from, to, after))
    }
}

fn hash(text: impl Iterator<Item = u16>) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.for_each(|unit| hasher.write_u16(unit));
    hasher.finish()
}

/// Where the first `count` units end, with each line ending counted as one.
pub fn cut(text: &[u16], count: usize) -> Option<usize> {
    let mut at = 0;
    for _ in 0..count {
        let pair = text.get(at..at + 2) == Some(&[RETURN, NEWLINE]);
        at += if pair { 2 } else { 1 };
    }
    (at <= text.len()).then_some(at)
}

/// A place to type in a text area. Each line ending is one newline here, so that two of them
/// that meet stay two.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spot {
    /// Other text before it.
    head: Vec<u16>,
    /// What was typed there so far.
    pub typed: Vec<u16>,
    after: Vec<u16>,
    tail: usize,
    /// Whether what comes after changed since the last run, as when the person typed on.
    pub has_new_after: bool,
}

impl Spot {
    /// Where typing may go on: after what JARVIS typed last, or else after all of the text.
    pub fn to_go_on(target: &impl Page) -> Result<Self, String> {
        let there = target.read()?;
        let last =
            target.remembered().and_then(|mark| mark.find(&plain(&there).collect::<Vec<_>>()));
        if let Some((from, to, was)) = last
            && let Some((from, to)) = cut(&there, from).zip(cut(&there, to))
            && let Some(tail) = Self::tail(target, &there, to)?
        {
            let part = |range: Range<usize>| plain(&there[range]).collect();
            let (head, typed, after) = (part(0..from), part(from..to), part(to..there.len()));
            let has_new_after = hash(plain(&there[to..])) != was;
            return Ok(Self { head, typed, after, tail, has_new_after });
        }
        Ok(Self { typed: plain(&there).collect(), ..Self::default() })
    }

    /// How many places come after the first `at` units.
    fn tail(target: &impl Page, there: &[u16], at: usize) -> Result<Option<usize>, String> {
        if at == there.len() {
            return Ok(Some(0));
        }
        let (counting, end) = (target.counting(), target.end()?);
        let place = counting.places(&there[..at]);
        Ok(counting.fits(there, end).then(|| end - place))
    }

    /// At the cursor. If that isn't known, at the end.
    pub fn at_cursor(target: &impl Page) -> Result<Self, String> {
        let there = target.read()?;
        let (cursor, end) = (target.cursor()?, target.end()?);
        let counting = target.counting();
        let known = counting.fits(&there, end).then(|| counting.index(&there, cursor)).flatten();
        let at = known.unwrap_or(there.len());
        let tail = if at == there.len() { 0 } else { end - cursor };
        let (head, after) = there.split_at(at);
        let part = |text| plain(text).collect();
        Ok(Self { head: part(head), after: part(after), tail, ..Self::default() })
    }

    /// Counts what comes next as typed if the text goes on like that, as when the person
    /// typed on by hand. A few letters may be the same by chance, so whole lines count, or all
    /// that comes.
    fn skip_same(self, rest: &[u16], target: &impl Page) -> Result<Self, String> {
        let same = plain(rest).zip(&self.after).take_while(|(one, two)| one == *two).count();
        let is_all = same == self.after.len();
        let lines = self.after[..same].iter().rposition(|unit| *unit == NEWLINE);
        let count = if is_all { same } else { lines.map_or(0, |at| at + 1) };
        let there = target.read()?;
        let has_letter = self.after[..count].iter().any(|unit| *unit != NEWLINE);
        if !self.has_new_after || !has_letter || !plain(&there).eq(self.all()) {
            return Ok(self);
        }
        let at = cut(&there, self.head.len() + self.typed.len() + count);
        let at = at.unwrap_or(there.len());
        let Some(tail) = Self::tail(target, &there, at)? else { return Ok(self) };
        let Self { head, mut typed, mut after, .. } = self;
        typed.extend(after.drain(..count));
        Ok(Self { head, typed, after, tail, has_new_after: false })
    }

    /// Whether the first line of a text that has one is somewhere in the text around here.
    fn has_first_line_of(&self, text: &[u16]) -> bool {
        let line = |text: &[u16]| {
            text.split(|unit| [RETURN, NEWLINE].contains(unit))
                .map(<[_]>::to_vec)
                .collect::<Vec<_>>()
        };
        // Typing begins at the cursor, so its first line may have joined another one.
        line(text).iter().find(|line| !line.is_empty()).is_some_and(|first| {
            line(&self.head).iter().any(|line| line.ends_with(first))
                || line(&self.after)
                    .iter()
                    .any(|line| line.starts_with(first) || line.ends_with(first))
        })
    }

    fn all(&self) -> Vec<u16> {
        [&self.head[..], &self.typed, &self.after].concat()
    }

    /// What comes before the place and what was typed there.
    fn until_here(&self) -> impl Iterator<Item = u16> {
        self.head.iter().chain(&self.typed).copied()
    }

    /// How many lines are above what is typed here.
    pub fn above(&self) -> usize {
        finished_lines(&self.head)
    }

    /// For the end of "I typed 5 lines into the left window".
    pub fn said(&self) -> &'static str {
        match (self.head.is_empty(), self.after.is_empty()) {
            (true, true) => "",
            (false, true) => ", after the text that was there",
            _ => ", where your cursor was",
        }
    }
}

/// The first `size` units or a little less, never half a character or line ending.
fn block(text: &[u16], size: usize) -> &[u16] {
    let Some(next) = text.get(size) else { return text };
    let last = text[size - 1];
    let pair = (0xD800..0xDC00).contains(&last) && (0xDC00..0xE000).contains(next);
    let ending = last == RETURN && *next == NEWLINE;
    &text[..size - usize::from(pair || ending)]
}

/// The text with each kind of line ending as one newline.
fn plain(text: &[u16]) -> impl Iterator<Item = u16> {
    text.iter().enumerate().filter_map(|(index, unit)| match *unit {
        NEWLINE if index > 0 && text[index - 1] == RETURN => None,
        RETURN => Some(NEWLINE),
        unit => Some(unit),
    })
}

fn finished_lines(text: &[u16]) -> usize {
    plain(text).filter(|unit| *unit == NEWLINE).count()
}

fn lines(text: &[u16]) -> usize {
    finished_lines(text)
        + usize::from(text.last().is_some_and(|last| ![RETURN, NEWLINE].contains(last)))
}

pub fn counted(count: usize, what: &str) -> String {
    let digits = count.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    format!("{text} {what}{}", if count == 1 { "" } else { "s" })
}

/// Whether a program, by its file name, is a web browser.
pub fn is_browser(program: &str) -> bool {
    ["chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "iexplore"]
        .contains(&program)
}

/// Whether an address is a page of ChatGPT or Claude.
pub fn is_assistant_page(address: &str) -> bool {
    let address = address.to_ascii_lowercase();
    let rest = address.split_once("://").map_or(address.as_str(), |(_, rest)| rest);
    let host = rest.split(['/', '?', '#', ':']).next().unwrap_or_default();
    ["chatgpt.com", "chat.openai.com", "claude.ai"]
        .iter()
        .any(|site| host.strip_suffix(site).is_some_and(|sub| sub.is_empty() || sub.ends_with('.')))
}

/// What of the text is still to be typed after what is there already. `None` if that
/// isn't the beginning of the text.
pub fn rest_after<'a>(text: &'a [u16], there: &[u16]) -> Option<&'a [u16]> {
    let mut at = 0;
    for unit in plain(there) {
        let next = *text.get(at)?;
        let size = if next == RETURN && text.get(at + 1) == Some(&NEWLINE) { 2 } else { 1 };
        if (if next == RETURN { NEWLINE } else { next }) != unit {
            return None;
        }
        at += size;
    }
    Some(&text[at..])
}

/// What to say when typing stopped. `grew` is whether some of the text is there now.
pub fn stopped(why: &str, grew: bool) -> String {
    if grew { format!("{why} Ask again, and I'll go on from there.") } else { why.into() }
}

/// The result of typing from a picture and then checking it. `done` says what was typed.
/// Going on at a wrong place would leave a hole or type lines twice, so then every line must
/// be there once.
pub fn checked(
    done: &str,
    went_on: bool,
    from: Side,
    found: Result<Differences, String>,
) -> Result<String, String> {
    let source = from.name();
    match found {
        Ok(found) if went_on && !found.same_lines() => {
            let target = from.other().name();
            let only_above = found.above > 0
                && found.missing + found.extra == 0
                && !found.other
                && found.same > 0;
            let why = if only_above {
                format!(
                    "But the {target} window's text begins further down than the {source} \
                     window's, so I can't be sure that I went on at the right place. If you \
                     began there yourself, it may be right."
                )
            } else {
                "But I'm not sure that I went on at the right place. Some lines may be missing, \
                 there twice or from another text."
                    .into()
            };
            Err(format!(
                "{done} {why} {} Look at that place in the {target} window.",
                compared(&found, from)
            ))
        }
        Ok(found) => {
            let more = if went_on && found.changed > 0 {
                " If I went on after a similar text, such as another record of the same form, \
                 the lines that differ may be from that one."
            } else {
                ""
            };
            Ok(format!(
                "{done} Then I read the {source} window again to check. {}{more}",
                compared(&found, from)
            ))
        }
        Err(why) if went_on => Err(format!(
            "{done} But I couldn't finish checking it, so look at the place where I went on. {why}"
        )),
        Err(why) => Ok(format!("{done} But I couldn't finish checking them. {why}")),
    }
}

/// What a comparison with a picture found.
pub fn compared(found: &Differences, from: Side) -> String {
    const NOT_SEEN: &str = "I can't check spaces at the start of a line and empty lines this way";
    let (source, target) = (from.name(), from.other().name());
    let mut said = if found.none() {
        format!(
            "Both readings have the same words in all {}. {NOT_SEEN}, or find a mistake that I \
             make both times, so look at what matters yourself.",
            counted(found.same, "line")
        )
    } else {
        format!(
            "Not everything matches: {} I may have misread either time, so look at those lines. \
             {NOT_SEEN}.",
            found.said(target, source)
        )
    };
    if found.above > 0 {
        let above = counted(found.above, "line");
        said += &format!(
            " The {source} window also has {above} above the place where the typed text begins."
        );
    }
    said
}

/// Said after going on if the text after that place had changed.
pub const TYPED_ON: &str = " There was new text after that place. If you had typed on there \
                            yourself, it is there twice now.";

/// Said if everything was typed although an earlier run may have typed some.
pub const TWICE: &str = " If some of it was there already, it is there twice now.";

/// Types a text of which every character is known: what is missing after an earlier run, or
/// else all of it at the cursor.
pub fn enter(
    text: &[u16],
    target: &impl Page,
    to: Side,
    stop: &AtomicBool,
) -> Result<String, String> {
    in_blocks(text, target, to, stop, BLOCK)
}

fn in_blocks(
    text: &[u16],
    target: &impl Page,
    to: Side,
    stop: &AtomicBool,
    block: usize,
) -> Result<String, String> {
    let to_name = to.name();
    if text.is_empty() {
        return Err(format!("The {} window has no text.", to.other().name()));
    }
    let spot = Spot::to_go_on(target)?;
    let spot = match rest_after(text, &spot.typed) {
        Some(rest) => spot.skip_same(rest, target)?,
        None => spot,
    };
    let before = counted(lines(&spot.typed), "line");
    // All of it, and then text of one's own.
    let ends = |unit: Option<&u16>| unit.is_some_and(|unit| [RETURN, NEWLINE].contains(unit));
    let has_more =
        rest_after(&spot.typed, text).is_some_and(|more| ends(text.last()) || ends(more.first()));
    let (spot, rest, goes_on) = match rest_after(text, &spot.typed) {
        Some([]) => {
            return Ok(format!(
                "The {to_name} window has all of it already: {before}, and every character \
                 matches."
            ));
        }
        Some(rest) if !spot.typed.is_empty() => (spot, rest, true),
        None if has_more => {
            let count = counted(lines(text), "line");
            return Ok(format!(
                "The {to_name} window has all of it already: {count}, and every character \
                 matches. Your own text comes after them."
            ));
        }
        _ => (Spot::at_cursor(target)?, text, false),
    };
    let place = spot.said();
    let typed_on = if goes_on && spot.has_new_after { TYPED_ON } else { "" };
    let twice = if !goes_on && spot.has_first_line_of(text) { TWICE } else { "" };
    let mut typist = Typist::new(target, spot, to, stop)?;
    typist.block = block;
    typist.add(rest)?;
    let count = typist.finish()?;
    Ok(if goes_on {
        format!(
            "I went on after the {before} that were there. The {to_name} window now has {count}, \
             and I checked that every character matches.{typed_on}"
        )
    } else {
        format!(
            "I typed {count} into the {to_name} window{place} and checked that every character \
             matches.{twice}"
        )
    })
}

/// Compares two whole texts.
pub fn compare(copy: &[u16], source: &[u16], copy_is: Side) -> Result<String, String> {
    let (known, other) = (copy_is.name(), copy_is.other().name());
    if plain(copy).eq(plain(source)) {
        let count = counted(lines(copy), "line");
        return Ok(format!(
            "Everything is correct. Both windows have the same {count}, and every character \
             matches."
        ));
    }
    let mut follower = Follower::new(&String::from_utf16_lossy(copy), Goal::Exact, 0);
    follower.add(&String::from_utf16_lossy(source))?;
    follower.finish()?;
    if follower.differences.none() {
        return Ok("The two windows differ only in how a broken character is written.".into());
    }
    Ok(format!("Not everything matches. {}", follower.differences.said(known, other)))
}

/// Whether a control handed over all the text it said it has.
pub fn is_whole(text: &[u16], length: usize) -> bool {
    // The length may count two units for a line ending that is only one.
    let pairs = text.windows(2).filter(|two| **two == [RETURN, NEWLINE]).count();
    text.len() + finished_lines(text) - pairs >= length
}

/// Where typing from a picture begins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begin {
    /// After what was typed before. The place should be in view.
    InView,
    /// The same, reading from the beginning.
    FromStart,
    /// At the cursor, because the target is empty or has other text.
    AtCursor,
}

impl Begin {
    /// What to try next if the place wasn't found and nothing was typed. `had_trouble` is
    /// whether the window itself was the reason. Then nothing says that the texts differ.
    pub fn next(self, had_trouble: bool) -> Option<Self> {
        match self {
            Self::InView => Some(Self::FromStart),
            Self::FromStart if !had_trouble => Some(Self::AtCursor),
            _ => None,
        }
    }
}

/// Types into one place of a text area, as text becomes known.
pub struct Typist<'a, P: Page> {
    target: &'a P,
    to: Side,
    stop: &'a AtomicBool,
    block: usize,
    spot: Spot,
    length: usize,
    grew: bool,
    /// The block under way, until it is seen to be there.
    late: Option<Vec<u16>>,
}

/// However it ended, the next run can go on there.
impl<P: Page> Drop for Typist<'_, P> {
    fn drop(&mut self) {
        if self.grew || self.late.is_some() {
            let Spot { head, typed, after, .. } = &self.spot;
            let after = (after.len(), hash(after.iter().copied()));
            let own = hash(typed.iter().copied());
            let late = self.late.as_ref().map(|block| {
                let all = self.spot.until_here().chain(block.iter().copied());
                (typed.len() + block.len(), hash(all))
            });
            let (head, typed) = (head.len(), typed.len());
            let hash = hash(self.spot.until_here());
            self.target.remember(Mark { head, typed, hash, late, own, after });
        }
    }
}

impl<'a, P: Page> Typist<'a, P> {
    pub fn new(target: &'a P, spot: Spot, to: Side, stop: &'a AtomicBool) -> Result<Self, String> {
        let length = target.length()?;
        Ok(Self { target, to, stop, block: BLOCK, spot, length, grew: false, late: None })
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// The place with what was typed, if nothing else changed there.
    pub fn held(&self) -> Result<Spot, String> {
        if plain(&self.target.read()?).eq(self.spot.all()) {
            return Ok(self.spot.clone());
        }
        let (to, so_far) = (self.to.name(), self.so_far());
        Err(format!("The {to} window changed, so I stopped after {so_far}."))
    }

    pub fn so_far(&self) -> String {
        counted(finished_lines(&self.spot.typed), "line")
    }

    pub fn add(&mut self, text: &[u16]) -> Result<(), String> {
        let to = self.to.name();
        if self.spot.typed.len() + text.len() > MOST {
            let (from, most) = (self.to.other().name(), counted(MOST, "character"));
            return Err(format!("The {from} window's text is too long. I can type up to {most}."));
        }
        let mut left = text;
        while !left.is_empty() {
            if self.stopped() {
                let so_far = self.so_far();
                return Err(format!("You stopped this. The {to} window has the first {so_far}."));
            }
            // The person may type there, or open another file in it, while this runs.
            if self.target.length()? != self.length {
                let so_far = self.so_far();
                return Err(format!("The {to} window changed, so I stopped after {so_far}."));
            }
            let next = block(left, self.block);
            self.late = Some(plain(next).collect());
            let inserted = self.target.insert(next, self.spot.tail);
            inserted.map_err(|why| {
                let so_far = self.so_far();
                format!(
                    "{why} The {to} window has only part of the text: {so_far}, or a little more."
                )
            })?;
            let grown = self.target.length()?;
            if grown <= self.length {
                let so_far = self.so_far();
                return Err(format!("The {to} window took no more text after {so_far}."));
            }
            self.length = grown;
            self.spot.typed.extend(self.late.take().unwrap_or_default());
            self.grew = true;
            left = &left[next.len()..];
        }
        Ok(())
    }

    /// Checks all of it, and returns how many lines there are.
    pub fn finish(self) -> Result<String, String> {
        let (from, to) = (self.to.other().name(), self.to.name());
        if self.spot.typed.is_empty() {
            return Err(format!("The {from} window has no text."));
        }
        let count = counted(lines(&self.spot.typed), "line");
        let done = format!("I typed {count} into the {to} window");
        if self.stopped() {
            return Err(format!("{done}. You stopped me checking them."));
        }
        let written =
            self.target.read().map_err(|why| format!("{done}, but couldn't check them. {why}"))?;
        if plain(&written).eq(self.spot.all()) {
            Ok(count)
        } else {
            Err(format!("{done}, but the text there isn't the same."))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use proptest::prelude::*;

    use super::*;

    type Trouble = fn(&Paper) -> Result<(), String>;

    #[derive(Default)]
    struct Paper {
        text: RefCell<Vec<u16>>,
        blocks: Cell<usize>,
        /// How many units come after the cursor. Here each counts as one place.
        after_cursor: Cell<usize>,
        mark: Cell<Option<Mark>>,
        /// It doesn't answer once this many blocks are in.
        silent_after: Cell<Option<usize>>,
        /// What goes wrong once this many blocks are in.
        trouble: Option<(usize, Trouble)>,
    }
    impl Paper {
        fn with(text: &str) -> Self {
            Self { text: RefCell::new(text.encode_utf16().collect()), ..Self::default() }
        }
        fn failing(after: usize, how: Trouble) -> Self {
            Self { trouble: Some((after, how)), ..Self::default() }
        }
        fn text(&self) -> String {
            String::from_utf16(&self.text.borrow()).expect("whole characters")
        }
    }
    impl Page for Paper {
        fn length(&self) -> Result<usize, String> {
            if self.silent_after.get().is_some_and(|blocks| self.blocks.get() >= blocks) {
                return Err("The window stopped answering.".into());
            }
            Ok(self.text.borrow().len())
        }
        fn read(&self) -> Result<Vec<u16>, String> {
            Ok(self.text.borrow().clone())
        }
        fn cursor(&self) -> Result<usize, String> {
            Ok(self.end()? - self.after_cursor.get())
        }
        fn end(&self) -> Result<usize, String> {
            self.length()
        }
        fn counting(&self) -> Counting {
            Counting::Units
        }
        fn remember(&self, mark: Mark) {
            self.mark.set(Some(mark));
        }
        fn remembered(&self) -> Option<Mark> {
            self.mark.get()
        }
        fn insert(&self, text: &[u16], tail: usize) -> Result<(), String> {
            String::from_utf16(text).expect("no block splits a character");
            self.blocks.set(self.blocks.get() + 1);
            if let Some((after, how)) = self.trouble
                && self.blocks.get() > after
            {
                return how(self);
            }
            let at = self.text.borrow().len() - tail;
            self.text.borrow_mut().splice(at..at, text.iter().copied());
            Ok(())
        }
    }

    fn run(source: &Paper, target: &Paper) -> Result<String, String> {
        in_blocks(&source.text.borrow(), target, Side::Left, &AtomicBool::new(false), 4)
    }

    #[test]
    fn types_it_all_and_says_so() {
        let (source, target) = (Paper::with("one\r\ntwo 🙂\r\n\r\nதtelugu తె"), Paper::default());
        let said = run(&source, &target).expect("typed");
        assert_eq!(target.text(), source.text());
        assert!(target.blocks.get() > 3);
        assert_eq!(
            said,
            "I typed 4 lines into the left window and checked that every character matches."
        );
    }

    #[test]
    fn text_of_ones_own_stays_and_typing_begins_at_the_cursor() {
        for (tail, all, place) in [
            (0, "my notes\r\none\r\ntwo\r\nthree", ", after the text that was there"),
            (5, "my \r\none\r\ntwo\r\nthreenotes", ", where your cursor was"),
            (8, "\r\none\r\ntwo\r\nthreemy notes", ", where your cursor was"),
        ] {
            let target = Paper::with("my notes");
            target.after_cursor.set(tail);
            let said = run(&Paper::with("\r\none\r\ntwo\r\nthree"), &target).expect("typed");
            assert_eq!(target.text(), all);
            assert!(said.contains(&format!("window{place} and checked")), "{said}");
        }
        assert!(run(&Paper::default(), &Paper::default()).expect_err("empty").contains("no text"));
    }

    #[test]
    fn a_stop_in_the_middle_goes_on_there_wherever_the_cursor_is() {
        let text = "one\r\ntwo\r\nthree\r\nfour\r\n";
        let source = Paper::with(text);
        let target = Paper {
            trouble: Some((3, |_| Err("The window closed.".into()))),
            ..Paper::with("mine\r\nand mine")
        };
        target.after_cursor.set(8);
        run(&source, &target).expect_err("trouble");
        let so_far = target.text();
        assert!(so_far.len() > 16 && so_far.ends_with("and mine"), "{so_far}");
        let target = Paper { trouble: None, ..target };
        target.after_cursor.set(1);
        let said = run(&source, &target).expect("typed");
        assert!(said.starts_with("I went on after"), "{said}");
        assert_eq!(target.text(), format!("mine\r\n{text}and mine"));
        // And once more there is nothing to do.
        let said = run(&source, &target).expect("done");
        assert!(said.contains("has all of it already: 4 lines"), "{said}");
        // More text after it changes nothing.
        target.text.borrow_mut().push(b'!' as u16);
        run(&source, &target).expect("done");
        assert_eq!(target.text(), format!("mine\r\n{text}and mine!"));
        // After a change in it the mark counts no more, and nothing is overwritten.
        target.text.borrow_mut()[6] = b'O' as u16;
        run(&source, &target).expect("typed");
        let changed = text.replacen('o', "O", 1);
        assert_eq!(target.text(), format!("mine\r\n{changed}and mine{text}!"));
    }

    #[test]
    fn finds_the_cursor_however_a_text_area_counts() {
        let text: Vec<u16> = "a\r\n\u{ba4}🙂b".encode_utf16().collect();
        let counts = [Counting::Units, Counting::Joined, Counting::Bytes];
        for (units, places) in [(0, [0, 0, 0]), (1, [1, 1, 1]), (3, [3, 2, 3]), (7, [7, 6, 11])] {
            for (counting, place) in counts.into_iter().zip(places) {
                assert_eq!(counting.index(&text, place), Some(units), "{counting:?}");
                assert_eq!(counting.places(&text[..units]), place, "{counting:?}");
            }
        }
        // Rich text may count its end as one more place.
        assert!(Counting::Joined.fits(&text, 6) && Counting::Joined.fits(&text, 7));
        assert_eq!(Counting::Joined.index(&text, 7), Some(7));
        assert!(!Counting::Units.fits(&text, 8) && !Counting::Bytes.fits(&text, 10));
        // Inside a letter or a line ending.
        assert_eq!(Counting::Bytes.index(&text, 4), None);
        assert_eq!(Counting::Units.index(&text, 2), None);
    }

    #[test]
    fn a_block_that_comes_late_and_lines_typed_by_hand_are_not_repeated() {
        let text = "aaa\r\nbbb\r\nccc\r\nddd\r\n";
        // (own text, what comes after the stop, how much text of one's own is after that)
        for (own, came, more) in [
            ("", "", ""),
            ("", "c\r\n", ""),
            ("own ", "c\r\n", "c and mine"),
            ("own ", "c\r\nddd\r\n", ""),
            ("own ", "c\r\nddd\r\n", "\r\nmine"),
            ("", "c\r\nddd", ""),
        ] {
            let stopped = Paper { trouble: Some((3, |_| Err("Late.".into()))), ..Paper::with(own) };
            run(&Paper::with(text), &stopped).expect_err("late");
            let so_far = stopped.text();
            assert!(so_far.ends_with("bbb\r\nc") || so_far.ends_with("bbb\r\ncc"), "{so_far:?}");
            let came = if came.is_empty() {
                ""
            } else {
                &format!("{}{came}", &"c"[..usize::from(so_far.ends_with("\nc"))])
            };
            let target = Paper { trouble: None, ..stopped };
            target.text.borrow_mut().extend(format!("{came}{more}").encode_utf16());
            let said = run(&Paper::with(text), &target).expect("typed");
            assert_eq!(target.text(), format!("{own}{text}{more}"), "{came:?}: {said}");
        }
        // Text that was after the cursor all along is one's own, even if it reads the same.
        let target =
            Paper { trouble: Some((3, |_| Err("Late.".into()))), ..Paper::with("cc\r\nddd") };
        target.after_cursor.set(7);
        run(&Paper::with(text), &target).expect_err("late");
        let target = Paper { trouble: None, ..target };
        run(&Paper::with(text), &target).expect("typed");
        assert_eq!(target.text(), format!("{text}cc\r\nddd"));
        // A block that came after the window gave up, before text of one's own.
        let late = |paper: &Paper| {
            let at = paper.text.borrow().len() - 4;
            paper.text.borrow_mut().splice(at..at, "aaa".encode_utf16());
            Err("Late.".into())
        };
        let target = Paper { trouble: Some((0, late)), ..Paper::with("mine") };
        target.after_cursor.set(4);
        run(&Paper::with("aaa\r\nbbb"), &target).expect_err("late");
        assert_eq!(target.text(), "aaamine");
        let target = Paper { trouble: None, ..target };
        run(&Paper::with("aaa\r\nbbb"), &target).expect("typed");
        assert_eq!(target.text(), "aaa\r\nbbbmine");
    }

    #[test]
    fn says_when_lines_may_be_there_twice() {
        for (own, twice) in [
            ("mine\r\none\r\ntwo", true),
            ("mineone\r\ntwo\r\n", true),
            ("mine\r\nand mine", false),
        ] {
            let said = run(&Paper::with("one\r\ntwo\r\nthree"), &Paper::with(own));
            assert_eq!(said.is_ok_and(|said| said.ends_with(TWICE)), twice, "{own}");
        }
    }

    #[test]
    fn typing_on_differently_by_hand_is_said() {
        let text = "aaa\r\nbbb\r\nccc\r\nddd\r\n";
        for (more, is_said) in [("c \r\nddd\r\n", true), ("", false)] {
            let target = Paper { trouble: Some((3, |_| Err("Late.".into()))), ..Paper::default() };
            run(&Paper::with(text), &target).expect_err("late");
            let target = Paper { trouble: None, ..target };
            target.text.borrow_mut().extend(more.encode_utf16());
            let said = run(&Paper::with(text), &target).expect("typed");
            assert_eq!(said.ends_with(TYPED_ON), is_said, "{said}");
            assert_eq!(target.text(), format!("{text}{more}"));
        }
    }

    #[test]
    fn goes_on_after_a_change_above_or_a_block_nobody_confirmed() {
        let text = "aaa\r\nbbb\r\nccc\r\nddd";
        for own in ["", "mine\r\n"] {
            for tail in [0, own.len().min(2)] {
                for blocks in 0..5 {
                    // The window takes a block, then doesn't answer.
                    let target = Paper::with(own);
                    target.after_cursor.set(tail);
                    target.silent_after.set(Some(blocks + 1));
                    run(&Paper::with(text), &target).expect_err("no answer");
                    target.silent_after.set(None);
                    let end = own.len() - tail;
                    let (before, after) = own.split_at(end);
                    run(&Paper::with(text), &target).expect("typed");
                    assert_eq!(target.text(), format!("{before}{text}{after}"), "{blocks}");
                }
                // A stop between blocks, and then a change above.
                let target =
                    Paper { trouble: Some((2, |_| Err("Late.".into()))), ..Paper::with(own) };
                target.after_cursor.set(tail);
                run(&Paper::with(text), &target).expect_err("late");
                let target = Paper { trouble: None, ..target };
                let end = own.len() - tail;
                if end > 0 {
                    target.text.borrow_mut().insert(0, b'!' as u16);
                }
                run(&Paper::with(text), &target).expect("typed");
                let above = if end > 0 { "!" } else { "" };
                assert_eq!(target.text(), format!("{above}{}{text}{}", &own[..end], &own[end..]));
            }
        }
    }

    #[test]
    fn line_endings_that_meet_stay_two() {
        // A new Notepad gives a lone return, and a file from Linux has lone newlines.
        for own in ["", "own\r", "x\r\r"] {
            for text in ["\none\n\n\ntwo\n", "a\n\nb"] {
                let units: Vec<u16> = text.encode_utf16().collect();
                for size in 1..4 {
                    let rich = Rich(Paper::with(own), 1);
                    rich.0.after_cursor.set(own.len());
                    let stop = AtomicBool::new(false);
                    in_blocks(&units, &rich, Side::Left, &stop, size).expect("typed");
                    assert_eq!(rich.0.text(), format!("{own}{text}").replace('\n', "\r"));
                }
            }
        }
    }

    /// Notepad's text area: a line ending is one place, and the end may be one more.
    struct Rich(Paper, usize);
    impl Page for Rich {
        fn length(&self) -> Result<usize, String> {
            self.0.length()
        }
        fn read(&self) -> Result<Vec<u16>, String> {
            self.0.read()
        }
        fn cursor(&self) -> Result<usize, String> {
            Ok(self.0.after_cursor.get())
        }
        fn end(&self) -> Result<usize, String> {
            Ok(plain(&self.read()?).count() + self.1)
        }
        fn counting(&self) -> Counting {
            Counting::Joined
        }
        fn remember(&self, mark: Mark) {
            self.0.remember(mark);
        }
        fn remembered(&self) -> Option<Mark> {
            self.0.remembered()
        }
        fn insert(&self, text: &[u16], tail: usize) -> Result<(), String> {
            let place = self.end()? - tail;
            let at = cut(&self.read()?, place).unwrap_or(self.length()?);
            // It keeps each line ending as a lone return.
            let text = plain(text).map(|unit| if unit == NEWLINE { RETURN } else { unit });
            self.0.insert(&text.collect::<Vec<_>>(), self.length()? - at)
        }
    }

    proptest! {
        #[test]
        fn typing_and_going_on_never_change_other_text(
            own in "(a|\r\n|\u{ba4}|🙂){0,9}", text in "[bc]{1,3}(\r\n[bc]{0,3}){1,5}",
            cursor in 0usize..12, extra in 0usize..2, after in 0usize..4, more in "[xy]{0,3}",
        ) {
            let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
            let paper = Paper {
                trouble: Some((after, |_| Err("The window closed.".into()))),
                ..Paper::with(&own)
            };
            let cursor = cursor.min(plain(&units(&own)).count());
            paper.after_cursor.set(cursor);
            let at = Counting::Joined.index(&units(&own), cursor);
            // Notepad never puts the cursor into a letter.
            let whole = |at: &usize| String::from_utf16(&units(&own)[..*at]).is_ok();
            prop_assume!(at.as_ref().is_some_and(whole));
            let at = at.unwrap_or_default();
            let rich = Rich(paper, extra);
            let stop = AtomicBool::new(false);
            let first = in_blocks(&units(&text), &rich, Side::Left, &stop, 3);
            let rich = Rich(Paper { trouble: None, ..rich.0 }, extra);
            if first.is_err() && after > 0 {
                rich.0.text.borrow_mut().extend(units(&more));
                in_blocks(&units(&text), &rich, Side::Left, &stop, 3).expect("goes on");
            } else if first.is_err() {
                in_blocks(&units(&text), &rich, Side::Left, &stop, 3).expect("types");
            }
            let own = units(&own);
            let mut all = [&own[..at], &units(&text), &own[at..]].concat();
            if first.is_err() && after > 0 {
                all.extend(units(&more));
            }
            let there = rich.0.text.borrow();
            prop_assert_eq!(plain(&there).collect::<Vec<_>>(), plain(&all).collect::<Vec<_>>());
        }
    }

    #[test]
    fn another_text_is_only_taken_for_one_if_the_window_worked() {
        assert_eq!(Begin::InView.next(false), Some(Begin::FromStart));
        assert_eq!(Begin::InView.next(true), Some(Begin::FromStart));
        assert_eq!(Begin::FromStart.next(false), Some(Begin::AtCursor));
        assert_eq!(Begin::FromStart.next(true), None);
        assert_eq!(Begin::AtCursor.next(false), None);
    }

    #[test]
    fn a_line_ending_counts_as_one() {
        let text: Vec<u16> = "a\r\nb\n\rc".encode_utf16().collect();
        let cuts: Vec<_> = (0..8).map(|count| cut(&text, count)).collect();
        assert_eq!(cuts[..7], [0, 1, 3, 4, 5, 6, 7].map(Some));
        assert_eq!(cuts[7], None);
    }

    #[test]
    fn goes_on_after_a_stop() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let stop = AtomicBool::new(false);
        let text = "one\r\ntwo 🙂\r\n\r\nத\r\nend";
        for there in ["one", "one\r\n", "one\r\ntwo 🙂", "o"] {
            let target = Paper::with(there);
            enter(&units(text), &target, Side::Left, &stop).expect("typed");
            assert_eq!(target.text(), text);
        }
        let target = Paper::with(text);
        let said = enter(&units(text), &target, Side::Left, &stop).expect("done");
        assert!(said.contains("has all of it already: 5 lines"), "{said}");
        for other in ["two", "one\r\n\r\n", "one\r\nTwo", "\r\n"] {
            let target = Paper::with(other);
            enter(&units(text), &target, Side::Left, &stop).expect("typed");
            assert_eq!(target.text(), format!("{other}{text}"));
        }
        let said = |there| enter(&units(text), &Paper::with(there), Side::Left, &stop);
        assert!(said("one\r\nTwo").is_ok_and(|said| said.contains("twice")));
        assert!(said("two").is_ok_and(|said| !said.contains("twice")));
        // The last line is longer there, so it is another one.
        let target = Paper::with("one\r\ntwofold");
        enter(&units("one\r\ntwo"), &target, Side::Left, &stop).expect("typed");
        assert_eq!(target.text(), "one\r\ntwofoldone\r\ntwo");
        let all = text.to_string() + "\r\nmore";
        let target = Paper::with(&all);
        let said = enter(&units(text), &target, Side::Left, &stop).expect("done");
        assert!(said.contains("Your own text comes after them"), "{said}");
        assert_eq!(target.text(), all);
    }

    #[test]
    fn a_check_that_failed_does_not_say_to_go_on() {
        let found = || {
            let mut follower = Follower::new("one line\ntwo lines\nthree", Goal::Check, 0);
            follower.add("one line\ntwo lines\nthree").expect("compared");
            follower.finish().expect("compared");
            follower.differences
        };
        let said = checked("Typed.", true, Side::Right, Ok(found())).expect("right");
        assert!(said.contains("the same words in all 3 lines"), "{said}");
        // Nothing was seen again, so it isn't called done.
        let unsure = checked("Typed.", true, Side::Right, Ok(Differences::default()));
        assert!(unsure.is_err_and(|why| why.contains("not sure") && !why.contains("go on from")));
        assert!(checked("Typed.", false, Side::Right, Ok(Differences::default())).is_ok());
        // One wrong letter may also be another name.
        let one = || Differences { same: 9, changed: 1, changed_at: vec![2], ..Default::default() };
        let said = checked("Typed.", true, Side::Right, Ok(one())).expect("typed");
        assert!(said.contains("line 2") && said.contains("another record"), "{said}");
        let said = checked("Typed.", false, Side::Right, Ok(one())).expect("typed");
        assert!(!said.contains("another record"), "{said}");
        // Typing began further down, or the check missed a line.
        let below = Differences { same: 400, above: 50, ..Differences::default() };
        let why = checked("Typed.", true, Side::Right, Ok(below)).expect_err("not sure");
        assert!(why.contains("50 lines above") && why.contains("began there yourself"), "{why}");
        let extra =
            Differences { same: 1_999, extra: 1, extra_at: vec![700], ..Differences::default() };
        let why = checked("Typed.", true, Side::Right, Ok(extra)).expect_err("not sure");
        assert!(why.contains("from line 700") && why.contains("Look at that"), "{why}");
        assert!(checked("Typed.", false, Side::Right, Err("Why.".into())).is_ok());
        let failed = checked("Typed.", true, Side::Right, Err("Why.".into()));
        assert!(failed.is_err_and(|why| !why.contains("go on from")));
        assert_eq!(stopped("Why.", true), "Why. Ask again, and I'll go on from there.");
        assert_eq!(stopped("Why.", false), "Why.");
    }

    #[test]
    fn says_whether_two_texts_match() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        let compare = |copy, source| compare(&units(copy), &units(source), Side::Left);
        assert_eq!(
            compare("a\nb", "a\r\nb"),
            Ok("Everything is correct. Both windows have the same 2 lines, and every character \
                matches."
                .into())
        );
        assert_eq!(
            compare("a\r\nB\r\nc", "a\r\nb\r\nc\r\nd"),
            Ok("Not everything matches. 1 line differs (line 2 of the left window), and 1 line of \
                the right window is missing (the first after line 3)."
                .into())
        );
    }

    #[test]
    fn trouble_halfway_is_reported_and_ends_it() {
        for (how, expected) in [
            (
                (|_| Err("The window closed.".into())) as Trouble,
                "The window closed. The left window has only part of the text: 2 lines, or a little more.",
            ),
            (|_| Ok(()), "The left window took no more text after 2 lines."),
            (
                |paper| {
                    paper.text.borrow_mut().extend([65; 4]);
                    Ok(())
                },
                "I typed 5 lines into the left window, but the text there isn't the same.",
            ),
        ] {
            let target = Paper::failing(2, how);
            let said =
                run(&Paper::with("a\r\nb\r\nc\r\nd\r\ne\r\n"), &target).expect_err("trouble");
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn a_text_that_arrives_short_is_noticed() {
        let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
        assert!(is_whole(&units("a\r\nb"), 4));
        assert!(!is_whole(&units("a\r\nb\r\nc\r\n"), 10));
        assert!(is_whole(&units("a\nb"), 4)); // Counted as "\r\n".
        assert!(!is_whole(&units("a\nb"), 5));
    }

    #[test]
    fn knows_the_assistants_pages() {
        for address in ["https://claude.ai/new", "chatgpt.com", "https://www.chatgpt.com/c/1?x#y"] {
            assert!(is_assistant_page(address), "{address}");
        }
        for address in ["https://notclaude.ai/", "https://x.com/claude.ai", "file:///C:/a.html", ""]
        {
            assert!(!is_assistant_page(address), "{address}");
        }
    }

    #[test]
    fn only_two_windows_side_by_side_will_do() {
        let at = |left, right| Place { left, right };
        assert_eq!(side_by_side(&[at(0, 500), at(490, 1000)], &[]), Ok((0, 1)));
        assert_eq!(side_by_side(&[at(500, 1000), at(0, 500)], &[]), Ok((1, 0)));
        for places in [
            &[][..],
            &[at(0, 500)],
            &[at(0, 500), at(500, 900), at(900, 1000)],
            &[at(0, 500), at(30, 530)],
            &[at(0, 500), at(0, 500)],
        ] {
            assert!(side_by_side(places, &[]).is_err(), "{places:?}");
        }
    }

    #[test]
    fn stops_between_blocks() {
        let stop = AtomicBool::new(true);
        let target = Paper::default();
        let said = in_blocks(&[97, 10, 98], &target, Side::Left, &stop, 1);
        assert_eq!(said, Err("You stopped this. The left window has the first 0 lines.".into()));
        assert_eq!(target.text(), "");
    }

    #[test]
    fn counts_read_well() {
        assert_eq!(counted(1, "line"), "1 line");
        assert_eq!(counted(999, "line"), "999 lines");
        assert_eq!(counted(1_000_000, "line"), "1,000,000 lines");
    }

    proptest! {
        #[test]
        fn a_beginning_and_its_rest_make_the_text(text in "([a-c🙂]|\r\n|\n|\r){0,20}", cut in 0usize..20) {
            let units: Vec<_> = text.encode_utf16().collect();
            let there = block(&units, cut.clamp(1, units.len().max(1)));
            let rest = rest_after(&units, there).expect("a beginning");
            prop_assert_eq!([there, rest].concat(), units);
        }
        #[test]
        fn any_text_arrives_whole(text in "([a-c🙂త]|\r\n|\n|\r){1,40}", size in 2usize..9) {
            let (source, target) = (Paper::with(&text), Paper::default());
            let stop = AtomicBool::new(false);
            prop_assert!(in_blocks(&source.text.borrow(), &target, Side::Right, &stop, size).is_ok());
            prop_assert_eq!(target.text(), text);
        }
        #[test]
        fn only_line_endings_may_differ(text in "[ab\n]{0,30}") {
            let units = |text: &str| text.encode_utf16().collect::<Vec<_>>();
            let windows = units(&text.replace('\n', "\r\n"));
            prop_assert!(plain(&windows).eq(plain(&units(&text))));
            prop_assert_eq!(lines(&windows), text.lines().count());
        }
    }
}
