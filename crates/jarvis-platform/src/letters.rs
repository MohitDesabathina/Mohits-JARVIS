//! Reads letters more exactly than recognition alone, by their shapes.
//!
//! On a screen, one letter is drawn with the same pixels over and over. So each shape is
//! named once, by what recognition says about all its copies, and is then compared with
//! letters drawn in this computer's fonts. That finds letters that recognition always
//! mistakes or leaves out. Where shapes don't repeat or no font fits, recognition's own
//! words stay as they are.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;

use crate::picture::{self, Area, Picture, Strip, Word};

/// How a font's edges were smoothed.
pub const SMOOTHINGS: usize = 2;

/// One letter drawn in black on white.
pub struct Drawn {
    pub picture: Picture,
    /// Where in the picture the letter begins, and the row it stands on.
    pub origin: usize,
    pub baseline: usize,
}

impl Drawn {
    /// Without the empty paper around it, which would only take time to compare.
    fn without_margins(self) -> Self {
        let Picture { width, height, pixels } = &self.picture;
        let inky = |at: usize| pixels[at] < u8::MAX;
        let column = |x: &usize| (0..*height).any(|y| inky(y * width + x));
        let row = |y: &usize| (0..*width).any(|x| inky(y * width + x));
        let ends = (0..*width).rfind(column).zip((0..*height).rfind(row));
        let Some((right, bottom)) = ends else { return self };
        // Where it begins and the row it stands on stay inside.
        let left = (0..self.origin).find(column).unwrap_or(self.origin).min(right);
        let top = (0..self.baseline).find(row).unwrap_or(self.baseline).min(bottom);
        let area = Area { left, right: right + 1, top, bottom: (bottom + 1).max(self.baseline) };
        let picture = self.picture.crop(area);
        Self { picture, origin: self.origin - left, baseline: self.baseline - top }
    }

    /// Where its ink begins and ends, from where the letter begins.
    fn edges(&self) -> Option<(f32, f32)> {
        let row = self.picture.width;
        let inky = |x: &usize| {
            self.picture.pixels.iter().skip(*x).step_by(row).any(|paper| *paper < 255 - INK)
        };
        let origin = self.origin as f32;
        let (first, last) = ((0..row).find(inky)?, (0..row).rfind(inky)?);
        Some((first as f32 - origin, last as f32 + 1.0 - origin))
    }
}

pub trait Fonts {
    fn names(&self) -> &[&'static str];
    /// How wide this letter is, as a share of the font's size.
    fn width(&self, font: &str, letter: char) -> Option<f32>;
    /// The same in pixels, for apps that place each letter on a whole one.
    fn step(&self, font: &str, size: usize, letter: char) -> Option<usize>;
    fn draw(&self, font: &str, size: usize, smoothing: usize, letter: char) -> Option<Drawn>;
}

/// Darker than this counts as ink.
const INK: u8 = 24;
/// Letters that touch are one shape. Longer runs are left to recognition.
const TOGETHER: usize = 12;
/// Runs longer than this are taken as read, or not named.
const SEARCHED: usize = 6;
/// A shape this close to a letter can be that letter in this font and size.
const FITS: f32 = 0.02;
/// The same where recognition said so again and again.
const FITS_VOTED: f32 = 0.035;
/// A letter that keyboards don't have needs this much more to overrule one that they do.
const CLEARLY: f32 = 0.02;
/// Letters count for a font by how much closer to it they are than this.
const MATCHES: f32 = 0.0125;
/// The share of letters that a font needs. A heading or a second font takes some. The
/// right font had 0.52 to 0.80 on Windows, and a font that only looks alike up to 0.47.
const FOUND: f32 = 0.5;
/// Fonts and sizes are first compared by this many letters, and the best of them by all.
const FEW: usize = 12;
const LIKELY: usize = 16;
/// Only this close may another letter overrule recognition, if it is also closer than
/// what was read by `SLIGHTLY`.
const EXACT: f32 = 0.0075;
const SLIGHTLY: f32 = 0.003;
/// Comparisons for one page. Afterwards recognition's words stand. What a page doesn't
/// need is saved up for later ones, up to about a second's worth.
const EFFORT: usize = 60_000;
const SAVED: usize = 300_000;
/// How many letters may be mistaken for one letter.
const CONFUSED: usize = 8;
/// Closer than this to what was read, nothing else needs to be tried.
const SAME: f32 = 0.004;
/// Letters that look this much alike are told apart by recognition, from their word.
const ALIKE: f32 = 0.001;
/// In many fonts these differ by a fraction of a pixel, or not at all.
const STROKES: &str = "Il|";
const STROKES_ALIKE: f32 = 0.01;
/// More shapes than text has, as in a photo or a blurred picture, are not learned.
const SHAPES: usize = 20_000;
const PIXELS: usize = 16 << 20;
/// Larger marks are pictures or lines, not letters.
const TALLEST: usize = 64;
const WIDEST: usize = 320;
/// After this many pages, a font that no longer fits is looked for again.
const SPELL: usize = 8;
/// Drawn texts that are kept to compare again.
const DRAWN: usize = 4_000;
const SIZES: std::ops::RangeInclusive<usize> = 8..=40;
const ALPHABET: &str = "!\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`\
                        abcdefghijklmnopqrstuvwxyz{|}~–—‘’“”•…€£°©®×éèáàíóúñüöäç";

/// Rows and columns of ink, 0 for paper.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Shape {
    width: usize,
    ink: Vec<u8>,
}

/// A shape blurred a little, so that small differences in smoothing don't count.
struct Soft {
    /// The first row, counted from the row that letters stand on.
    top: i32,
    width: usize,
    ink: Vec<i32>,
    length: f32,
}

impl Soft {
    /// `ink` is from 0 to 255.
    fn new(top: i32, width: usize, ink: &[i32]) -> Self {
        // Two columns more on each side, so that no edge needs care.
        let wide = width + 4;
        let mut rows = vec![0; 2 * wide];
        for row in ink.chunks(width.max(1)) {
            rows.extend([0, 0]);
            rows.extend(row);
            rows.extend([0, 0]);
        }
        rows.extend(vec![0; 2 * wide]);
        let along: Vec<i32> =
            rows.windows(3).map(|three| three[0] + 2 * three[1] + three[2]).collect();
        // The sum of a row's places x to x + 2 is about x + 1, which is the first kept.
        let mut soft = Vec::with_capacity((width + 2) * (ink.len() / width.max(1) + 2));
        for first in (0..rows.len() - 2 * wide).step_by(wide) {
            let row = |down: usize| &along[first + down * wide..][..width + 2];
            let three = row(0).iter().zip(row(1)).zip(row(2));
            soft.extend(three.map(|((above, here), below)| (above + 2 * here + below) / 4));
        }
        let length = dot(&soft, &soft).sqrt();
        Self { top: top - 1, width: width + 2, ink: soft, length }
    }

    /// 0 for the same picture, 1 for nothing in common. Compares the first `columns`.
    fn unlike(&self, other: &Self, along: i32, columns: Option<usize>) -> f32 {
        let end = columns.unwrap_or(usize::MAX);
        let mut both = 0.0;
        for (y, row) in self.ink.chunks(self.width).enumerate() {
            let there = y as i32 + self.top - other.top;
            let Some(theirs) = usize::try_from(there)
                .ok()
                .and_then(|y| other.ink.get(y * other.width..(y + 1) * other.width))
            else {
                continue;
            };
            let (mine, theirs) = if along >= 0 {
                (row.get(along as usize..).unwrap_or_default(), theirs)
            } else {
                (row, theirs.get(along.unsigned_abs() as usize..).unwrap_or_default())
            };
            let length = mine.len().min(theirs.len()).min(end);
            both += dot(&mine[..length], &theirs[..length]);
        }
        let length = |soft: &Self| match columns {
            None => soft.length,
            Some(end) => {
                let rows = soft.ink.chunks(soft.width).map(|row| &row[..end.min(row.len())]);
                rows.map(|row| dot(row, row)).sum::<f32>().sqrt()
            }
        };
        1.0 - both / (length(self) * length(other)).max(f32::EPSILON)
    }
}

/// Of numbers up to 1020. In whole numbers, which is much faster.
fn dot(one: &[i32], two: &[i32]) -> f32 {
    let part = |(one, two): (&[i32], &[i32])| {
        one.iter().zip(two).map(|(one, two)| one * two).sum::<i32>() as f32
    };
    one.chunks(1024).zip(two.chunks(1024)).map(part).sum()
}

/// A run of letters that touch, or one letter, where it stands in the text.
struct Mark {
    /// `None` if it is too large to be a letter.
    shape: Option<usize>,
    left: f32,
    right: f32,
}

struct Line {
    marks: Vec<Mark>,
    top: f32,
    bottom: f32,
    /// The words of this line, each with the marks it covers.
    words: Vec<(Word, std::ops::Range<usize>)>,
}

/// One strip's lines, to be written once more of the text has been seen.
#[derive(Default)]
pub struct Page {
    lines: Vec<Line>,
    /// Words that belong to no line of marks.
    rest: Vec<Word>,
}

/// What is known about one shape.
#[derive(Default)]
struct Seen {
    votes: HashMap<Rc<str>, u32>,
    /// How far below the line it reaches, with how often that was so.
    below: HashMap<i32, u32>,
    count: u32,
    settled: Option<Settled>,
}

/// The name that was found for a shape, for as long as the vote is the same.
struct Settled {
    vote: Option<Rc<str>>,
    name: Option<Rc<str>>,
    /// Whether the shape looks like that name in the font that was found.
    fits: bool,
}

impl Seen {
    fn vote(&self) -> Option<Rc<str>> {
        let all: u32 = self.votes.values().sum();
        let (text, count) =
            self.votes.iter().max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))?;
        (*count * 5 >= all * 3).then(|| Rc::clone(text))
    }
    fn below(&self) -> i32 {
        self.below.iter().max_by_key(|(below, count)| (**count, -**below)).map_or(0, |b| *b.0)
    }
}

struct Font {
    name: &'static str,
    size: usize,
    letters: HashMap<(usize, char), Option<Drawn>>,
    widths: HashMap<char, Option<f32>>,
    /// Where each letter's ink begins and ends, from where the letter begins.
    edges: HashMap<char, (f32, f32)>,
    /// The letters that look most like each letter.
    confused: HashMap<char, Vec<char>>,
    drawn: HashMap<(Way, String), Option<Soft>>,
    /// How many rows lower than its letters the line was taken to be.
    lower: i32,
    /// Comparisons that are left for this page.
    effort: usize,
}

pub struct Letters<F> {
    fonts: F,
    font: Option<Font>,
    /// How many pages were seen before the next search for the font.
    search_at: usize,
    pages: usize,
    marks: usize,
    shapes: HashMap<Rc<Shape>, usize>,
    pictures: Vec<Rc<Shape>>,
    pixels: usize,
    /// Marks since the last look at how well the font fits, and those that fit.
    fitting: (usize, usize),
    seen: Vec<Seen>,
    /// In a fixed order, so that their sum is always the same.
    widths: BTreeMap<char, (f32, f32)>,
}

const SHIFTS: usize = 4;
/// A smoothing, and a shift in parts of a pixel.
type Way = (usize, usize);
/// All ways, beginning with those that tell most about the others.
const WAYS: [Way; SMOOTHINGS * (SHIFTS + 1)] =
    [(0, 0), (0, 2), (0, SHIFTS), (0, 1), (0, 3), (1, 0), (1, 2), (1, SHIFTS), (1, 1), (1, 3)];
const TELLING: usize = 3;

impl Font {
    fn new(name: &'static str, size: usize) -> Self {
        Self {
            name,
            size,
            letters: HashMap::new(),
            widths: HashMap::new(),
            edges: HashMap::new(),
            confused: HashMap::new(),
            drawn: HashMap::new(),
            lower: 0,
            effort: SAVED,
        }
    }

    /// In pixels.
    fn width<F: Fonts>(&mut self, fonts: &F, letter: char) -> Option<f32> {
        let share = self.widths.entry(letter).or_insert_with(|| fonts.width(self.name, letter));
        share.map(|share| share * self.size as f32)
    }

    /// How wide the ink of this text is, in pixels.
    fn ink_width<F: Fonts>(&mut self, fonts: &F, text: &str) -> Option<f32> {
        let mut along = 0.0;
        let (mut first, mut last) = (f32::INFINITY, 0.0f32);
        for letter in text.chars() {
            let (from, to) = match self.edges.get(&letter) {
                Some(edges) => *edges,
                None => {
                    let edges = self.letter(fonts, 0, letter)?.edges()?;
                    self.edges.insert(letter, edges);
                    edges
                }
            };
            first = first.min(along + from);
            last = last.max(along + to);
            along += self.width(fonts, letter)?;
        }
        Some(last - first)
    }

    fn confused_with<F: Fonts>(&mut self, fonts: &F, letter: char) -> Vec<char> {
        if let Some(known) = self.confused.get(&letter) {
            return known.clone();
        }
        let mut others = Vec::new();
        if let Some(soft) = self.draw(fonts, 0, letter.encode_utf8(&mut [0; 4]), Some(0.0)) {
            let shown = Shown { soft };
            for other in ALPHABET.chars().filter(|other| *other != letter) {
                others.push((shown.far(fonts, self, other.encode_utf8(&mut [0; 4]), 1.0), other));
            }
        }
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        let others: Vec<char> = others.into_iter().take(CONFUSED).map(|(_, other)| other).collect();
        self.confused.insert(letter, others.clone());
        others
    }

    fn letter<F: Fonts>(&mut self, fonts: &F, smoothing: usize, letter: char) -> Option<&Drawn> {
        let (name, size) = (self.name, self.size);
        let drawn = self.letters.entry((smoothing, letter));
        let draw = || fonts.draw(name, size, smoothing, letter).map(Drawn::without_margins);
        drawn.or_insert_with(draw).as_ref()
    }

    /// The text in this font, beginning at this part of a pixel. The last way is with each
    /// letter on a whole pixel, which for one letter is the same as the first.
    fn soft<F: Fonts>(&mut self, fonts: &F, way: Way, text: &str) -> Option<&Soft> {
        let (smoothing, shift) = way;
        if shift == SHIFTS && text.chars().nth(1).is_none() {
            return None;
        }
        self.effort = self.effort.checked_sub(1)?;
        let key = (way, text.to_string());
        if !self.drawn.contains_key(&key) {
            let shift = (shift < SHIFTS).then_some(shift as f32 / SHIFTS as f32);
            let drawn = self.draw(fonts, smoothing, text, shift);
            self.drawn.insert(key.clone(), drawn);
        }
        self.drawn[&key].as_ref()
    }

    /// `shift` is where it begins within a pixel, or `None` if each letter begins on one.
    fn draw<F: Fonts>(
        &mut self,
        fonts: &F,
        smoothing: usize,
        text: &str,
        shift: Option<f32>,
    ) -> Option<Soft> {
        let mut places = Vec::new();
        let mut along = shift.unwrap_or(0.0);
        for letter in text.chars() {
            self.letter(fonts, smoothing, letter)?;
            places.push((along, letter));
            along += match shift {
                Some(_) => self.width(fonts, letter)?,
                None => fonts.step(self.name, self.size, letter)? as f32,
            };
        }
        let letter = |letter: char| self.letters.get(&(smoothing, letter))?.as_ref();
        let letters: Vec<(f32, &Drawn)> =
            places.iter().filter_map(|(along, l)| Some((*along, letter(*l)?))).collect();
        blend(&letters, along)
    }
}

/// Letters side by side, as one picture.
fn blend(letters: &[(f32, &Drawn)], along: f32) -> Option<Soft> {
    let up = letters.iter().map(|(_, letter)| letter.baseline).max()?;
    let down = letters.iter().map(|(_, l)| l.picture.height - l.baseline).max()?;
    let before = letters.iter().map(|(_, letter)| letter.origin).max()?;
    let after = letters.iter().map(|(_, letter)| letter.picture.width).max()?;
    let width = before + along as usize + after + 2;
    let mut ink = vec![0.0f32; width * (up + down)];
    for (along, letter) in letters {
        let from = along + (before - letter.origin) as f32;
        let part = from.fract();
        for (y, row) in letter.picture.pixels.chunks(letter.picture.width).enumerate() {
            let start = (y + up - letter.baseline) * width + from as usize;
            for (x, paper) in row.iter().enumerate() {
                let dark = f32::from(255 - paper);
                ink[start + x] = (ink[start + x] + dark * (1.0 - part)).min(255.0);
                ink[start + x + 1] = (ink[start + x + 1] + dark * part).min(255.0);
            }
        }
    }
    let inky = |x: &usize| ink.iter().skip(*x).step_by(width).any(|ink| *ink > f32::from(INK));
    let (first, last) = ((0..width).find(inky)?, (0..width).rfind(inky)?);
    let cut: Vec<i32> =
        ink.chunks(width).flat_map(|row| &row[first..=last]).map(|ink| *ink as i32).collect();
    Some(Soft::new(-(up as i32), last + 1 - first, &cut))
}

/// The marks of a picture's lines: rows with ink, and in them columns with ink.
struct Band {
    top: usize,
    bottom: usize,
    /// First and last column, first and last row.
    marks: Vec<[usize; 4]>,
}

/// `usual` is how tall words are, and `words` are the first and last row of each.
fn bands(ink: &[u8], width: usize, usual: usize, words: &[(f32, f32)]) -> Vec<Band> {
    let inky = |row: &[u8]| row.iter().any(|ink| *ink > INK);
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (y, _) in ink.chunks(width).enumerate().filter(|(_, row)| inky(row)) {
        match rows.last_mut() {
            Some(last) if last.1 == y => last.1 = y + 1,
            _ => rows.push((y, y + 1)),
        }
    }
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (top, bottom) in rows {
        match merged.last_mut() {
            // The dot of an i, or both strokes of an equals sign.
            Some(last) if top - last.1 <= usual.div_ceil(3) && bottom - last.0 <= usual * 5 / 4 => {
                last.1 = bottom;
            }
            // An underscore, which hangs lower than anything else, in the box of its word.
            Some(last)
                if bottom - top <= usual.div_ceil(4)
                    && top - last.1 <= usual.div_ceil(3)
                    && bottom - last.0 <= usual * 8 / 5
                    && words.iter().any(|(from, to)| {
                        *from < usize::midpoint(last.0, last.1) as f32
                            && usize::midpoint(top, bottom) as f32 <= *to
                    }) =>
            {
                last.1 = bottom;
            }
            _ => merged.push((top, bottom)),
        }
    }
    let in_band = |(top, bottom): (usize, usize)| {
        let rows = &ink[top * width..bottom * width];
        let dark = |x: usize, y: usize| rows[y * width + x] > INK;
        let mut marks: Vec<[usize; 4]> = Vec::new();
        let mut columns = vec![false; width];
        for row in rows.chunks(width) {
            columns.iter_mut().zip(row).for_each(|(any, ink)| *any |= *ink > INK);
        }
        for x in (0..width).filter(|x| columns[*x]) {
            match marks.last_mut() {
                Some(last) if last[1] == x => last[1] = x + 1,
                _ => marks.push([x, x + 1, 0, 0]),
            }
        }
        for mark in &mut marks {
            let [left, right, ..] = *mark;
            let any = |y: &usize| (left..right).any(|x| dark(x, *y));
            mark[2] = top + (0..bottom - top).find(any).unwrap_or(0);
            mark[3] = top + (0..bottom - top).rfind(any).map_or(0, |y| y + 1);
        }
        Band { top, bottom, marks }
    };
    merged.into_iter().map(in_band).collect()
}

/// The row that each line's letters stand on: where most marks end. A line with few marks
/// takes the row from its neighbours, because all lines are equally far apart.
fn baselines(bands: &[Band]) -> Vec<i32> {
    let own: Vec<Option<i32>> = bands
        .iter()
        .map(|band| {
            let mut counts = HashMap::<usize, usize>::new();
            band.marks.iter().for_each(|mark| *counts.entry(mark[3]).or_default() += 1);
            let (row, count) = counts.into_iter().max_by_key(|(row, n)| (*n, *row))?;
            (count >= 3).then_some(row as i32)
        })
        .collect();
    let known: Vec<i32> = own.iter().copied().flatten().collect();
    let mut apart: Vec<i32> = known.windows(2).map(|two| two[1] - two[0]).collect();
    apart.sort_unstable();
    let pitch = apart.get(apart.len() / 4).copied().unwrap_or(0).max(1);
    let row = |(band, own): (&Band, &Option<i32>)| {
        own.unwrap_or_else(|| {
            let bottom = band.bottom as i32;
            let nearest = known.iter().min_by_key(|row| (**row - bottom).abs());
            nearest.map_or(bottom, |row| {
                let lines = f64::from(bottom - row) / f64::from(pitch);
                // What hangs below the line makes the bottom lower, never higher.
                row + ((lines + 0.2).round() * f64::from(pitch)) as i32
            })
        })
    };
    bands.iter().zip(&own).map(row).collect()
}

/// Whether these are two lines beside or over each other.
fn are_not_level(line: &Line) -> bool {
    line.words.windows(2).any(|two| two[1].0.left < two[0].0.right - 2.0)
}

/// Whether letters that touch reach from one word into the next. A line under both words
/// is as long as they are, and tells nothing.
fn letters_reach(marks: &[Mark], one: &Word, two: &Word, by: f32) -> bool {
    marks.iter().any(|mark| {
        let covers = mark.left < one.left + 2.0 && mark.right > two.right - 2.0;
        !covers && mark.left < one.right - by && mark.right > two.left + by
    })
}

/// How far apart boxes of two parts of one word may be.
const SPLIT: f32 = 5.0;

/// Gives each mark to one word at most. Recognition may split a word inside letters that
/// touch, and the two parts are then one word again.
fn share_marks(line: &mut Line) {
    line.words.sort_by(|a, b| a.0.left.total_cmp(&b.0.left));
    if are_not_level(line) {
        return;
    }
    let mut words: Vec<(Word, Range<usize>)> = Vec::new();
    for (word, mut range) in line.words.drain(..) {
        if let Some((before, marks)) = words.last_mut() {
            let near = word.left - before.right;
            let tall = (line.bottom - line.top) * 3.0;
            let letters: Vec<Mark> = (line.marks.iter())
                .filter(|mark| mark.right - mark.left < tall)
                .map(|mark| Mark { ..*mark })
                .collect();
            let reach = if near < 2.5 { 0.0 } else { 1.0 };
            if near < SPLIT && letters_reach(&letters, before, &word, reach) {
                before.text.push_str(&word.text);
                before.right = before.right.max(word.right);
                before.top = before.top.min(word.top);
                before.bottom = before.bottom.max(word.bottom);
                *marks = marks.start.min(range.start)..marks.end.max(range.end);
                continue;
            }
            let within =
                |mark: &Mark, word: &Word| mark.right.min(word.right) - mark.left.max(word.left);
            while range.start < marks.end && !range.is_empty() {
                let mark = &line.marks[range.start];
                if within(mark, before) < within(mark, &word) {
                    marks.end = range.start.max(marks.start);
                } else {
                    range.start += 1;
                }
            }
        }
        words.push((word, range));
    }
    line.words = words;
}

/// Marks that belong to a word of another line, such as its underscore, are not written
/// here again.
fn leave_to_others(line: &mut Line, words: &[[f32; 4]]) {
    let row = f32::midpoint(line.top, line.bottom);
    // Recognition may leave an underscore out of its word's box.
    let (below, beside) = if line.bottom - line.top <= 3.0 { (5.0, 10.0) } else { (0.0, 0.0) };
    for (number, mark) in line.marks.iter_mut().enumerate() {
        if !line.words.iter().any(|(_, range)| range.contains(&number)) {
            let column = f32::midpoint(mark.left, mark.right);
            let holds = |[left, right, top, bottom]: &[f32; 4]| {
                (*left - beside..*right + beside).contains(&column)
                    && (*top..*bottom + below).contains(&row)
            };
            // One between the boxes of two parts of a word was read in one of them.
            let reaches = |(word, _): &(Word, Range<usize>)| {
                mark.left < word.right - 0.5 && mark.right > word.left + 0.5
            };
            if words.iter().any(holds) || line.words.iter().any(reaches) {
                mark.shape = None;
            }
        }
    }
}

impl<F: Fonts> Letters<F> {
    pub fn new(fonts: F) -> Self {
        Self {
            fonts,
            font: None,
            search_at: 1,
            pages: 0,
            marks: 0,
            shapes: HashMap::new(),
            pictures: Vec::new(),
            pixels: 0,
            fitting: (0, 0),
            seen: Vec::new(),
            widths: BTreeMap::new(),
        }
    }

    /// Finds the marks of a strip and learns from what recognition read there.
    pub fn learn(&mut self, strip: &Strip, words: Vec<Word>) -> Page {
        let picture = &strip.picture;
        if self.is_noisy() || picture.width == 0 {
            return Page { lines: Vec::new(), rest: words };
        }
        let paper = picture::background(&picture.pixels);
        let ink: Vec<u8> = picture.pixels.iter().map(|pixel| pixel.abs_diff(paper)).collect();
        let mut heights: Vec<_> = words.iter().map(|w| (w.bottom - w.top) as usize).collect();
        heights.sort_unstable();
        let usual = heights.get(heights.len() * 3 / 4).copied().unwrap_or(0);
        let down = strip.down as f32;
        let rows: Vec<_> = words.iter().map(|w| (w.top - down, w.bottom - down)).collect();
        let bands = bands(&ink, picture.width, usual, &rows);
        let baselines = baselines(&bands);
        let mut page = Page { lines: Vec::new(), rest: Vec::new() };
        for (band, baseline) in bands.iter().zip(baselines) {
            let marks = band.marks.iter().map(|[left, right, top, bottom]| {
                let letter = bottom - top <= TALLEST && right - left <= WIDEST;
                let shape = letter.then(|| {
                    let rows = (*top..*bottom).map(|y| y * picture.width);
                    let cut = rows.flat_map(|row| &ink[row + left..row + right]).copied().collect();
                    let shape = self.shape(Shape { width: right - left, ink: cut });
                    self.marks += 1;
                    let seen = &mut self.seen[shape];
                    seen.count += 1;
                    *seen.below.entry(*bottom as i32 - baseline).or_default() += 1;
                    shape
                });
                Mark { shape, left: (strip.left + left) as f32, right: (strip.left + right) as f32 }
            });
            let marks = marks.collect();
            let (top, bottom) = (strip.down + band.top, strip.down + band.bottom);
            let words = Vec::new();
            page.lines.push(Line { marks, top: top as f32, bottom: bottom as f32, words });
        }
        let boxes: Vec<[f32; 4]> =
            words.iter().map(|w| [w.left, w.right, w.top, w.bottom]).collect();
        for word in words {
            let middle = f32::midpoint(word.top, word.bottom);
            let line =
                page.lines.iter_mut().find(|l| l.top - 1.0 <= middle && middle < l.bottom + 1.0);
            let Some(line) = line else {
                page.rest.push(word);
                continue;
            };
            let center = |mark: &Mark| f32::midpoint(mark.left, mark.right);
            let from = line.marks.partition_point(|mark| center(mark) <= word.left - 1.0);
            let to = line.marks.partition_point(|mark| center(mark) < word.right + 1.0);
            line.words.push((word, from..to.max(from)));
        }
        for line in &mut page.lines {
            share_marks(line);
            leave_to_others(line, &boxes);
        }
        self.pages += 1;
        // First words that have one mark for each letter, then the others with their help.
        for even in [true, false] {
            for (line, (word, range)) in
                page.lines.iter().flat_map(|line| line.words.iter().map(move |word| (line, word)))
            {
                let marks = &line.marks[range.clone()];
                if !marks.is_empty() && even == (marks.len() == word.text.chars().count()) {
                    self.count(marks, &word.text, even);
                }
            }
        }
        page
    }

    /// Whether letters don't come back with the same pixels, as in a compressed picture.
    fn is_noisy(&self) -> bool {
        let (shapes, marks) = (self.pictures.len(), self.marks);
        // The first pages always have many new shapes.
        let few_again =
            (self.pages >= 4 && shapes * 5 > marks * 4) || (marks > 4_000 && shapes * 2 > marks);
        shapes > SHAPES || self.pixels > PIXELS || few_again
    }

    fn shape(&mut self, shape: Shape) -> usize {
        *self.shapes.entry(Rc::new(shape)).or_insert_with_key(|shape| {
            self.pixels += shape.ink.len();
            self.pictures.push(Rc::clone(shape));
            self.seen.push(Seen::default());
            self.pictures.len() - 1
        })
    }

    fn count(&mut self, marks: &[Mark], text: &str, even: bool) {
        let letters: Vec<char> = text.chars().collect();
        let parts = if even {
            let agree = marks.iter().zip(&letters).filter(|(mark, letter)| {
                let vote = mark.shape.and_then(|shape| self.seen[shape].vote());
                vote.is_none_or(|vote| vote.chars().eq([**letter]))
            });
            if agree.count() * 10 < marks.len() * 7 {
                return;
            }
            letters.iter().map(char::to_string).collect()
        } else {
            match self.split(marks, &letters) {
                Some((cost, parts)) if cost <= 0.45 * letters.len() as f32 + 1.0 => parts,
                _ => return,
            }
        };
        for (mark, part) in marks.iter().zip(parts).filter(|(_, part)| !part.is_empty()) {
            if let (Some(letter), None) = (part.chars().next(), part.chars().nth(1)) {
                let width = self.widths.entry(letter).or_insert((0.0, 0.0));
                *width = (width.0 + mark.right - mark.left + 1.0, width.1 + 1.0);
            }
            if let Some(shape) = mark.shape {
                *self.seen[shape].votes.entry(part.into()).or_default() += 1;
            }
        }
    }

    /// Splits a word's letters over its marks, with what that split costs. Known marks
    /// must keep their letters, and others take as many as fit their width. `None` if there
    /// are too many letters for the marks.
    fn split(&self, marks: &[Mark], letters: &[char]) -> Option<(f32, Vec<String>)> {
        let all: (f32, f32) =
            self.widths.values().fold((0.0, 0.0), |sum, w| (sum.0 + w.0 / w.1, sum.1 + 1.0));
        let usual = if all.1 > 0.0 { all.0 / all.1 } else { 8.0 };
        let wide: Vec<f32> =
            letters.iter().map(|l| self.widths.get(l).map_or(usual, |w| w.0 / w.1)).collect();
        let row = letters.len() + 1;
        let mut costs = vec![f32::INFINITY; (marks.len() + 1) * row];
        let mut taken = vec![0; costs.len()];
        costs[0] = 0.0;
        for (i, mark) in marks.iter().enumerate() {
            let known = mark.shape.and_then(|shape| self.name(shape));
            let known: Option<Vec<char>> = known.map(|name| name.chars().collect());
            for j in 0..row {
                let before = costs[i * row + j];
                if before.is_infinite() {
                    continue;
                }
                for take in 0..=TOGETHER.min(letters.len() - j) {
                    let part = &letters[j..j + take];
                    let cost = match &known {
                        Some(known) if part == known => 0.0,
                        Some(known) => 1.0 + 0.5 * take.abs_diff(known.len()) as f32,
                        None if take == 0 => 2.0,
                        None => {
                            let width: f32 = wide[j..j + take].iter().sum();
                            let real = mark.right - mark.left + 1.0;
                            0.15 * take as f32 + (width - real).abs() / usual
                        }
                    };
                    let after = (i + 1) * row + j + take;
                    if before + cost < costs[after] {
                        (costs[after], taken[after]) = (before + cost, take);
                    }
                }
            }
        }
        let cost = costs[marks.len() * row + letters.len()];
        if cost.is_infinite() {
            return None;
        }
        let mut parts = vec![String::new(); marks.len()];
        let mut end = letters.len();
        for i in (0..marks.len()).rev() {
            let take = taken[(i + 1) * row + end];
            parts[i] = letters[end - take..end].iter().collect();
            end -= take;
        }
        Some((cost, parts))
    }

    /// The settled name of a shape, or else what recognition says most.
    fn name(&self, shape: usize) -> Option<Rc<str>> {
        let seen = &self.seen[shape];
        let vote = seen.vote();
        match &seen.settled {
            Some(settled) if settled.vote == vote => settled.name.clone(),
            _ => vote,
        }
    }

    /// Names a shape by its votes and by how near it is to the font's letters. Says whether
    /// it looks like that name.
    fn settle(&mut self, shape: usize) -> bool {
        let Some(font) = &mut self.font else { return false };
        let seen = &self.seen[shape];
        let vote = seen.vote();
        if let Some(settled) = seen.settled.as_ref().filter(|settled| settled.vote == vote) {
            return settled.fits;
        }
        if font.effort == 0 {
            return false; // Another page may have time for it.
        }
        let shown = Shown::new(&self.pictures[shape], seen.below() + font.lower);
        let was = vote.as_deref().map_or(1.0, |vote| shown.far(&self.fonts, font, vote, 1.0));
        // Where recognition wavers, the font tells which of its readings is right.
        let (mut read, mut far) = (vote.clone(), was);
        for text in seen.votes.keys().filter(|text| Some(*text) != vote.as_ref()) {
            let other = shown.far(&self.fonts, font, text, far);
            // In a fixed order, though the votes have none.
            if (other, Some(text)) < (far, read.as_ref()) {
                (read, far) = (Some(Rc::clone(text)), other);
            }
        }
        // In a longer run, one wrong letter makes less of a difference.
        let count = read.as_deref().map_or(1, |read| read.chars().count()).max(1);
        let letters = count as f32;
        let mut name = vote.clone();
        let (mut nearest, mut best) = (far, read.as_deref().unwrap_or_default().to_string());
        // A long run that came once and looks right is not worth a search.
        if far >= SAME / letters && (seen.count > 1 || count == 1 || far > EXACT) {
            (nearest, best) =
                shown.nearest(&self.fonts, font, read.as_deref(), far, seen.count > 1);
        }
        // Which stroke it is, is for its word to say.
        let strokes = |text: &str| text.replace(['I', '|'], "l");
        let same = vote.as_deref().is_some_and(|vote| strokes(vote) == strokes(&best));
        let was_read = read.as_deref() == Some(&*best);
        // Nothing speaks against a letter that recognition left out, or read at times.
        let near = if read.is_none() || was_read { FITS } else { EXACT };
        let rare = vote.as_deref().is_some_and(str::is_ascii) && !best.is_ascii();
        let gain = match rare {
            true => CLEARLY,
            false if was_read => ALIKE,
            false => SLIGHTLY / letters,
        };
        far = was;
        // In a run, letters may stand a little closer or wider than this font puts them.
        let clear = was_read || count == 1 || nearest * 2.0 < was;
        if !same && clear && nearest < near && was - nearest > gain {
            (name, far) = (Some(best.into()), nearest);
        }
        if font.drawn.len() > DRAWN {
            font.drawn.retain(|(_, text), _| text.chars().nth(1).is_none());
        }
        let sure = seen.votes.values().sum::<u32>() >= 3 && seen.votes.len() == 1;
        let fits = far < if sure && name == vote { FITS_VOTED } else { FITS };
        self.seen[shape].settled = Some(Settled { vote, name, fits });
        fits
    }

    /// Finds the font in which the letters read so far look most like the picture's.
    fn find_font(&mut self) {
        if self.font.is_some() || self.pages < self.search_at || self.is_noisy() {
            return;
        }
        self.search_at = self.pages * 3;
        let mut known: Vec<(u32, usize, Rc<str>)> = (self.seen.iter().enumerate())
            .filter_map(|(shape, seen)| Some((seen.count, shape, seen.vote()?)))
            .filter(|(_, _, vote)| vote.chars().count() == 1 && ALPHABET.contains(&**vote))
            .collect();
        known.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        // Not more than two shapes of one letter, so that all letters have their say.
        let mut times = HashMap::<Rc<str>, usize>::new();
        known.retain(|(_, _, vote)| {
            let times = times.entry(Rc::clone(vote)).or_default();
            *times += 1;
            *times <= 2
        });
        known.truncate(60);
        if times.len() < FEW {
            return;
        }
        let shown: Vec<_> = (known.iter())
            .map(|(_, shape, vote)| (&self.pictures[*shape], self.seen[*shape].below(), vote))
            .collect();
        let mut best: (f32, Option<Font>) = (FOUND, None);
        // Only if nothing fits, the lines may have been taken to be a row too low or high.
        for rows in [&[0][..], &[-1, 1]] {
            let all: Vec<_> = (self.fonts.names().iter())
                .flat_map(|name| SIZES.map(move |size| (*name, size)))
                .flat_map(|(name, size)| rows.iter().map(move |lower| (name, size, *lower)))
                .collect();
            // The commonest letters tell which few are worth comparing in full.
            let mut likely: Vec<_> =
                all.into_iter().map(|one| (self.score(one, &shown[..FEW]), one)).collect();
            likely.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, (name, size, lower)) in likely.into_iter().take(LIKELY) {
                let score = self.score((name, size, lower), &shown);
                if score > best.0 {
                    let mut found = Font::new(name, size);
                    found.lower = lower;
                    best = (score, Some(found));
                }
            }
            if best.1.is_some() {
                break;
            }
        }
        self.font = best.1;
        self.fitting = (0, 0);
    }

    /// How much these shapes look like their letters in this font, size and row, out of 1.
    fn score(
        &self,
        (name, size, lower): (&'static str, usize, i32),
        shown: &[(&Rc<Shape>, i32, &Rc<str>)],
    ) -> f32 {
        let mut font = Font::new(name, size);
        font.effort = usize::MAX;
        let alike = shown.iter().map(|(shape, below, vote)| {
            let far = Shown::new(shape, below + lower).far(&self.fonts, &mut font, vote, 0.0);
            (1.0 - far / MATCHES).max(0.0)
        });
        alike.sum::<f32>() / shown.len() as f32
    }

    /// The page's words, corrected by all that has been learned until now.
    pub fn correct(&mut self, page: Page) -> Vec<Word> {
        self.find_font();
        if let Some(font) = &mut self.font {
            font.effort = (font.effort + EFFORT).min(SAVED);
        }
        let mut words = page.rest;
        for line in page.lines {
            match self.write(&line) {
                Some(better) => words.extend(better),
                None => words.extend(line.words.into_iter().map(|(word, _)| word)),
            }
        }
        // The text may go on in another font.
        if self.pages.is_multiple_of(SPELL) && self.fitting.0 > 200 {
            if self.fitting.1 * 3 < self.fitting.0 {
                self.font = None;
                self.seen.iter_mut().for_each(|seen| seen.settled = None);
                self.search_at = self.pages + SPELL;
            }
            self.fitting = (0, 0);
        }
        words
    }

    /// A line in which the words that look like the font's letters are written by those.
    /// Other words stay as they were read. `None` if all do.
    fn write(&mut self, line: &Line) -> Option<Vec<Word>> {
        let space = self.font.as_mut()?.width(&self.fonts, ' ')?;
        if are_not_level(line) {
            return None;
        }
        let fits: Vec<bool> =
            line.marks.iter().map(|m| m.shape.is_some_and(|shape| self.settle(shape))).collect();
        self.fitting.0 += fits.len();
        self.fitting.1 += fits.iter().filter(|fits| **fits).count();
        // What stands where, and which word it was read in.
        let mut named: Vec<(&Mark, Rc<str>, Option<usize>)> = Vec::new();
        let mut words: Vec<Word> = Vec::new();
        let mut in_words = vec![false; line.marks.len()];
        let mut better: Vec<Option<Vec<Rc<str>>>> = Vec::new();
        for (number, (word, range)) in line.words.iter().enumerate() {
            in_words[range.clone()].fill(true);
            // A word without marks may have lost them to the one beside it.
            let beside = number.saturating_sub(1)..(number + 2).min(line.words.len());
            let beside = &line.words[beside];
            let have_marks = beside.iter().all(|(_, range)| !range.is_empty())
                && !beside.windows(2).any(|w| letters_reach(&line.marks, &w[0].0, &w[1].0, 0.0));
            let fitting = have_marks && fits[range.clone()].iter().all(|fits| *fits);
            better.push(fitting.then(|| self.names(&line.marks[range.clone()], word)).flatten());
        }
        // A letter more than was read may be one of a word close by, which has it already.
        for number in (0..better.len()).chain((0..better.len()).rev()) {
            let word = &line.words[number].0;
            let Some(text) = better[number].as_ref().map(|names| names.concat()) else { continue };
            if text.chars().count() <= word.text.chars().count() {
                continue;
            }
            let has_it = |other: usize, more: &dyn Fn(&str) -> bool| {
                let near =
                    |other: &Word| (other.left - word.right).max(word.left - other.right) < SPLIT;
                line.words.get(other).is_some_and(|(other, _)| near(other) && more(&other.text))
                    || better.get(other).is_some_and(Option::is_none) && near(&line.words[other].0)
            };
            let (before, after) = (text.strip_suffix(&word.text), text.strip_prefix(&word.text));
            let in_last = |last: &str| before.is_some_and(|more| last.ends_with(more));
            let in_next = |next: &str| after.is_some_and(|more| next.starts_with(more));
            if has_it(number + 1, &in_next) || number > 0 && has_it(number - 1, &in_last) {
                better[number] = None;
            }
        }
        for (number, ((word, range), names)) in line.words.iter().zip(better).enumerate() {
            match names {
                Some(names) => {
                    let marks = line.marks[range.clone()].iter().zip(names);
                    named.extend(marks.map(|(mark, name)| (mark, name, Some(number))));
                }
                None => words.push(word.clone()),
            }
        }
        // What recognition left out.
        for ((mark, fits), in_word) in line.marks.iter().zip(&fits).zip(in_words) {
            let name = mark.shape.filter(|_| *fits && !in_word).and_then(|shape| self.name(shape));
            named.extend(name.map(|name| (mark, name, None)));
        }
        named.sort_by(|a, b| a.0.left.total_cmp(&b.0.left));
        let kept: Vec<f32> = words.iter().map(|word| word.left).collect();
        let mut last: Option<(Word, Option<usize>)> = None;
        let mut strokes = Vec::new();
        for (mark, name, read_in) in named {
            let (left, right) = self.place(mark, &name);
            let stroke = &*name == "l" && self.are_alike(mark, "l", "I");
            if let Some((word, before)) = &mut last {
                // Letters that were read as one word need a wide gap to come apart, and
                // those of two words need to touch to be one.
                let apart = match (read_in, *before) {
                    (Some(this), Some(before)) if this == before => 0.65,
                    (Some(_), Some(_)) => 0.2,
                    _ => 0.45,
                };
                let gap = (left - word.right) / space;
                let between = kept.iter().any(|kept| word.left < *kept && *kept < left);
                let stroke_at = |letter: Option<char>| {
                    letter.and_then(|letter| ['\'', '‘', '’'].iter().position(|one| *one == letter))
                };
                let ends = stroke_at(word.text.chars().next_back());
                // Not if they were read as two single ones, as code has them.
                let two_were_read = read_in.is_some_and(|number| {
                    ["''", "‘‘", "’’", "‘’"]
                        .iter()
                        .any(|two| line.words[number].0.text.contains(two))
                });
                let quote = ends.zip(stroke_at(name.chars().next())).filter(|_| !two_were_read);
                if let Some((one, two)) = quote.filter(|_| gap < apart && !between) {
                    // Both strokes of a double one.
                    word.text.pop();
                    word.text.push(if one == two { ['"', '“', '”'][one] } else { '"' });
                    word.text.extend(name.chars().skip(1));
                    word.right = right;
                    *before = read_in;
                    continue;
                }
                if gap < 1.75 && !between {
                    if gap >= apart {
                        word.text.push(' ');
                    }
                    word.text.push_str(&name);
                    word.right = right;
                    *before = read_in;
                    if stroke {
                        strokes.push(word.text.len() - 1);
                    }
                    continue;
                }
            }
            words.extend(last.take().map(|(word, _)| lone_strokes(word, &strokes)));
            strokes.clear();
            if stroke {
                strokes.push(0);
            }
            let (top, bottom) = (line.top, line.bottom);
            let word =
                Word { text: name.to_string(), left, right, top, bottom, space: Some(space) };
            last = Some((word, read_in));
        }
        words.extend(last.map(|(word, _)| lone_strokes(word, &strokes)));
        Some(words)
    }

    /// The names of a word's marks, with recognition's say where two letters look alike.
    fn names(&mut self, marks: &[Mark], word: &Word) -> Option<Vec<Rc<str>>> {
        let letters: Vec<char> = word.text.chars().collect();
        let (_, parts) = self.split(marks, &letters)?;
        let mut names = Vec::new();
        for (number, (mark, part)) in marks.iter().zip(&parts).enumerate() {
            let mut name = self.name(mark.shape?)?;
            // A letter that was read once and is the next mark's isn't written here too.
            let extra = name.strip_prefix(&**part).filter(|extra| !extra.is_empty());
            let next = parts.get(number + 1).filter(|_| !part.is_empty());
            if extra.zip(next).is_some_and(|(extra, next)| next.starts_with(extra)) {
                name = part.as_str().into();
            }
            // What was read must be found again or be replaced, not get lost.
            // Two or three letters can be one, as with "rn" and "m".
            let (were, are) = (part.chars().count(), name.chars().count());
            if were > are && (were > 3 || part.contains(&*name)) {
                return None;
            }
            let same_length = part.chars().count() == name.chars().count();
            let read = *name != *part && same_length && self.are_alike(mark, &name, part);
            names.push(if read { part.as_str().into() } else { name });
        }
        Some(names)
    }

    /// Where a mark's first letter begins and its last one ends, with the paper that the
    /// font puts around them.
    fn place(&mut self, mark: &Mark, name: &str) -> (f32, f32) {
        let Some(font) = &mut self.font else { return (mark.left, mark.right) };
        let (first, last) = (name.chars().next(), name.chars().next_back());
        let mut around = |letter: Option<char>| {
            let letter = letter?;
            let (from, to) = font.letter(&self.fonts, 0, letter)?.edges()?;
            Some((from, font.width(&self.fonts, letter)? - to))
        };
        let before = around(first).map_or(0.0, |(before, _)| before);
        let after = around(last).map_or(0.0, |(_, after)| after);
        (mark.left - before, mark.right + after)
    }

    fn are_alike(&mut self, mark: &Mark, name: &str, other: &str) -> bool {
        let (Some(font), Some(shape)) = (&mut self.font, mark.shape) else { return false };
        let shown = Shown::new(&self.pictures[shape], self.seen[shape].below() + font.lower);
        let far = shown.far(&self.fonts, font, name, 1.0);
        let strokes = |text: &str| text.chars().all(|letter| STROKES.contains(letter));
        let alike = if strokes(name) && strokes(other) { STROKES_ALIKE } else { ALIKE };
        shown.far(&self.fonts, font, other, 1.0) <= far + alike
    }
}

/// Strokes that can be an "I" or an "l" are an "I" in a word of its own, and where all
/// other letters are capitals.
fn lone_strokes(mut word: Word, strokes: &[usize]) -> Word {
    let text = &mut word.text;
    for at in strokes.iter().copied() {
        let before = text[..at].chars().rev().take_while(|letter| letter.is_alphabetic());
        let after = text[at + 1..].chars().take_while(|letter| letter.is_alphabetic());
        let others: Vec<char> = before.chain(after).filter(|letter| *letter != 'l').collect();
        let next = text[at + 1..].chars().next();
        let own = text[..at].chars().next_back().is_none_or(|letter| letter == ' ')
            && next.is_none_or(|letter| [' ', '\'', '’'].contains(&letter));
        if own || !others.is_empty() && others.iter().all(|letter| letter.is_uppercase()) {
            text.replace_range(at..=at, "I");
        }
    }
    word
}

/// A shape made ready to compare./// A shape made ready to compare.
struct Shown {
    soft: Soft,
}

impl Shown {
    fn new(shape: &Shape, below: i32) -> Self {
        let ink: Vec<i32> = shape.ink.iter().map(|ink| i32::from(*ink)).collect();
        let height = (shape.ink.len() / shape.width) as i32;
        Self { soft: Soft::new(below - height, shape.width, &ink) }
    }

    /// How far this is from the text, exactly only if it is nearer than `limit`.
    fn far<F: Fonts>(&self, fonts: &F, font: &mut Font, text: &str, limit: f32) -> f32 {
        let mut best = 1.0f32;
        let width = self.soft.width as f32 - 2.0;
        // Letters that are placed on whole pixels, or closer together, add up.
        let slack = 2.5 + text.chars().count() as f32 * 0.5;
        if font.ink_width(fonts, text).is_none_or(|ink| (ink - width).abs() > slack) {
            return best; // Not worth drawing.
        }
        for (tried, way) in WAYS.into_iter().enumerate() {
            if tried == 1 && best > limit + 0.12 || tried == TELLING && best > limit + 0.03 {
                break;
            }
            let Some(drawn) = font.soft(fonts, way, text) else { continue };
            let wider = self.soft.width as i32 - drawn.width as i32;
            if wider.abs() <= 2 {
                for along in wider.min(0)..=wider.max(0) {
                    best = best.min(self.soft.unlike(drawn, along, None));
                }
            }
        }
        best
    }

    /// How far the start of this is from the text, if there is more after it.
    fn starts_with<F: Fonts>(&self, fonts: &F, font: &mut Font, text: &str) -> Option<f32> {
        let mut best = None;
        if font.ink_width(fonts, text)? + 1.0 > self.soft.width as f32 {
            return None;
        }
        for way in WAYS.into_iter().take(TELLING + 2) {
            let Some(drawn) = font.soft(fonts, way, text) else { continue };
            // The last columns also hold the start of the next letter.
            let columns = drawn.width.saturating_sub(3);
            if columns > 1 && columns + 2 < self.soft.width {
                let far = self.soft.unlike(drawn, 0, Some(columns));
                best = Some(best.map_or(far, |best: f32| best.min(far)));
            }
        }
        best
    }

    /// The text that looks most like this, beginning with the one that was read. Only a
    /// shape that came often is worth a search for more than one other letter.
    fn nearest<F: Fonts>(
        &self,
        fonts: &F,
        font: &mut Font,
        read: Option<&str>,
        far: f32,
        often: bool,
    ) -> (f32, String) {
        let mut best = (1.0, String::new());
        if let Some(read) = read.filter(|read| read.chars().count() <= SEARCHED) {
            best = (far, read.to_string());
            // Each round corrects one letter.
            for _ in 0..read.chars().count() {
                let now: Vec<char> = best.1.chars().collect();
                let before = best.0;
                for place in 0..now.len() {
                    let others = if before < EXACT * 1.5 {
                        font.confused_with(fonts, now[place])
                    } else {
                        ALPHABET.chars().filter(|letter| *letter != now[place]).collect()
                    };
                    for letter in others {
                        let mut other = now.clone();
                        other[place] = letter;
                        let other: String = other.into_iter().collect();
                        let far = self.far(fonts, font, &other, best.0);
                        if far < best.0 {
                            best = (far, other);
                        }
                    }
                }
                if best.0 >= before {
                    break;
                }
            }
        }
        // A shape that is a letter shorter than what was read also looks a little like it
        // with another letter.
        let first_read = read.filter(|read| read.chars().count() <= SEARCHED);
        let replaced = read.is_some_and(|read| read != best.1);
        // One letter for each round.
        for _ in 0..2 {
            let before = best.0;
            if before <= if replaced { SAME } else { EXACT } {
                break;
            }
            // One letter too many was read at an end, or one too few.
            let read: Vec<char> = best.1.chars().collect();
            let mut others: Vec<String> = Vec::new();
            if let [first, inner @ .., last] = &*read {
                others.push([&[*first], inner].concat().into_iter().collect());
                others.push([inner, &[*last]].concat().into_iter().collect());
            }
            let mut bases = vec![best.1.clone()];
            bases.extend(first_read.filter(|_| replaced).map(String::from));
            for base in bases.iter().filter(|base| !base.is_empty()) {
                others.extend(ALPHABET.chars().map(|letter| format!("{base}{letter}")));
                others.extend(ALPHABET.chars().map(|letter| format!("{letter}{base}")));
            }
            for other in others {
                let far = self.far(fonts, font, &other, best.0);
                if far < best.0 {
                    best = (far, other);
                }
            }
            if best.0 >= before {
                break;
            }
        }
        if best.0 > EXACT && self.soft.width < font.size * 3 {
            // Recognition took it for the wrong number of letters, or didn't read it.
            let mut starts = vec![String::new()];
            for _ in 0..if often { SEARCHED } else { 1 } {
                let mut next = Vec::new();
                for start in &starts {
                    for letter in ALPHABET.chars() {
                        let text = format!("{start}{letter}");
                        let far = self.far(fonts, font, &text, best.0);
                        if far < best.0 {
                            best = (far, text.clone());
                        }
                        match self.starts_with(fonts, font, &text) {
                            Some(far) if far < 0.06 => next.push((far, text)),
                            _ => {}
                        }
                    }
                }
                next.sort_by(|a, b| a.0.total_cmp(&b.0));
                starts = next.into_iter().take(6).map(|(_, text)| text).collect();
                if best.0 < EXACT || starts.is_empty() {
                    break;
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const WIDE: usize = 8;
    const PITCH: usize = 18;
    const BASE: usize = 12;

    /// A font in which each letter is a made-up block of ink.
    struct MadeUp;

    fn ink(letter: char) -> Vec<u8> {
        let mut random = u32::from(letter);
        let mut next = || {
            random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            random >> 16
        };
        (0..54).map(|i| if i / 6 == 8 || next() % 2 == 0 { 255 } else { 0 }).collect()
    }

    impl Fonts for MadeUp {
        fn names(&self) -> &[&'static str] {
            &["Made up"]
        }
        fn width(&self, _: &str, _: char) -> Option<f32> {
            Some(WIDE as f32 / 14.0)
        }
        fn step(&self, _: &str, _: usize, _: char) -> Option<usize> {
            Some(WIDE)
        }
        fn draw(&self, _: &str, size: usize, _: usize, letter: char) -> Option<Drawn> {
            let pixels = ink(letter).iter().map(|ink| 255 - ink).collect();
            let picture = Picture { width: 6, height: 9, pixels };
            (size == 14).then_some(Drawn { picture, origin: 0, baseline: 9 })
        }
    }

    /// Lines in that font, and their words with `mistake` made in each letter.
    fn page(lines: &[&str], mistake: impl Fn(char) -> Option<char>) -> (Strip, Vec<Word>) {
        let (width, height) = (400, lines.len() * PITCH);
        let mut pixels = vec![255; width * height];
        let mut words = Vec::new();
        for (row, line) in lines.iter().enumerate() {
            for (column, letter) in line.chars().enumerate().filter(|(_, letter)| *letter != ' ') {
                for (i, ink) in ink(letter).iter().enumerate() {
                    let y = row * PITCH + BASE - 9 + i / 6;
                    pixels[y * width + 10 + column * WIDE + i % 6] = 255 - ink;
                }
            }
            let mut column = 0;
            for word in line.split(' ') {
                let read: String = word.chars().filter_map(&mistake).collect();
                if !read.is_empty() {
                    words.push(Word {
                        text: read,
                        left: (10 + column * WIDE) as f32,
                        right: (8 + (column + word.len()) * WIDE) as f32,
                        top: (row * PITCH + BASE - 9) as f32,
                        bottom: (row * PITCH + BASE) as f32,
                        space: None,
                    });
                }
                column += word.len() + 1;
            }
        }
        (Strip { picture: Picture { width, height, pixels }, left: 0, down: 0 }, words)
    }

    const TEXT: [&str; 6] = [
        "the quick brown fox jumps over 100 lazy dogs", "if (count == 0) {",
        "    return total - 50;", "}", "pack my box with five dozen jugs",
        "sphinx of black quartz judge my vow 0",
    ];

    fn write((strip, words): (Strip, Vec<Word>)) -> String {
        let mut letters = Letters::new(MadeUp);
        let page = letters.learn(&strip, words);
        crate::picture::Writer::default().write(letters.correct(page))
    }

    #[test]
    fn letters_that_are_always_misread_or_left_out_come_back() {
        let mistake = |letter| match letter {
            '0' => Some('e'),
            '}' | '=' => None,
            other => Some(other),
        };
        assert_eq!(write(page(&TEXT, mistake)), TEXT.join("\r\n"));
    }

    #[test]
    fn words_joined_by_recognition_come_apart() {
        let (strip, mut words) = page(&TEXT, Some);
        let second = words.remove(1);
        words[0].text.push_str(&second.text);
        words[0].right = second.right;
        assert_eq!(write((strip, words)), TEXT.join("\r\n"));
    }

    #[test]
    fn a_picture_in_no_known_font_is_left_to_recognition() {
        let (mut strip, words) = page(&TEXT, |letter| (letter != '}').then_some(letter));
        // Upside down in each line, so that no letter looks as the font has it.
        for line in strip.picture.pixels.chunks_mut(400 * PITCH) {
            line[400 * 3..400 * BASE].reverse();
        }
        let read: Vec<_> = words.iter().map(|word| word.text.clone()).collect();
        let mut letters = Letters::new(MadeUp);
        let page = letters.learn(&strip, words);
        let words = letters.correct(page);
        assert_eq!(words.iter().map(|word| word.text.clone()).collect::<Vec<_>>(), read);
        assert!(words.iter().all(|word| word.space.is_none()));
    }

    /// A font that has only some letters in common with the made-up one.
    struct Similar;

    impl Fonts for Similar {
        fn names(&self) -> &[&'static str] {
            &["Similar"]
        }
        fn width(&self, font: &str, letter: char) -> Option<f32> {
            MadeUp.width(font, letter)
        }
        fn step(&self, font: &str, size: usize, letter: char) -> Option<usize> {
            MadeUp.step(font, size, letter)
        }
        fn draw(&self, font: &str, size: usize, way: usize, letter: char) -> Option<Drawn> {
            let other = if u32::from(letter) % 5 < 3 { 'é' } else { letter };
            MadeUp.draw(font, size, way, other)
        }
    }

    #[test]
    fn a_font_that_only_looks_alike_changes_nothing() {
        let (strip, words) = page(&TEXT, Some);
        let read: Vec<String> = words.iter().map(|word| word.text.clone()).collect();
        let mut letters = Letters::new(Similar);
        let learned = letters.learn(&strip, words);
        let written = letters.correct(learned);
        assert!(letters.font.is_none());
        assert_eq!(written.into_iter().map(|word| word.text).collect::<Vec<_>>(), read);
    }

    #[test]
    fn a_word_split_inside_letters_that_touch_is_written_once() {
        for (at, off) in (1..7).flat_map(|at| [(at, 0.0), (at, 1.0), (at, 2.0)]) {
            let (mut strip, mut words) = page(&["judge revenue vow"], Some);
            // The letters on both sides of the split touch.
            let x = 10 + (6 + at) * WIDE - 2;
            strip.picture.pixels[(BASE - 1) * 400 + x..][..2].fill(0);
            let whole = words.remove(1);
            for (from, to) in [(0, at), (at, 7)] {
                let left = whole.left + (from * WIDE) as f32;
                let right = whole.left + (to * WIDE) as f32 - 2.0;
                let left = left + off;
                words.push(Word {
                    text: whole.text[from..to].into(),
                    left,
                    right,
                    ..whole.clone()
                });
            }
            let mut letters = Letters::new(MadeUp);
            let (known, read) = page(&TEXT, Some);
            let first = letters.learn(&known, read);
            letters.correct(first);
            let learned = letters.learn(&strip, words);
            let written = crate::picture::Writer::default().write(letters.correct(learned));
            assert_eq!(written.trim(), "judge revenue vow", "split at {at}, {off} away");
        }
    }

    #[test]
    fn an_underscore_belongs_to_its_line() {
        let mut ink = vec![0; 40 * 30];
        for y in 3..12 {
            ink[y * 40 + 2..y * 40 + 8].fill(255);
        }
        ink[14 * 40 + 9..14 * 40 + 15].fill(255);
        assert_eq!(bands(&ink, 40, 9, &[(3.0, 15.0)]).len(), 1);
        // A line of its own if no word reaches down to it.
        assert_eq!(bands(&ink, 40, 9, &[(3.0, 12.0)]).len(), 2);
    }

    #[test]
    fn what_no_mark_shows_is_not_dropped() {
        let (strip, mut words) = page(&TEXT, Some);
        words[3].text.push('_');
        let mut letters = Letters::new(MadeUp);
        let learned = letters.learn(&strip, words);
        let written = letters.correct(learned);
        assert!(letters.font.is_some());
        assert!(written.iter().any(|word| word.text.contains("fox_")));
    }

    #[test]
    fn letters_whose_pixels_never_repeat_are_not_learned() {
        let mut letters = Letters::new(MadeUp);
        for round in 0..8u8 {
            let (mut strip, words) = page(&TEXT, |l| Some(if l == '0' { 'e' } else { l }));
            let noise = |i: usize| ((i * 31 + usize::from(round) * 17) % 97) as u8;
            strip.picture.pixels.iter_mut().enumerate().for_each(|(i, pixel)| {
                if *pixel == 0 {
                    *pixel = noise(i);
                }
            });
            letters.learn(&strip, words);
        }
        assert!(letters.is_noisy());
        let (strip, words) = page(&TEXT, Some);
        let count = words.len();
        let page = letters.learn(&strip, words);
        assert_eq!(letters.correct(page).len(), count);
    }

    proptest! {
        /// With the font known, words that were read right stay, whatever is around them.
        #[test]
        fn no_word_is_lost_or_changed(
            words in prop::collection::vec("[a-zA-Z0-9.,]{1,14}", 1..7),
            line in (0usize..18, 0usize..400, 0usize..400, any::<u8>()),
            shift in 0usize..PITCH,
        ) {
            let mut letters = Letters::new(MadeUp);
            let (strip, read) = page(&TEXT, Some);
            let first = letters.learn(&strip, read);
            letters.correct(first);
            let text: String = words.join(" ").chars().take(46).collect();
            let text = text.trim();
            let (mut strip, mut read) = page(&[text, "judge my vow", text], Some);
            // An underline, a highlight, or a border.
            let (row, from, to, shade) = line;
            for rows in strip.picture.pixels[..PITCH * 400].chunks_mut(400).skip(row).take(1 + shift) {
                rows[from.min(to)..from.max(to)].iter_mut().for_each(|p| *p = (*p).min(shade));
            }
            read.retain(|word| !word.text.is_empty());
            let learned = letters.learn(&strip, read);
            let written = crate::picture::Writer::default().write(letters.correct(learned));
            let words = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
            let wanted = words(&format!("{text} judge my vow {text}"));
            let written = words(&written);
            // What stands beside a word may look like a letter, but takes none away.
            for word in wanted {
                prop_assert!(written.iter().any(|w| w.contains(&word)), "{word} in {written:?}");
            }
        }

        /// Whatever is in a picture and wherever words are said to be, no text is lost
        /// when nothing is known of the letters.
        #[test]
        fn any_picture_and_words_are_taken(
            pixels in prop::collection::vec(any::<u8>(), 600),
            words in prop::collection::vec(("[a-zé]{1,9}", -50f32..90.0, 0f32..60.0, -9f32..40.0), 0..9),
        ) {
            let strip =
                Strip { picture: Picture { width: 30, height: 20, pixels }, left: 0, down: 0 };
            let words: Vec<Word> = words
                .into_iter()
                .map(|(text, left, wide, top)| Word {
                    text, left, right: left + wide, top, bottom: top + 9.0, space: None,
                })
                .collect();
            // Two words in one mark may become one.
            let all = |words: &[Word]| {
                let mut all: Vec<char> = words.iter().flat_map(|w| w.text.chars()).collect();
                all.sort_unstable();
                all
            };
            let before = all(&words);
            let mut letters = Letters::new(MadeUp);
            let page = letters.learn(&strip, words);
            prop_assert_eq!(all(&letters.correct(page)), before);
        }
    }
}
