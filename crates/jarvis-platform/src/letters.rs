//! Reads letters more exactly than recognition alone, by their shapes.
//!
//! On a screen, one letter is drawn with the same pixels over and over. So each shape is
//! named once, by what recognition says about all its copies, and is then compared with
//! letters drawn in this computer's fonts. That finds letters that recognition always
//! mistakes or leaves out. Where shapes don't repeat or no font fits, recognition's own
//! words stay as they are.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;
use std::rc::Rc;

use crate::picture::{self, Picture, Strip, Word};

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
    fn draw(&self, font: &str, size: usize, smoothing: usize, letter: char) -> Option<Drawn>;
}

/// Darker than this counts as ink.
const INK: u8 = 24;
/// Letters that touch are one shape. Longer runs are left to recognition.
const TOGETHER: usize = 12;
/// Runs longer than this are taken as read, or not named.
const SEARCHED: usize = 6;
/// Shapes further apart than this from every letter have no name.
const FAR: f32 = 0.06;
/// Closer than this, a shape is that letter.
const NEAR: f32 = 0.035;
/// How much closer another letter must be to overrule recognition.
const CLEARLY: f32 = 0.025;
/// This close, a shape was drawn in this very font, and a small difference is enough.
const EXACT: f32 = 0.0075;
/// How many letters may be mistaken for one letter.
const CONFUSED: usize = 8;
const SLIGHTLY: f32 = 0.003;
/// Closer than this to what was read, nothing else needs to be tried.
const SAME: f32 = 0.004;
/// Letters that look this much alike are told apart by recognition, from their word.
const ALIKE: f32 = 0.001;
/// In many fonts these differ by a fraction of a pixel, or not at all.
const STROKES: &str = "Il|";
const STROKES_ALIKE: f32 = 0.01;
/// More shapes than text has, as in a photo or a blurred picture, are not learned.
const SHAPES: usize = 20_000;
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
    ink: Vec<f32>,
    length: f32,
}

impl Soft {
    fn new(top: i32, width: usize, ink: &[f32]) -> Self {
        let height = ink.len() / width.max(1);
        let (wide, high) = (width + 2, height + 2);
        let at = |x: usize, y: usize| {
            if (1..=width).contains(&x) && (1..=height).contains(&y) {
                ink[(y - 1) * width + x - 1]
            } else {
                0.0
            }
        };
        let mut soft = Vec::with_capacity(wide * high);
        for y in 0..high {
            for x in 0..wide {
                let row = |y: usize| at(x.wrapping_sub(1), y) + 2.0 * at(x, y) + at(x + 1, y);
                soft.push((row(y.wrapping_sub(1)) + 2.0 * row(y) + row(y + 1)) / 16.0);
            }
        }
        let length = soft.iter().map(|ink| ink * ink).sum::<f32>().sqrt();
        Self { top: top - 1, width: wide, ink: soft, length }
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
            both += mine.iter().zip(theirs).take(end).map(|(a, b)| a * b).sum::<f32>();
        }
        let length = |soft: &Self| match columns {
            None => soft.length,
            Some(end) => {
                let rows = soft.ink.chunks(soft.width).flat_map(|row| row.iter().take(end));
                rows.map(|ink| ink * ink).sum::<f32>().sqrt()
            }
        };
        1.0 - both / (length(self) * length(other)).max(f32::EPSILON)
    }
}

/// A run of letters that touch, or one letter, where it stands in the text.
struct Mark {
    shape: usize,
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
    drawn: HashMap<(usize, String), Vec<Soft>>,
}

pub struct Letters<F> {
    fonts: F,
    font: Option<Font>,
    /// How many pages were seen before the next search for the font.
    search_at: usize,
    pages: usize,
    marks: usize,
    shapes: HashMap<Shape, usize>,
    pictures: Vec<Shape>,
    seen: Vec<Seen>,
    widths: HashMap<char, (f32, f32)>,
}

const SHIFTS: usize = 4;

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
        if let Some(soft) = self.draw(fonts, 0, letter.encode_utf8(&mut [0; 4]), 0.0) {
            let shown = Shown { soft };
            for other in ALPHABET.chars().filter(|other| *other != letter) {
                others.push((shown.far(fonts, self, other.encode_utf8(&mut [0; 4])), other));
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
        drawn.or_insert_with(|| fonts.draw(name, size, smoothing, letter)).as_ref()
    }

    /// The text in this font, beginning at each quarter of a pixel.
    fn soft<F: Fonts>(&mut self, fonts: &F, smoothing: usize, text: &str) -> &[Soft] {
        let key = (smoothing, text.to_string());
        if !self.drawn.contains_key(&key) {
            let drawn = (0..SHIFTS)
                .filter_map(|shift| self.draw(fonts, smoothing, text, shift as f32 / SHIFTS as f32))
                .collect();
            self.drawn.insert(key.clone(), drawn);
        }
        &self.drawn[&key]
    }

    fn draw<F: Fonts>(
        &mut self,
        fonts: &F,
        smoothing: usize,
        text: &str,
        shift: f32,
    ) -> Option<Soft> {
        let mut places = Vec::new();
        let mut along = shift;
        for letter in text.chars() {
            self.letter(fonts, smoothing, letter)?;
            places.push((along, letter));
            along += self.width(fonts, letter)?;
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
    let cut: Vec<f32> = ink.chunks(width).flat_map(|row| &row[first..=last]).copied().collect();
    Some(Soft::new(-(up as i32), last + 1 - first, &cut))
}

/// The marks of a picture's lines: rows with ink, and in them columns with ink.
struct Band {
    top: usize,
    bottom: usize,
    /// First and last column, first and last row.
    marks: Vec<[usize; 4]>,
}

fn bands(ink: &[u8], width: usize) -> Vec<Band> {
    let inky = |row: &[u8]| row.iter().any(|ink| *ink > INK);
    let mut rows: Vec<(usize, usize)> = Vec::new();
    for (y, _) in ink.chunks(width).enumerate().filter(|(_, row)| inky(row)) {
        match rows.last_mut() {
            Some(last) if last.1 == y => last.1 = y + 1,
            _ => rows.push((y, y + 1)),
        }
    }
    let mut heights: Vec<_> = rows.iter().map(|(top, bottom)| bottom - top).collect();
    heights.sort_unstable();
    // Of a line that is full, not of one with only a dot.
    let usual = heights.get(heights.len() * 3 / 4).copied().unwrap_or(0);
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (top, bottom) in rows {
        match merged.last_mut() {
            // The dot of an i, or both strokes of an equals sign.
            Some(last) if top - last.1 <= usual.div_ceil(3) && bottom - last.0 <= usual * 5 / 4 => {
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
            seen: Vec::new(),
            widths: HashMap::new(),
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
        let bands = bands(&ink, picture.width);
        let baselines = baselines(&bands);
        let mut page = Page { lines: Vec::new(), rest: Vec::new() };
        for (band, baseline) in bands.iter().zip(baselines) {
            let marks = band.marks.iter().map(|[left, right, top, bottom]| {
                let rows = (*top..*bottom).map(|y| y * picture.width);
                let cut = rows.flat_map(|row| &ink[row + left..row + right]).copied().collect();
                let shape = self.shape(Shape { width: right - left, ink: cut });
                let seen = &mut self.seen[shape];
                self.marks += 1;
                seen.count += 1;
                *seen.below.entry(*bottom as i32 - baseline).or_default() += 1;
                Mark { shape, left: (strip.left + left) as f32, right: (strip.left + right) as f32 }
            });
            let marks = marks.collect();
            let (top, bottom) = (strip.down + band.top, strip.down + band.bottom);
            let words = Vec::new();
            page.lines.push(Line { marks, top: top as f32, bottom: bottom as f32, words });
        }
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
            line.words.sort_by_key(|(_, marks)| marks.start);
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
        self.pictures.len() > SHAPES || (self.pages >= 4 && self.pictures.len() * 2 > self.marks)
    }

    fn shape(&mut self, shape: Shape) -> usize {
        *self.shapes.entry(shape).or_insert_with_key(|shape| {
            self.pictures.push(shape.clone());
            self.seen.push(Seen::default());
            self.pictures.len() - 1
        })
    }

    fn count(&mut self, marks: &[Mark], text: &str, even: bool) {
        let letters: Vec<char> = text.chars().collect();
        let parts = if even {
            let agree = marks.iter().zip(&letters).filter(|(mark, letter)| {
                let vote = self.seen[mark.shape].vote();
                vote.is_none_or(|vote| vote.chars().eq([**letter]))
            });
            if agree.count() * 10 < marks.len() * 7 {
                return;
            }
            letters.iter().map(char::to_string).collect()
        } else {
            let (cost, parts) = self.split(marks, &letters);
            if cost > 0.45 * letters.len() as f32 + 1.0 {
                return;
            }
            parts
        };
        for (mark, part) in marks.iter().zip(parts).filter(|(_, part)| !part.is_empty()) {
            if let (Some(letter), None) = (part.chars().next(), part.chars().nth(1)) {
                let width = self.widths.entry(letter).or_insert((0.0, 0.0));
                *width = (width.0 + mark.right - mark.left + 1.0, width.1 + 1.0);
            }
            *self.seen[mark.shape].votes.entry(part.into()).or_default() += 1;
        }
    }

    /// Splits a word's letters over its marks, with what that split costs. Known marks
    /// must keep their letters, and others take as many as fit their width.
    fn split(&self, marks: &[Mark], letters: &[char]) -> (f32, Vec<String>) {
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
            let known = self.name(mark.shape);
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
        let mut parts = vec![String::new(); marks.len()];
        let mut end = letters.len();
        for i in (0..marks.len()).rev() {
            let take = taken[(i + 1) * row + end];
            parts[i] = letters[end - take..end].iter().collect();
            end -= take;
        }
        (costs[marks.len() * row + letters.len()], parts)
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

    /// Names a shape by its votes and by how near it is to the font's letters.
    fn settle(&mut self, shape: usize) {
        let Some(font) = &mut self.font else { return };
        let seen = &self.seen[shape];
        let vote = seen.vote();
        if seen.settled.as_ref().is_some_and(|settled| settled.vote == vote) {
            return;
        }
        let latin = |text: &str| text.chars().all(|letter| ALPHABET.contains(letter));
        let own = vote.clone();
        let mut name = vote.clone();
        if own.as_deref().is_none_or(latin) {
            let shown = Shown::new(&self.pictures[shape], seen.below());
            let was = own.as_deref().map_or(1.0, |own| shown.far(&self.fonts, font, own));
            // In a longer run, one wrong letter makes less of a difference.
            let letters = own.as_deref().map_or(1, |own| own.chars().count()).max(1) as f32;
            let (far, best) = if was < SAME / letters {
                (was, String::new())
            } else {
                shown.nearest(&self.fonts, font, own.as_deref(), was)
            };
            let strokes = |text: &str| text.replace(['I', '|'], "l");
            // Which stroke it is, is for its word to say.
            let same = own.as_deref().is_some_and(|own| strokes(own) == strokes(&best));
            let clear = !same
                && ((far < EXACT && was - far > SLIGHTLY / letters)
                    || (far < NEAR && was - far > CLEARLY));
            if clear || (own.is_none() && far < FAR) {
                name = Some(best.into());
            }
        }
        self.seen[shape].settled = Some(Settled { vote, name });
        if font.drawn.len() > DRAWN {
            font.drawn.retain(|(_, text), _| text.chars().nth(1).is_none());
        }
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
        known.truncate(40);
        let mut different: Vec<_> = known.iter().map(|(_, _, vote)| vote).collect();
        different.sort_unstable();
        different.dedup();
        if different.len() < 12 {
            return;
        }
        let shown: Vec<_> = (known.iter())
            .map(|(_, shape, vote)| {
                (Shown::new(&self.pictures[*shape], self.seen[*shape].below()), vote)
            })
            .collect();
        let mut best = (FAR, None);
        for name in self.fonts.names() {
            for size in SIZES {
                let mut font = Font::new(name, size);
                let mut sum = 0.0;
                for (one, vote) in &shown {
                    // A few letters may be misread.
                    sum += one.far(&self.fonts, &mut font, vote).min(0.3);
                    if sum > best.0 * shown.len() as f32 {
                        break; // Even if all others fitted, it would be worse.
                    }
                }
                let far = sum / shown.len() as f32;
                if far < best.0 {
                    best = (far, Some(font));
                }
            }
        }
        self.font = best.1;
    }

    /// The page's words, corrected by all that has been learned until now, and how wide a
    /// space is if the font is known.
    pub fn correct(&mut self, page: Page) -> (Vec<Word>, Option<f32>) {
        self.find_font();
        let mut words = page.rest;
        for line in page.lines {
            for mark in &line.marks {
                self.settle(mark.shape);
            }
            match self.write(&line) {
                Some(better) => words.extend(better),
                None => words.extend(line.words.into_iter().map(|(word, _)| word)),
            }
        }
        (words, self.space())
    }

    fn space(&mut self) -> Option<f32> {
        self.font.as_mut()?.width(&self.fonts, ' ')
    }

    /// A line from the names of its marks, unless too few have one.
    fn write(&mut self, line: &Line) -> Option<Vec<Word>> {
        let mut names: Vec<_> = line.marks.iter().map(|mark| self.name(mark.shape)).collect();
        let unnamed = names.iter().filter(|name| name.is_none()).count();
        if self.font.is_none() || unnamed * 3 > names.len() {
            return None;
        }
        for (word, range) in line.words.iter().filter(|(_, range)| !range.is_empty()) {
            let marks = &line.marks[range.clone()];
            let letters: Vec<char> = word.text.chars().collect();
            let (_, parts) = self.split(marks, &letters);
            for ((mark, name), part) in marks.iter().zip(&mut names[range.clone()]).zip(parts) {
                let Some(known) = name else {
                    *name = Some(part.into());
                    continue;
                };
                let same_length = part.chars().count() == known.chars().count();
                if **known != *part && same_length && self.are_alike(mark.shape, known, &part) {
                    *name = Some(part.into());
                }
            }
        }
        // Marks that nothing names are no text, unless recognition read them as such.
        let marks = line.marks.iter().zip(names);
        let named = marks.filter_map(|(mark, name)| Some((mark, name.filter(|n| !n.is_empty())?)));
        let mut words: Vec<Word> = Vec::new();
        let space = self.space()?;
        let mut before = None;
        let mut strokes = Vec::new();
        for (mark, name) in named {
            let read_in = line.words.iter().position(|(word, _)| {
                let middle = f32::midpoint(mark.left, mark.right);
                word.left - 1.0 < middle && middle < word.right + 1.0
            });
            // Letters that were read as one word need a wider gap to come apart.
            let apart = if read_in.is_some() && read_in == before { 0.65 } else { 0.45 };
            before = read_in;
            let (left, right) = self.place(mark, &name);
            let stroke = &*name == "l" && self.are_alike(mark.shape, "l", "I");
            match words.last_mut() {
                Some(word) if (left - word.right) < space * apart => {
                    word.text.push_str(&name);
                    word.right = right;
                }
                Some(word) if (left - word.right) < space * 1.5 => {
                    word.text.push(' ');
                    word.text.push_str(&name);
                    word.right = right;
                }
                _ => words.push(Word {
                    text: name.to_string(),
                    left,
                    right,
                    top: line.top,
                    bottom: line.bottom,
                }),
            }
            if stroke {
                let word = words.len() - 1;
                strokes.push((word, words[word].text.len() - 1));
            }
        }
        // A stroke that is a word of its own is the English "I", not an "l".
        for (word, at) in strokes {
            let text = &mut words[word].text;
            let ends = text[at + 1..].starts_with([' ', '\'', '’']) || text.len() == at + 1;
            if ends && (at == 0 || text[..at].ends_with(' ')) {
                text.replace_range(at..=at, "I");
            }
        }
        Some(words)
    }

    /// Where a mark's first letter begins and its last one ends, with the paper that the
    /// font puts around them.
    fn place(&mut self, mark: &Mark, name: &str) -> (f32, f32) {
        let Some(font) = &mut self.font else { return (mark.left, mark.right) };
        let mut wide = 0.0;
        for letter in name.chars() {
            match font.width(&self.fonts, letter) {
                Some(width) => wide += width,
                None => return (mark.left, mark.right),
            }
        }
        let before = name
            .chars()
            .next()
            .and_then(|letter| Some(font.letter(&self.fonts, 0, letter)?.edges()?.0));
        let left = mark.left - before.unwrap_or(0.0);
        (left, left + wide)
    }

    fn are_alike(&mut self, shape: usize, name: &str, other: &str) -> bool {
        let Some(font) = &mut self.font else { return false };
        let shown = Shown::new(&self.pictures[shape], self.seen[shape].below());
        let far = shown.far(&self.fonts, font, name);
        let strokes = |text: &str| text.chars().all(|letter| STROKES.contains(letter));
        let alike = if strokes(name) && strokes(other) { STROKES_ALIKE } else { ALIKE };
        shown.far(&self.fonts, font, other) <= far + alike
    }
}

/// A shape made ready to compare.
struct Shown {
    soft: Soft,
}

impl Shown {
    fn new(shape: &Shape, below: i32) -> Self {
        let ink: Vec<f32> = shape.ink.iter().map(|ink| f32::from(*ink)).collect();
        let height = (shape.ink.len() / shape.width) as i32;
        Self { soft: Soft::new(below - height, shape.width, &ink) }
    }

    fn far<F: Fonts>(&self, fonts: &F, font: &mut Font, text: &str) -> f32 {
        let mut best = 1.0f32;
        let width = self.soft.width as f32 - 2.0;
        if font.ink_width(fonts, text).is_none_or(|ink| (ink - width).abs() > 3.0) {
            return best; // Not worth drawing.
        }
        for smoothing in 0..SMOOTHINGS {
            for drawn in font.soft(fonts, smoothing, text) {
                let wider = self.soft.width as i32 - drawn.width as i32;
                if wider.abs() <= 2 {
                    for along in wider.min(0)..=wider.max(0) {
                        best = best.min(self.soft.unlike(drawn, along, None));
                    }
                }
            }
        }
        best
    }

    /// How far the start of this is from the text, and whether there is more after it.
    fn starts_with<F: Fonts>(&self, fonts: &F, font: &mut Font, text: &str) -> Option<f32> {
        let mut best = None;
        if font.ink_width(fonts, text)? + 1.0 > self.soft.width as f32 {
            return None;
        }
        for smoothing in 0..SMOOTHINGS {
            for drawn in font.soft(fonts, smoothing, text) {
                // The last columns also hold the start of the next letter.
                let columns = drawn.width.saturating_sub(3);
                if columns > 1 && columns + 2 < self.soft.width {
                    let far = self.soft.unlike(drawn, 0, Some(columns));
                    best = Some(best.map_or(far, |best: f32| best.min(far)));
                }
            }
        }
        best
    }

    /// The text that looks most like this, beginning with the one that was read.
    fn nearest<F: Fonts>(
        &self,
        fonts: &F,
        font: &mut Font,
        read: Option<&str>,
        far: f32,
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
                        let far = self.far(fonts, font, &other);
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
        if best.0 > NEAR && self.soft.width < font.size * 4 {
            // Recognition took it for the wrong number of letters, or didn't read it.
            let mut starts = vec![String::new()];
            for _ in 0..SEARCHED {
                let mut next = Vec::new();
                for start in &starts {
                    for letter in ALPHABET.chars() {
                        let text = format!("{start}{letter}");
                        let far = self.far(fonts, font, &text);
                        if far < best.0 {
                            best = (far, text.clone());
                        }
                        match self.starts_with(fonts, font, &text) {
                            Some(far) if far < 0.12 => next.push((far, text)),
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
        let (words, space) = letters.correct(page);
        crate::picture::Writer::default().write(words, space)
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
        let (words, space) = letters.correct(page);
        assert_eq!(words.iter().map(|word| word.text.clone()).collect::<Vec<_>>(), read);
        assert_eq!(space, None);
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
        assert_eq!(letters.correct(page).0.len(), count);
    }

    proptest! {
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
                    text, left, right: left + wide, top, bottom: top + 9.0,
                })
                .collect();
            let count = words.len();
            let mut letters = Letters::new(MadeUp);
            let page = letters.learn(&strip, words);
            prop_assert_eq!(letters.correct(page).0.len(), count);
        }
    }
}
