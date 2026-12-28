//! Reads a long text from pictures of a window that scrolls.
//!
//! What moves when the window scrolls is where the text is. How far it moved says
//! which rows are new, so every row is read once, from a picture that shows it whole.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::VecDeque;
use std::time::Duration;

/// How different a pixel must be to count as changed, or as ink.
const CONTRAST: u8 = 40;
const TILE: usize = 8;
/// Parts of one text may be this many unchanged tiles apart, as at an empty line.
const REACH: usize = 4;
const COLUMNS: usize = 16;

/// Shades of grey, row by row.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Rows and columns from the first up to, not including, the second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: usize,
    pub top: usize,
    pub right: usize,
    pub bottom: usize,
}

impl Area {
    fn and(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    fn size(self) -> usize {
        (self.right - self.left) * (self.bottom - self.top)
    }
}

impl Picture {
    fn row(&self, y: usize) -> &[u8] {
        &self.pixels[y * self.width..][..self.width]
    }

    pub fn whole(&self) -> Area {
        Area { left: 0, top: 0, right: self.width, bottom: self.height }
    }

    /// Whether there is nothing to see, as when an app hides its picture.
    pub fn is_blank(&self) -> bool {
        self.pixels.iter().all(|pixel| pixel.abs_diff(self.pixels[0]) < CONTRAST)
    }

    pub fn crop(&self, area: Area) -> Self {
        let rows = (area.top..area.bottom).flat_map(|y| &self.row(y)[area.left..area.right]);
        Self {
            width: area.right - area.left,
            height: area.bottom - area.top,
            pixels: rows.copied().collect(),
        }
    }

    /// Text recognition reads small letters better when they are larger. The border
    /// keeps letters off the edge.
    pub fn enlarged(&self, times: usize, border: usize) -> Self {
        let paper = background(&self.pixels);
        let (width, height) = (self.width * times + 2 * border, self.height * times + 2 * border);
        let mut pixels = vec![paper; width * height];
        for y in 0..self.height * times {
            // The middle of each new pixel, in units of 1/(2 * times) of an old one.
            let at = |i: usize, size: usize| {
                let place = (2 * i + 1).saturating_sub(times);
                let first = (place / (2 * times)).min(size - 1);
                (first, (first + 1).min(size - 1), place % (2 * times))
            };
            let (above, below, down) = at(y, self.height);
            let (above, below) = (self.row(above), self.row(below));
            let out = &mut pixels[(y + border) * width + border..][..self.width * times];
            for (x, out) in out.iter_mut().enumerate() {
                let (left, right, across) = at(x, self.width);
                let full = 2 * times;
                let mix = |row: &[u8]| {
                    usize::from(row[left]) * (full - across) + usize::from(row[right]) * across
                };
                *out = ((mix(above) * (full - down) + mix(below) * down) / (full * full)) as u8;
            }
        }
        Self { width, height, pixels }
    }
}

/// The most common shade.
pub fn background(pixels: &[u8]) -> u8 {
    let mut counts = [0usize; 256];
    for pixel in pixels {
        counts[usize::from(*pixel)] += 1;
    }
    (0..=255).max_by_key(|shade: &u8| counts[usize::from(*shade)]).unwrap_or(255)
}

/// How many pixels changed.
fn changed(before: &Picture, after: &Picture, area: Area) -> usize {
    (area.top..area.bottom)
        .map(|y| {
            let (one, two) = (before.row(y), after.row(y));
            let pairs = one[area.left..area.right].iter().zip(&two[area.left..area.right]);
            pairs.filter(|(one, two)| one.abs_diff(**two) >= CONTRAST).count()
        })
        .sum()
}

/// Whether more changed than a blinking caret or a clock would. Where there is hardly any
/// text, as in one short line between blank ones, less is enough.
pub fn moved(before: &Picture, after: &Picture, area: Area) -> bool {
    let changed = changed(before, after, area);
    if !(15..=150).contains(&changed) {
        return changed > 150;
    }
    let paper = background(&before.crop(area).pixels);
    // How much ink there is, and how wide it is all together.
    let ink = |picture: &Picture| {
        let (mut count, mut left, mut right) = (0, area.right, area.left);
        for y in area.top..area.bottom {
            for x in area.left..area.right {
                if picture.row(y)[x].abs_diff(paper) >= CONTRAST {
                    (count, left, right) = (count + 1, left.min(x), right.max(x + 1));
                }
            }
        }
        (count, right.saturating_sub(left))
    };
    let ((one, _), (two, wide)) = (ink(before), ink(after));
    // On an empty page a caret is a narrow line, and a letter is wider.
    if one == 0 { wide > 3 } else { changed > ((one + two) / 4).max(40) }
}

/// The connected regions that changed between two pictures of one window.
fn changed_areas(before: &Picture, after: &Picture) -> Vec<Area> {
    let (columns, rows) = (before.width.div_ceil(TILE), before.height.div_ceil(TILE));
    let mut changed = vec![false; columns * rows];
    for y in 0..before.height {
        for (x, (one, two)) in before.row(y).iter().zip(after.row(y)).enumerate() {
            if one.abs_diff(*two) >= CONTRAST {
                changed[y / TILE * columns + x / TILE] = true;
            }
        }
    }
    let mut areas = Vec::new();
    for start in 0..changed.len() {
        if !changed[start] {
            continue;
        }
        let mut area = Area { left: columns, top: rows, right: 0, bottom: 0 };
        let mut queue = vec![start];
        changed[start] = false;
        while let Some(tile) = queue.pop() {
            let (x, y) = (tile % columns, tile / columns);
            area = area.and(Area { left: x, top: y, right: x + 1, bottom: y + 1 });
            for near_y in y.saturating_sub(REACH)..(y + REACH + 1).min(rows) {
                for near_x in x.saturating_sub(REACH)..(x + REACH + 1).min(columns) {
                    let near = near_y * columns + near_x;
                    if std::mem::take(&mut changed[near]) {
                        queue.push(near);
                    }
                }
            }
        }
        areas.push(Area {
            left: area.left * TILE,
            top: area.top * TILE,
            right: (area.right * TILE).min(before.width),
            bottom: (area.bottom * TILE).min(before.height),
        });
    }
    areas
}

/// Whether all that changed is one small place, such as a turning wheel. Text that moves
/// changes over more of its height or width, also where its lines look alike.
fn is_one_spot(changed: &[Area], text: Area) -> bool {
    let Some(all) = changed.iter().copied().reduce(Area::and) else { return false };
    (all.right - all.left) * 4 < text.right - text.left
        && (all.bottom - all.top) * 4 < text.bottom - text.top
}

/// Everything that moved up by the same number of rows as the largest part that moved,
/// and that number. Columns and headings stand apart from the rest of a text, and a
/// scroll bar or a clock doesn't move with it.
pub fn scrolled(
    before: &Picture,
    after: &Picture,
    known: Option<Area>,
    expected: Option<usize>,
) -> Option<(Area, usize)> {
    let mut areas = changed_areas(before, after);
    areas.sort_by_key(|area| std::cmp::Reverse(area.size()));
    let whole = match known {
        Some(known) => known,
        None => *areas.first().filter(|a| a.bottom - a.top >= 40 && a.right - a.left >= 40)?,
    };
    // Where only one spot changed, nothing moved if that fits. A lone short line that
    // moved is one spot too, but doesn't.
    let expected = if known.is_some() && is_one_spot(&areas, whole) { Some(0) } else { expected };
    let by = moved_up(before, after, whole, expected)?;
    let with = |area: &&Area| {
        // What only came into view, or went out of it at the top, moved with it too.
        let beside = area.bottom < whole.bottom + TILE;
        by > 0 && moves_by(before, after, **area, by).unwrap_or(beside)
    };
    Some((areas.iter().filter(with).fold(whole, |all, area| all.and(*area)), by))
}

/// Whether both may show the same part of the text. Two pages of lines that look alike pass
/// too, so this is only for pages a few steps apart. A remote desktop doesn't draw a page twice in
/// quite the same way.
fn is_same(before: &Picture, after: &Picture, area: Option<Area>) -> bool {
    !moved(before, after, area.unwrap_or(before.whole()))
        || scrolled(before, after, area, Some(0)).is_some_and(|(_, by)| by == 0)
}

/// How much ink each row has, in each of [`COLUMNS`] parts. A line down the whole area,
/// such as a border, isn't part of the text.
fn rows(picture: &Picture, area: Area) -> Vec<[u16; COLUMNS]> {
    let paper = background(&picture.crop(area).pixels);
    let part = (area.right - area.left).div_ceil(COLUMNS).max(1);
    let is_ink = |pixel: &u8| pixel.abs_diff(paper) >= CONTRAST;
    let mut long = vec![0; area.right - area.left];
    for y in area.top..area.bottom {
        for (count, pixel) in long.iter_mut().zip(&picture.row(y)[area.left..area.right]) {
            *count += usize::from(is_ink(pixel));
        }
    }
    let row = |y| {
        let mut ink = [0; COLUMNS];
        let pixels = &picture.row(y)[area.left..area.right];
        for (x, (pixel, long)) in pixels.iter().zip(&long).enumerate() {
            ink[x / part] += u16::from(is_ink(pixel) && long * 10 < (area.bottom - area.top) * 8);
        }
        ink
    };
    (area.top..area.bottom).map(row).collect()
}

fn ink(row: &[u16; COLUMNS]) -> usize {
    row.iter().map(|ink| usize::from(*ink)).sum()
}

/// How badly the rows fit if they moved up by `by`: 0 is exact. `None` if too little is
/// in common to tell.
fn misfit(before: &[[u16; COLUMNS]], after: &[[u16; COLUMNS]], by: usize) -> Option<f64> {
    let total: usize = before.iter().map(ink).sum();
    let (mut apart, mut common) = (0, 0);
    for (one, two) in before[by..].iter().zip(after) {
        common += ink(one) + ink(two);
        apart += one.iter().zip(two).map(|(a, b)| usize::from(a.abs_diff(*b))).sum::<usize>();
    }
    (common * 10 >= total && common > 0).then(|| apart as f64 / common as f64)
}

const FITS: f64 = 0.12;
/// More pixels than this differ only between pictures that aren't sharp.
const UNSHARP: f64 = 0.01;

/// `None` if too little is in common to tell.
fn moves_by(before: &Picture, after: &Picture, area: Area, by: usize) -> Option<bool> {
    let (before, after) = (rows(before, area), rows(after, area));
    if by >= before.len() {
        return Some(false);
    }
    misfit(&before, &after, by).map(|misfit| misfit < FITS)
}

/// How many pixels differ if the area moved up by `by`, out of 1.
fn difference(before: &Picture, after: &Picture, area: Area, by: usize) -> f64 {
    // The area is a little larger than the text, and what is around it stays.
    let edge = if area.bottom - area.top > by + 4 * TILE { TILE } else { 0 };
    let compared = area.top + edge..area.bottom - by - edge;
    let size = compared.len() * (area.right - area.left);
    let mut wrong = 0;
    for y in compared {
        let pairs = before.row(y + by)[area.left..area.right]
            .iter()
            .zip(&after.row(y)[area.left..area.right]);
        wrong += pairs.filter(|(one, two)| one.abs_diff(**two) >= CONTRAST).count();
    }
    wrong as f64 / size as f64
}

/// How many rows the area moved up, which may be none. If a repeating text fits equally
/// well in several ways, the one nearest to `expected`, and none without that.
fn moved_up(
    before: &Picture,
    after: &Picture,
    area: Area,
    expected: Option<usize>,
) -> Option<usize> {
    let (one, two) = (rows(before, area), rows(after, area));
    let mut fits: Vec<_> = (0..one.len())
        .filter_map(|by| Some((misfit(&one, &two, by)?, by)))
        .filter(|(misfit, _)| *misfit < FITS)
        .collect();
    fits.sort_by(|a, b| a.0.total_cmp(&b.0));
    fits.truncate(60);
    let exact: Vec<_> =
        fits.iter().map(|(_, by)| (difference(before, after, area, *by), *by)).collect();
    let best = exact.iter().map(|(wrong, _)| *wrong).min_by(f64::total_cmp)?;
    // In pictures that aren't sharp, lines that look alike fit nearly as well in a wrong place.
    let is_near = |by: usize| expected.is_some_and(|expected| by.abs_diff(expected) <= 2);
    let rivals = || exact.iter().filter(|(wrong, _)| *wrong <= best * 1.4).map(|(_, by)| *by);
    if best > UNSHARP && rivals().max()? - rivals().min()? > 2 {
        return rivals().find(|by| is_near(*by));
    }
    let equal = exact.iter().filter(|(wrong, _)| *wrong <= best * 1.05 + 1e-6).map(|(_, by)| *by);
    match expected {
        Some(expected) => equal.min_by_key(|by| by.abs_diff(expected)),
        // A guess here would skip lines later on.
        None if equal.clone().nth(1).is_some() => None,
        None => equal.min(),
    }
}

/// A row near the middle of the area from `first` on, so that a cut there goes through
/// no letter: in the middle of a wide gap, not between the strokes of an equals sign.
fn gap_after(picture: &Picture, area: Area, first: usize) -> usize {
    let rows = rows(picture, area);
    let inks: Vec<usize> = (first..area.bottom).map(|y| ink(&rows[y - area.top])).collect();
    let least = inks.iter().min().copied().unwrap_or(0);
    let mut gaps: Vec<(usize, usize)> = Vec::new();
    for (y, _) in inks.iter().enumerate().filter(|(_, ink)| **ink == least) {
        match gaps.last_mut() {
            Some(gap) if gap.1 == y => gap.1 = y + 1,
            _ => gaps.push((y, y + 1)),
        }
    }
    // An empty half of a page is one gap, and the others in it are no worse for that.
    let widest = gaps.iter().map(|(from, to)| to - from).max().unwrap_or(0).min(12);
    let center = |(from, to): (usize, usize)| first + usize::midpoint(from, to);
    let middle = usize::midpoint(first, area.bottom);
    let wide = gaps.into_iter().filter(|(from, to)| (to - from) * 2 >= widest).map(center);
    wide.min_by_key(|y| y.abs_diff(middle)).unwrap_or(first)
}

/// The row after the last ink, counted from the top of the area. 0 if it is blank.
fn end_of_ink(picture: &Picture, area: Area) -> usize {
    rows(picture, area).iter().rposition(|row| ink(row) > 0).map_or(0, |last| last + 1)
}

/// A window that can be looked at and scrolled. Time passes only in `wait`.
pub trait View {
    fn look(&mut self) -> Result<Picture, String>;
    /// Turns the mouse wheel down, or up if `steps` is negative.
    fn turn(&mut self, steps: i32) -> Result<(), String>;
    /// From now on, turns one step at a time, for a window that takes several as one.
    fn turn_step_by_step(&mut self);
    fn wait(&mut self, time: Duration);
    fn now(&self) -> Duration;
}

/// New rows of a text, and where they were in the first picture's rows and columns.
#[derive(Clone)]
pub struct Strip {
    pub picture: Picture,
    pub left: usize,
    pub down: usize,
}

/// How reading ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// It didn't scroll, so it was read whole.
    Still,
    Scrolled,
}

const LOOK: Duration = Duration::from_millis(8);
/// Longer than a remote screen should take to answer the wheel.
const PATIENCE: Duration = Duration::from_millis(1500);
/// The same before anything is known about the window.
const FIRST_PATIENCE: Duration = Duration::from_secs(3);
/// How long a window that did scroll may show nothing new, as when a remote desktop stalls.
const FROZEN: Duration = Duration::from_secs(10);
/// A longer answer than this was a stall, and says little about the next one.
const SLOWEST: Duration = Duration::from_secs(3);
/// A screen that never rests, as with a video, is read as it is.
const RESTLESS: Duration = Duration::from_secs(2);
/// About 2 million lines.
const PAGES: usize = 60_000;
const BLANK_PAGES: usize = 50;
/// How often one turn may be answered only after that was given up.
const LATE: usize = 3;
/// How often a turn must show nothing new after the text scrolled back and forth, before
/// that is its end.
const CONFIRMED: usize = 3;
/// How often a turn is tried again in small steps.
const AGAIN: usize = 8;
/// How often in a row an empty page may leave it to a guess how far the text moved, when
/// that shows nothing new. More than that is something that blinks.
const GUESSES: usize = 10;
/// The same, when each guess shows something new, as lone lines on long empty pages do.
const LEAPS: usize = 200;
/// How many views to remember, to know what is new.
const SHOWN: usize = 8;

/// How long a window may take to draw the rest of a page after a part of it.
const PARTS: Duration = Duration::from_secs(2);
/// A longer pause between two parts of a page means that any page may take so long.
const SLOW: Duration = Duration::from_millis(400);
/// The same once waiting for it was in vain a few times.
const PARTS_IN_VAIN: Duration = Duration::from_millis(200);
const IN_VAIN: usize = 3;
const NEVER: usize = 10;

/// When the text that was read before isn't found again.
pub const NO_PLACE: &str =
    "I can't tell where the text that was typed already ends in the other window";
pub const LOST: &str = "I lost my place in that window";
pub const NOT_ANSWERING: &str = "That window stopped answering.";
const UNCLEAR: &str = "I can't tell where the text in that window is.";
/// How long to wait before each search for the place that comes after one that led to
/// nothing new, in seconds. What was in the way, such as a message, may be gone then.
const SEARCH_AFTER: [u64; 6] = [0, 5, 15, 30, 60, 60];
/// How often in all.
const MOST_SEARCHES: usize = 100;
/// How far to go back to find it, in steps of the wheel. More each time.
const BACK: i32 = 40;

struct Reader<'a, V> {
    view: &'a mut V,
    /// How long the window usually takes to answer.
    answer: Duration,
    /// How long it is known to pause between the parts of one page.
    pause: Duration,
    /// Whether it was seen to draw a page in parts with a long pause between them.
    is_slow: bool,
    /// How many pixels differ between two pictures of the same lines, out of 1. More than
    /// none if a remote desktop doesn't draw them sharply.
    noise: Option<f64>,
    /// How often waiting for the rest of a page changed nothing.
    in_vain: usize,
}

/// Whether some lines stayed in their place while the text moved up, as when only a part of
/// the window was drawn again. `by` is how far it moved, or 0 if that isn't known.
fn is_torn(before: &Picture, after: &Picture, area: Area, by: usize) -> bool {
    /// Part of one line has.
    const ROWS: usize = 4;
    let paper = background(&after.crop(area).pixels);
    // In a row: how many rows with ink stayed, and whether an empty one is between them.
    let (mut stayed, mut parted, mut empty) = (0, false, false);
    for y in area.top..area.bottom {
        let row = &after.row(y)[area.left..area.right];
        if row.iter().all(|pixel| pixel.abs_diff(paper) < CONTRAST) {
            empty = true;
            continue;
        }
        let was = |y: usize| row == &before.row(y)[area.left..area.right];
        let moved = by > 0 && y + by < area.bottom && was(y + by);
        if was(y) && !moved {
            (stayed, parted) = (stayed + 1, parted || empty && stayed > 0);
        } else {
            (stayed, parted) = (0, false);
        }
        empty = false;
        // One new line may be the same as the one before by chance, but hardly two.
        let is_new = by > 0 && y + by >= area.bottom;
        if stayed >= ROWS && (parted || !is_new) {
            return true;
        }
    }
    stayed >= ROWS
}

impl<'a, V: View> Reader<'a, V> {
    fn new(view: &'a mut V, answer: u64) -> Self {
        let answer = Duration::from_millis(answer);
        Self { view, answer, pause: Duration::ZERO, is_slow: false, noise: None, in_vain: 0 }
    }

    /// How far the text moved up from one picture to the next, once all of the next one is
    /// drawn. If it can't be told, `wait` is whether waiting may help.
    fn joined(
        &mut self,
        now: &Picture,
        next: &mut Picture,
        area: Area,
        expected: usize,
        wait: bool,
    ) -> Result<Option<(Area, usize)>, String> {
        let asked = self.view.now();
        let limit = match self.in_vain {
            0..IN_VAIN => PARTS,
            // It never drew a page in parts, so lines are the same by chance.
            NEVER.. if self.pause.is_zero() => Duration::ZERO,
            _ => PARTS_IN_VAIN,
        };
        let mut changed = false;
        loop {
            let found = scrolled(now, next, Some(area), Some(expected));
            let is_whole = match found {
                // The first part of a new page may be too small to tell that the text moved.
                Some((_, 0)) => is_one_spot(&changed_areas(now, next), area),
                None if wait => false,
                Some((_, by)) => !is_torn(now, next, area, by),
                None => !is_torn(now, next, area, 0),
            };
            let waited = self.view.now() - asked;
            if is_whole && changed {
                self.is_slow |= waited >= SLOW;
                self.pause = if self.is_slow { PARTS } else { self.pause.max(waited * 3 / 2) };
            }
            if is_whole {
                if let Some((_, by)) = found.filter(|(_, by)| *by > 0) {
                    let new = difference(now, next, area, by);
                    self.noise = Some(self.noise.map_or(new, |noise| new.min(noise * 1.2 + 0.001)));
                }
                return Ok(found);
            }
            // The next look counts only if it shows something else.
            loop {
                if self.view.now() - asked > limit {
                    self.in_vain += 1;
                    return Ok(found);
                }
                self.view.wait(LOOK * 2);
                let look = self.view.look()?;
                if look != *next {
                    (*next, changed) = (look, true);
                    break;
                }
            }
        }
    }

    /// The window once it has answered and come to rest, or `None` if it didn't change.
    fn after(
        &mut self,
        before: &Picture,
        area: Area,
        patience: Duration,
    ) -> Result<Option<Picture>, String> {
        let asked = self.view.now();
        let mut now = loop {
            let now = self.view.look()?;
            if moved(before, &now, area) {
                break now;
            }
            if self.view.now() - asked > patience {
                return Ok(None);
            }
            self.view.wait(LOOK);
        };
        let answered = self.view.now();
        let answer = (answered - asked).min(SLOWEST);
        // Waiting too long costs little, and too short a wait takes a late page for none.
        self.answer = answer.max((self.answer + answer) / 2);
        // A slow screen also pauses for longer between the parts of one answer.
        let rest = (self.answer / 2).clamp(Duration::from_millis(40), Duration::from_millis(150));
        let mut changed = answered;
        loop {
            self.view.wait(LOOK);
            let next = self.view.look()?;
            let time = self.view.now();
            if moved(&now, &next, area) {
                // A clock or a turning wheel is no part of the page.
                if time - changed >= SLOW && !is_one_spot(&changed_areas(&now, &next), area) {
                    (self.is_slow, self.pause) = (true, PARTS);
                    // What came before may have been the last page becoming sharp.
                    self.answer = self.answer.max((time - asked).min(SLOWEST));
                }
                changed = time;
            }
            now = next;
            if time - changed >= rest.max(self.pause) || time - answered > RESTLESS + self.pause {
                return Ok(Some(now));
            }
        }
    }

    /// Whether the window still shows, or shows again, exactly this page. Lines that look alike
    /// differ in few pixels, so no more may differ than drawing them twice explains.
    fn shows(&self, page: &Picture, seen: &Picture, area: Area) -> bool {
        let most = UNSHARP.max(self.noise.unwrap_or(0.0) * 1.3);
        !moved(page, seen, area)
            || is_same(page, seen, Some(area)) && difference(page, seen, area, 0) <= most
    }

    /// How long to wait for something new before asking whether the text ends here.
    fn patience(&self) -> Duration {
        let most = PATIENCE.max(self.answer * 3);
        (self.answer * 6).clamp(Duration::from_millis(300), most)
    }

    /// Like `is_at_end`, where something in the text keeps changing by itself.
    fn scrolls_back(
        &mut self,
        now: &Picture,
        area: Area,
        turned: i32,
        step: usize,
    ) -> Result<bool, String> {
        self.view.turn(-1)?;
        let asked = self.view.now();
        while self.view.now() - asked <= FROZEN {
            self.view.wait(LOOK);
            let back = self.view.look()?;
            if scrolled(&back, now, Some(area), Some(step)).is_some_and(|(_, by)| by > 0) {
                let mut stays = self.stays_after(1, now, area)?;
                for _ in 0..CONFIRMED {
                    stays = stays && self.stays_after(turned, now, area)?;
                }
                return if stays { Ok(true) } else { self.go_back_to(now, area).map(|()| false) };
            }
        }
        Err(NOT_ANSWERING.into())
    }

    /// Turns down. `false` if that goes further than `now`, because then the window had only
    /// been slow, or a turn was lost.
    fn stays_after(&mut self, steps: i32, now: &Picture, area: Area) -> Result<bool, String> {
        self.view.turn(steps)?;
        let asked = self.view.now();
        // On its way back the text may look like some other part, so only the last looks count.
        // What keeps changing can hide in one of them that nothing moved.
        const LAST: usize = 5;
        let mut last = VecDeque::new();
        while self.view.now() - asked <= PATIENCE.max(self.answer * 3) {
            self.view.wait(LOOK);
            last.truncate(LAST - 1);
            let seen = self.view.look()?;
            let by = scrolled(now, &seen, Some(area), Some(0)).map(|(_, by)| by);
            // Something small that keeps changing differs too, but less than another page.
            let most = self.noise.unwrap_or(0.0).mul_add(1.3, 0.02);
            last.push_front(by.map(|by| by == 0 && difference(now, &seen, area, 0) <= most));
        }
        if last.iter().all(Option::is_none) {
            return Err(NOT_ANSWERING.into());
        }
        Ok(last.contains(&Some(true)))
    }

    /// The window once even a slow one has drawn all of it.
    fn whole_page(&mut self) -> Result<Picture, String> {
        for _ in 0..20 {
            self.view.wait(PARTS / 20);
            self.view.look()?;
        }
        self.view.look()
    }

    /// At the end, makes sure that the text wasn't larger than `area`: then what is above or
    /// below it scrolls too, and the last lines weren't read.
    fn at_end(&mut self, first: &Picture, area: Area) -> Result<End, String> {
        let last = self.view.look()?;
        let above = Area { bottom: area.top, ..first.whole() };
        let below = Area { top: area.bottom, ..first.whole() };
        // Large enough for a few lines, unlike a clock.
        let changed_outside = |from: &Picture, to: &Picture| -> Vec<Area> {
            let in_part = |part: Area| {
                let areas = changed_areas(&from.crop(part), &to.crop(part));
                let large = areas.into_iter().filter(|one| {
                    (one.right - one.left) * 4 >= area.right - area.left
                        && one.bottom - one.top >= 3 * TILE
                });
                let place = |one: Area| Area {
                    top: one.top + part.top,
                    bottom: one.bottom + part.top,
                    ..one
                };
                large.map(place).collect::<Vec<_>>()
            };
            [above, below].into_iter().filter(|part| part.size() > 0).flat_map(in_part).collect()
        };
        let parts = changed_outside(first, &last);
        if parts.is_empty() {
            return Ok(End::Scrolled);
        }
        // It may be a moving picture instead, which doesn't follow the wheel.
        let last = self.whole_page()?;
        self.view.turn(-1)?;
        let back = self.whole_page()?;
        self.view.turn(1)?;
        let again = self.whole_page()?;
        let by = scrolled(&back, &last, Some(area), None).map_or(0, |(_, by)| by);
        let follows = |part: &Area| {
            let is_still = !moved(&last, &again, *part);
            is_still && by > 0 && moves_by(&back, &last, *part, by) == Some(true)
        };
        if parts.iter().any(follows) {
            Err("More of that window scrolls than the part that I read, so some lines may be missing.".into())
        } else {
            Ok(End::Scrolled)
        }
    }

    /// Tells the end of the text from a window that stopped answering: at the end, it
    /// still scrolls back. A remote desktop can also lose a turn, so it is the end only if
    /// `turned`, the steps that showed nothing new, do so again.
    fn is_at_end(&mut self, now: &Picture, area: Area, turned: i32) -> Result<bool, String> {
        self.view.turn(-1)?;
        let patience = PATIENCE.max(self.answer * 3);
        let (mut back, mut steps) = (self.after(now, area, patience)?, 1);
        if back.is_none() {
            // This turn may be lost too.
            self.view.turn(-1)?;
            (back, steps) = (self.after(now, area, FROZEN)?, 2);
        }
        let Some(back) = back else { return Err(NOT_ANSWERING.into()) };
        self.view.turn(steps)?;
        let patience = PATIENCE.max(self.answer * 3);
        let mut again = self.after(&back, area, patience)?;
        if again.is_none() {
            self.view.turn(steps)?;
            again = self.after(&back, area, patience)?;
        }
        // A page that isn't drawn yet, or not sharply, may only look like another one.
        let mut stays = match again {
            Some(again) => {
                self.shows(now, &again, area) || {
                    let again = self.settle(PARTS)?;
                    self.shows(now, &again, area)
                }
            }
            None => false,
        };
        for _ in 0..CONFIRMED {
            if stays {
                self.view.turn(turned)?;
                let more = self.after(now, area, PATIENCE.max(self.answer * 3))?;
                stays = match more {
                    Some(more) => {
                        self.shows(now, &more, area) || {
                            let more = self.settle(PARTS)?;
                            self.shows(now, &more, area)
                        }
                    }
                    None => true,
                };
            }
        }
        if stays { Ok(true) } else { self.go_back_to(now, area).map(|()| false) }
    }

    /// Shows this page again after some turns were lost or came late. It is searched only
    /// nearby. Further away, only the text itself can tell the place.
    fn go_back_to(&mut self, now: &Picture, area: Area) -> Result<(), String> {
        const NEAR: i32 = 3;
        let quiet = PARTS.max(self.answer * 2);
        self.settle(quiet)?;
        self.view.turn(-NEAR)?;
        for _ in 0..=NEAR * 2 {
            let seen = self.settle(quiet)?;
            if self.shows(now, &seen, area) {
                return Ok(());
            }
            self.view.turn(1)?;
        }
        Err(NOT_ANSWERING.into())
    }

    /// Waits until nothing has changed for so long.
    fn settle(&mut self, quiet: Duration) -> Result<Picture, String> {
        let started = self.view.now();
        let (mut last, mut since) = (self.view.look()?, started);
        while self.view.now() - since < quiet && self.view.now() - started < quiet * 5 {
            self.view.wait(LOOK * 4);
            let next = self.view.look()?;
            if moved(&last, &next, last.whole()) {
                (last, since) = (next, self.view.now());
            }
        }
        self.view.look()
    }

    /// Turns one step, to learn where the text is and how far a step goes. The result is the
    /// page before and after it, and whether that is the last page, so that the one before
    /// comes from going back. `None` if the window doesn't scroll.
    fn first_turn(&mut self, now: Picture) -> Result<Option<(Picture, Picture, bool)>, String> {
        let whole = now.whole();
        let mut patience = FIRST_PATIENCE;
        for _ in 0..3 {
            let asked = self.view.now();
            self.view.turn(1)?;
            if let Some(next) = self.after(&now, whole, patience)? {
                return Ok(Some((now, next, false)));
            }
            // The turn was lost, or the answer takes longer. More turns tell.
            self.view.turn(1)?;
            if self.after(&now, whole, patience)?.is_none() {
                self.view.turn(1)?;
                if self.after(&now, whole, FROZEN)?.is_none() {
                    break;
                }
            }
            // Which of them it was isn't known, so begin again from the same page.
            let late = (self.view.now() - asked).max(PARTS);
            patience = late * 2;
            let mut seen = self.settle(late)?;
            for _ in 0..4 {
                if is_same(&now, &seen, None) {
                    break;
                }
                self.view.turn(-1)?;
                self.after(&seen, whole, patience)?;
                seen = self.settle(late)?;
            }
            if !is_same(&now, &seen, None) {
                return Err(NOT_ANSWERING.into());
            }
        }
        // Either it doesn't scroll, or this is the last page and only going back does.
        self.view.turn(-1)?;
        if self.after(&now, whole, patience)?.is_none() {
            return Ok(None);
        }
        let above = self.settle(PARTS)?;
        self.view.turn(1)?;
        self.after(&above, whole, FROZEN)?;
        let again = self.settle(PARTS)?;
        let goes_back = scrolled(&above, &again, None, None).is_some_and(|(_, by)| by > 0);
        if goes_back && is_same(&now, &again, None) {
            return Ok(Some((above, again, true)));
        }
        Err(NOT_ANSWERING.into())
    }
}

/// Going to the beginning takes no longer than this.
const CLIMB: Duration = Duration::from_secs(3600);
/// How often in a row nothing may move there. Empty pages look alike too.
const AT_TOP: usize = 3;

/// Scrolls up until nothing moves any more. `false` if the window doesn't scroll at all.
pub fn to_beginning(view: &mut impl View) -> Result<bool, String> {
    let mut now = view.look()?;
    let mut reader = Reader::new(view, 100);
    let whole = now.whole();
    // Something that keeps turning by itself is small.
    let small = (now.pixels.len() / 200).min(2_000);
    let started = reader.view.now();
    let (mut steps, mut still, mut scrolls) = (40, 0, false);
    while still < AT_TOP {
        if reader.view.now() - started > CLIMB {
            return Err("I couldn't get to the beginning of that text.".into());
        }
        reader.view.turn(-steps)?;
        let next = reader.after(&now, whole, PATIENCE)?;
        if next.as_ref().is_some_and(|next| changed(&now, next, whole) > small) {
            (still, scrolls) = (0, true);
            steps = (steps * 2).min(200);
        } else {
            still += 1;
        }
        now = next.unwrap_or(now);
    }
    // At the beginning it still scrolls down. A window that stopped answering doesn't.
    reader.view.turn(1)?;
    let below =
        reader.after(&now, whole, if scrolls { FROZEN } else { FIRST_PATIENCE })?.filter(|below| {
            changed(&now, below, whole) > small
                || scrolled(&now, below, None, None).is_some_and(|(_, by)| by > 0)
        });
    let Some(below) = below else {
        return if scrolls { Err(NOT_ANSWERING.into()) } else { Ok(false) };
    };
    reader.view.turn(-1)?;
    reader.after(&below, whole, PATIENCE)?;
    Ok(true)
}

/// Whether going back a little and reading on from there may help.
pub fn may_go_on(why: &str) -> bool {
    [LOST, NOT_ANSWERING].iter().any(|one| why.contains(one))
}

/// What to say when the window ended the reading, and what was seen before that couldn't
/// be typed either. Looking for the place helps only if it was lost, not after a stop.
pub fn ended(window: String, typing: Option<String>) -> String {
    match typing {
        Some(typing) if may_go_on(&window) || !typing.contains(NO_PLACE) => {
            format!("{window} {typing}")
        }
        _ => window,
    }
}

/// Reads with `go`, and when that lost its place or the window froze, goes back a little and
/// reads on. `go` is told whether to look for the place where it was, and `length` how much
/// was read so far.
pub fn read_on<V: View>(
    view: &mut V,
    mut go: impl FnMut(&mut V, bool) -> Result<End, String>,
    mut length: impl FnMut() -> Result<usize, String>,
) -> Result<End, String> {
    let mut before = length()?;
    let mut end = go(view, false);
    let mut in_vain = 0;
    for _ in 0..MOST_SEARCHES {
        let Err(why) = &end else { break };
        let now = length()?;
        if !may_go_on(why) || now == 0 {
            break;
        }
        in_vain = if now > before { 0 } else { in_vain + 1 };
        before = now;
        let Some(pause) = SEARCH_AFTER.get(in_vain) else { break };
        let since = view.now();
        while view.now() - since < Duration::from_secs(*pause) {
            view.wait(Duration::from_millis(100));
            view.look()?; // It may be stopped.
        }
        let from = view.look()?;
        view.turn(-(BACK << in_vain.min(2)))?;
        Reader::new(view, 100).after(&from, from.whole(), FIRST_PATIENCE)?;
        end = match go(view, true) {
            // It is still lost. Any other trouble ends it.
            Err(other) if other.contains(NO_PLACE) || other.contains(UNCLEAR) => Err(why.clone()),
            other => other,
        };
    }
    end
}

/// Scrolls from what is in view to the end, and hands over every row once. `scrolls` is
/// whether the window did so before.
pub fn read(
    view: &mut impl View,
    scrolls: bool,
    mut take: impl FnMut(Strip) -> Result<(), String>,
) -> Result<End, String> {
    let now = view.look()?;
    let mut reader = Reader::new(view, 50);
    // What the first turn shows is right only if the whole page is drawn.
    reader.pause = PARTS;
    let Some((mut now, mut next, is_last)) = reader.first_turn(now.clone())? else {
        if scrolls {
            return Err(NOT_ANSWERING.into());
        }
        // This also has what doesn't belong to the text, such as menus.
        take(Strip { picture: now, left: 0, down: 0 })?;
        return Ok(End::Still);
    };
    let beginning = now.clone();
    if !reader.is_slow {
        reader.pause = Duration::ZERO;
    }
    let found = |next: &Picture| scrolled(&now, next, None, None).filter(|(_, by)| *by > 0);
    let mut first_turn = found(&next);
    for _ in 0..2 {
        if first_turn.is_none() {
            // The page may not be drawn yet, or not sharply.
            next = reader.whole_page()?;
            first_turn = found(&next);
            // So what was taken for the answer to the turn was something else.
            reader.answer = SLOWEST;
        }
    }
    let (mut area, mut by) = first_turn.ok_or(UNCLEAR)?;
    let mut step = by;
    // `first` is the first row in view that is still to be read, and `down` how far the
    // view is below the first one.
    let (mut first, mut down) = (if is_last { area.top + by } else { 0 }, 0);
    let strip = |now: &Picture, area: Area, first: usize, to: usize, down: usize| {
        let rows = Area { top: first.max(area.top), bottom: to, ..area };
        Strip { picture: now.crop(rows), left: area.left, down: down + rows.top }
    };
    let (mut guesses, mut leaps) = (0, 0);
    // What the last guesses that didn't show an empty page led to.
    let mut shown: VecDeque<Picture> = VecDeque::new();
    for _ in 0..PAGES {
        let cut = if end_of_ink(&now, area) == 0 {
            area.top + by // So that all of the next view is new.
        } else {
            gap_after(&now, area, (area.top + by).max(first))
        };
        if cut > first.max(area.top) {
            take(strip(&now, area, first, cut, down))?;
        }
        (first, down) = (cut - by, down + by);
        now = next;

        let steps = ((area.bottom - area.top) * 3 / 4 / step).clamp(1, 40) as i32;
        let mut turned = steps;
        let mut blank = 0;
        let mut late = 0;
        let mut again = 0;
        reader.view.turn(turned)?;
        let mut asked = reader.view.now();
        (next, by) = loop {
            let expected = turned as usize * step;
            let patience = reader.patience();
            let Some(mut next) = reader.after(&now, area, patience)? else {
                let is_blank = end_of_ink(&now, area) == 0;
                if is_blank && blank < BLANK_PAGES {
                    // Nothing to see here moves. There may be more below.
                    blank += 1;
                    down += expected;
                    reader.view.turn(turned)?;
                    asked = reader.view.now();
                    continue;
                }
                if is_blank || reader.is_at_end(&now, area, turned)? {
                    if area.bottom > first.max(area.top) {
                        take(strip(&now, area, first, area.bottom, down))?;
                    }
                    return reader.at_end(&beginning, area);
                }
                late += 1;
                if late > LATE {
                    return Err(NOT_ANSWERING.into());
                }
                // Some turns were late or lost, and the view is back.
                reader.view.turn(turned)?;
                asked = reader.view.now();
                continue;
            };
            let most = area.bottom - area.top - 1;
            let mut guessed = end_of_ink(&now, area) == 0;
            let mut found = if guessed {
                Some((area, expected.min(most)))
            } else {
                reader.joined(&now, &mut next, area, expected, turned == 1)?
            };
            while found.is_none() && turned > 1 {
                if end_of_ink(&next, area) == 0 {
                    guessed = true;
                    found = Some((area, expected.max(end_of_ink(&now, area)).min(most)));
                    break;
                }
                // It went too far to join up, so go part of the way back.
                let back = turned / 2;
                reader.view.turn(-back)?;
                turned -= back;
                if let Some(nearer) = reader.after(&next, area, PATIENCE)? {
                    next = nearer;
                }
                let expected = turned as usize * step;
                found = reader.joined(&now, &mut next, area, expected, turned == 1)?;
            }
            let (wider, by) = found
                .ok_or_else(|| format!("{LOST}: two pages next to each other didn't match."))?;
            if by > 0 {
                if guessed {
                    (guesses, leaps) = (guesses + 1, leaps + 1);
                    if end_of_ink(&next, area) > 0 {
                        if shown.iter().all(|shown| moved(shown, &next, area)) {
                            guesses = 0;
                        }
                        shown.truncate(SHOWN - 1);
                        shown.push_front(next.clone());
                    }
                } else {
                    (guesses, leaps) = (0, 0);
                    shown.clear();
                }
                if guesses > GUESSES || leaps > LEAPS {
                    return Err(format!("{LOST}: too many pages in a row were empty."));
                }
                area = wider;
                // Only a whole turn that didn't meet the end tells how far a step goes.
                if turned > 2 && by <= step {
                    reader.view.turn_step_by_step();
                } else if by > expected {
                    step = by.div_ceil(turned as usize);
                }
                break (next, by);
            }
            // Something else changed, such as a clock. The newer picture isn't kept, because it
            // may also be a new page of which only a few short lines are drawn yet.
            if turned != steps {
                // Going part of the way back went all of it, because the end of the text had
                // cut the turn short. So go on in the smallest steps.
                again += 1;
                if again > AGAIN {
                    return Err(format!("{LOST}: scrolling a little showed nothing new."));
                }
                turned = 1;
                reader.view.turn(turned)?;
                asked = reader.view.now();
                continue;
            }
            if reader.view.now() - asked > PATIENCE.max(reader.answer * 3) {
                if !reader.scrolls_back(&now, area, turned, step)? {
                    late += 1;
                    if late > LATE {
                        return Err(NOT_ANSWERING.into());
                    }
                    reader.view.turn(turned)?;
                    asked = reader.view.now();
                    continue;
                }
                if area.bottom > first.max(area.top) {
                    take(strip(&now, area, first, area.bottom, down))?;
                }
                return reader.at_end(&beginning, area);
            }
        };
    }
    Err("That text is too long for me to read from the screen.".into())
}

/// A recognised word, with its place in pixels from the start of the text.
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    /// How wide a space is there, if its font is known.
    pub space: Option<f32>,
}

fn middle(word: &Word) -> f32 {
    f32::midpoint(word.top, word.bottom)
}

/// The value that `share` of them are below.
fn quantile(mut values: Vec<f32>, share: f32) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values.get((values.len() as f32 * share) as usize).copied()
}

/// Measured from the first page and kept, so that all pages are laid out alike.
struct Layout {
    margin: f32,
    letter: f32,
    pitch: f32,
}

/// Turns words into lines, with the spaces and empty lines that recognition drops.
#[derive(Default)]
pub struct Writer {
    layout: Option<Layout>,
    /// How wide a space was last known to be.
    space: Option<f32>,
    /// The middle of the last line.
    last: Option<f32>,
}

impl Writer {
    pub fn write(&mut self, mut words: Vec<Word>) -> String {
        words.retain(|word| !word.text.is_empty());
        words.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        let height = quantile(words.iter().map(|w| w.bottom - w.top).collect(), 0.5).unwrap_or(1.0);
        // Quotation marks and dots are above or below the middle of their line, so whole
        // words make the lines, and these are put in them.
        let is_whole = |word: &Word| word.bottom - word.top >= height * 0.6;
        let (whole, small): (Vec<_>, Vec<_>) = words.into_iter().partition(is_whole);
        let mut lines: Vec<Vec<Word>> = Vec::new();
        let count = whole.len();
        for (number, word) in whole.into_iter().chain(small).enumerate() {
            let away = |line: &Vec<Word>| (middle(&word) - middle(&line[0])).abs();
            let line = if number < count {
                lines.last_mut().filter(|line| away(line) < height * 0.6)
            } else {
                let nearest = lines.iter_mut().min_by(|a, b| away(a).total_cmp(&away(b)));
                nearest.filter(|line| away(line) < height * 0.75)
            };
            match line {
                Some(line) => line.push(word),
                None => lines.push(vec![word]),
            }
        }
        lines.sort_by(|a, b| middle(&a[0]).total_cmp(&middle(&b[0])));
        let place = |line: &Vec<Word>| {
            let whole = line.iter().filter(|word| is_whole(word)).map(middle).collect();
            quantile(whole, 0.5).or_else(|| line.first().map(middle)).unwrap_or_default()
        };
        let places: Vec<_> = lines.iter().map(place).collect();
        let layout = self.layout.take().or_else(|| {
            let words = || lines.iter().flatten();
            let letters = words()
                .filter(|word| word.text.chars().count() >= 4)
                // The space around a letter is missing from the word's ends.
                .map(|word| (word.right - word.left) / (word.text.chars().count() as f32 - 0.2));
            Some(Layout {
                margin: words().map(|word| word.left).min_by(f32::total_cmp)?,
                letter: quantile(letters.collect(), 0.5).unwrap_or(height * 0.6).max(1.0),
                // Most lines are one apart. A few with empty ones between don't matter.
                pitch: quantile(places.windows(2).map(|two| two[1] - two[0]).collect(), 0.3)
                    .unwrap_or(height * 1.5)
                    .max(1.0),
            })
        });
        self.space = lines.iter().flatten().find_map(|word| word.space).or(self.space);
        let mut out = String::new();
        if let Some(layout) = &layout {
            for (line, place) in lines.iter_mut().zip(places) {
                let down = self.last.map_or(0.0, |last| ((place - last) / layout.pitch).max(1.0));
                self.last = Some(place);
                out.push_str(&"\r\n".repeat((down.round() as usize).min(50)));
                line.sort_by(|a, b| a.left.total_cmp(&b.left));
                let mut end = layout.margin;
                for (index, word) in line.iter().enumerate() {
                    let wide = word.left - end;
                    let gap = wide / layout.letter;
                    let known = |word: &Word| word.space;
                    let spaces = match index {
                        // Letters begin a little to the right of their place.
                        0 => (wide / self.space.unwrap_or(layout.letter)
                            - if word.space.is_some() { 0.0 } else { 0.25 })
                        .round()
                        .max(0.0),
                        _ => match (known(&line[index - 1]), known(word)) {
                            (Some(space), Some(_)) => (wide / space - 0.25).round().max(0.0),
                            (Some(space), None) | (None, Some(space)) if wide < space * 0.45 => 0.0,
                            (None, None) if gap < 0.25 => 0.0,
                            _ if gap < 2.0 => 1.0,
                            _ => gap.round(),
                        },
                    };
                    out.push_str(&" ".repeat((spaces as usize).min(200)));
                    out.push_str(&word.text);
                    end = word.right;
                }
            }
        }
        self.layout = layout;
        out
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::follow::{Follower, Goal};

    const PITCH: usize = 16;

    fn text(seed: u64, lines: usize) -> Vec<Vec<bool>> {
        let mut state = seed | 1;
        let mut next = move || {
            state =
                state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
            state >> 40
        };
        (0..lines)
            .map(|_| {
                let length = next() % 40;
                (0..length).map(|_| next() % 5 != 0).collect()
            })
            .collect()
    }

    fn lost(end: &Result<End, String>) -> bool {
        end.as_ref().is_err_and(|why| why.contains(LOST))
    }

    /// A window onto a tall picture, 12 rows to a step, that answers late.
    struct Fake {
        page: Picture,
        seen: usize,
        at: usize,
        /// What turns have asked for, and when it shows.
        coming: Vec<(Duration, i32)>,
        delay: Duration,
        time: Duration,
        turns: usize,
        frozen_after: usize,
        /// Turns that never arrive.
        loses: Vec<usize>,
        /// Whether it takes several steps at once as one, unless they come one by one.
        lazy: bool,
        step_by_step: bool,
        /// Where in view something turns by itself.
        spinner: Option<usize>,
        /// Something that comes and goes, by its width, in so many places.
        blinking: Option<(usize, usize)>,
        /// Whether a moving picture is below the text.
        film: bool,
        /// Rows with an image that shows only this long after they came into view.
        image: Option<(std::ops::Range<usize>, Duration)>,
        image_since: Option<Duration>,
        /// Rows from this one in view are drawn so much later than the others.
        torn: Option<(usize, Duration)>,
        was: Option<(usize, Duration)>,
        before_that: usize,
        /// How much letters differ each time they are drawn, and when they become exact.
        lossy: Option<(i32, Duration)>,
        drawn: u32,
        /// Shows nothing new from one time until another, and whether it then still does
        /// what turns asked for meanwhile.
        stall: Option<(std::ops::Range<Duration>, bool)>,
        /// The last picture before that.
        still: Option<Picture>,
        /// When a message covers a part of the window.
        message: Option<std::ops::Range<Duration>>,
    }

    impl Fake {
        fn new(page: Picture) -> Self {
            let delay = Duration::from_millis(30);
            let time = Duration::ZERO;
            Self {
                page,
                seen: 276,
                at: 0,
                coming: vec![],
                delay,
                time,
                turns: 0,
                frozen_after: usize::MAX,
                loses: vec![],
                lazy: false,
                step_by_step: false,
                spinner: None,
                blinking: None,
                film: false,
                image: None,
                image_since: None,
                torn: None,
                was: None,
                before_that: 0,
                lossy: None,
                drawn: 0,
                stall: None,
                still: None,
                message: None,
            }
        }
        fn of(lines: &[Vec<bool>]) -> Self {
            let (width, height) = (400, lines.len() * PITCH);
            let mut pixels = vec![250; width * height];
            for (index, pixel) in pixels.iter_mut().enumerate() {
                let (x, y) = (index % width, index / width);
                let letter = lines[y / PITCH].get(x / 8) == Some(&true);
                if letter && y % PITCH < 10 && !(x * 7 + y * 3 + x / 8 * y).is_multiple_of(3) {
                    *pixel = 20;
                }
            }
            Self::new(Picture { width, height, pixels })
        }
    }

    impl Fake {
        fn draw(&mut self) -> Picture {
            let last = (self.page.height - self.seen) as i32;
            let time = self.time;
            for (_, steps) in self.coming.extract_if(.., |(due, _)| *due <= time) {
                self.at = (self.at as i32 + steps * 12).clamp(0, last) as usize;
            }
            // A title above and a clock below, which don't scroll.
            let width = self.page.width;
            let mut pixels = vec![250; width * 24];
            pixels[width * 6..width * 9].fill(20);
            pixels.extend(&self.page.pixels[self.at * width..][..self.seen * width]);
            if self.was.is_none_or(|(at, _)| at != self.at) {
                // Two halves of one turn are one change.
                if self.was.is_none_or(|(_, since)| self.time - since > Duration::from_millis(35)) {
                    self.before_that = self.was.map_or(self.at, |(at, _)| at);
                }
                self.was = Some((self.at, self.time));
                self.drawn += 1;
            }
            if let (Some((from, late)), Some((_, since))) = (self.torn, self.was)
                && self.time - since < late
            {
                let old = &self.page.pixels[(self.before_that + from) * width..];
                pixels[(24 + from) * width..].copy_from_slice(&old[..(self.seen - from) * width]);
            }
            if let (Some((most, until)), Some((_, since))) = (self.lossy, self.was)
                && self.time - since < until
            {
                let rows = 24..24 + self.seen;
                let height = pixels.len() / width;
                let exact = pixels.clone();
                for y in rows {
                    for x in 0..width {
                        // As compression does, only near letters.
                        let near = (y.saturating_sub(3)..(y + 4).min(height)).any(|y| {
                            exact[y * width + x.saturating_sub(3)..y * width + (x + 4).min(width)]
                                .iter()
                                .any(|pixel| *pixel < 100)
                        });
                        if near {
                            let mut hash = (x as u32).wrapping_mul(0x9E37_79B1)
                                ^ (y as u32).wrapping_mul(0x85EB_CA77)
                                ^ self.drawn.wrapping_mul(0xC2B2_AE3D);
                            hash = (hash ^ (hash >> 15)).wrapping_mul(0x2C1B_3C6D);
                            hash ^= hash >> 13;
                            let change = (hash % (2 * most as u32 + 1)) as i32 - most;
                            let pixel = &mut pixels[y * width + x];
                            *pixel = (i32::from(*pixel) + change).clamp(0, 255) as u8;
                        }
                    }
                }
            }
            if let Some((rows, late)) = self.image.clone() {
                if rows.start < self.at + self.seen && rows.end > self.at {
                    self.image_since.get_or_insert(self.time);
                }
                let shows = self.image_since.is_some_and(|since| self.time - since >= late);
                for y in rows.start.max(self.at)..rows.end.min(self.at + self.seen) {
                    for x in 8..200 {
                        let ink = shows && (x * 31 + y * 17 + x * y / 7) % 5 < 3;
                        pixels[(24 + y - self.at) * width + x] = if ink { 20 } else { 250 };
                    }
                }
            }
            let mut clock = vec![250; width * 40];
            clock[width * 36 + self.time.as_secs() as usize % 50..][..20].fill(20);
            pixels.extend(clock);
            if self.film {
                let frame = self.time.as_millis() as usize / 40;
                pixels.extend((0..width * 60).map(|i| {
                    if (i / 5 * frame + i / width / 5 * (frame / 3 + 7)).is_multiple_of(7) {
                        20
                    } else {
                        250
                    }
                }));
            }
            if let Some(top) = self.spinner {
                let turn = self.time.as_millis() as usize / 8;
                for i in 0..400 {
                    let dark = (i + turn * 7).is_multiple_of(3);
                    pixels[(top + i / 20) * width + 340 + i % 20] = if dark { 20 } else { 250 };
                }
            }
            let turn = self.time.as_millis() as usize / 530;
            if let Some((wide, places)) = self.blinking.filter(|_| turn.is_multiple_of(2)) {
                let left = 8 + turn / 2 % places * 40;
                (0..16).for_each(|y| pixels[(174 + y) * width + left..][..wide].fill(20));
            }
            if self.message.as_ref().is_some_and(|times| times.contains(&self.time)) {
                (90..200).for_each(|y| {
                    for x in 40..360 {
                        pixels[y * width + x] = if (x / 9 + y / 7) % 3 == 0 { 20 } else { 230 };
                    }
                });
            }
            Picture { width, height: pixels.len() / width, pixels }
        }
    }

    impl View for Fake {
        fn look(&mut self) -> Result<Picture, String> {
            if let (Some((times, _)), Some(still)) = (&self.stall, &self.still)
                && times.contains(&self.time)
            {
                return Ok(still.clone());
            }
            let picture = self.draw();
            self.still = Some(picture.clone());
            Ok(picture)
        }
        fn turn(&mut self, steps: i32) -> Result<(), String> {
            let steps = if self.lazy && !self.step_by_step { steps.signum() } else { steps };
            self.turns += 1;
            let is_lost =
                |(times, _): &(std::ops::Range<Duration>, bool)| times.contains(&self.time);
            let is_lost = self.stall.as_ref().is_some_and(|stall| !stall.1 && is_lost(stall));
            if self.turns <= self.frozen_after && !self.loses.contains(&self.turns) && !is_lost {
                // It arrives in two parts, as smooth scrolling does.
                let half = steps / 2;
                self.coming.push((self.time + self.delay, half));
                self.coming
                    .push((self.time + self.delay + Duration::from_millis(25), steps - half));
            }
            Ok(())
        }
        fn turn_step_by_step(&mut self) {
            self.step_by_step = true;
        }
        fn wait(&mut self, time: Duration) {
            self.time += time;
        }
        fn now(&self) -> Duration {
            self.time
        }
    }

    /// Reads the fake window and puts the strips back together.
    fn read_all(fake: &mut Fake) -> (Result<End, String>, Picture) {
        let mut all = Picture { pixels: vec![250; fake.page.pixels.len()], ..fake.page };
        let mut next = 0;
        let end = read(fake, false, |strip| {
            let down = strip.down - 24;
            assert!(down >= next, "rows {down}.. again, after {next}");
            next = down + strip.picture.height;
            for y in 0..strip.picture.height.min(all.height - down) {
                let start = (down + y) * all.width + strip.left;
                all.pixels[start..][..strip.picture.width].copy_from_slice(strip.picture.row(y));
            }
            Ok(())
        });
        (end, all)
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn every_row_is_read_once(seed: u64, lines in 25usize..90) {
            let mut lines = text(seed, lines);
            lines[0] = vec![true; 12]; // Something must be seen to move.
            lines[20] = vec![true; 12];
            let mut fake = Fake::of(&lines);
            let (end, all) = read_all(&mut fake);
            prop_assert_eq!(end, Ok(End::Scrolled));
            prop_assert!(all == fake.page);
        }
    }

    /// Lines that differ only in their number, as in a log.
    fn numbered(lines: usize) -> Vec<Vec<bool>> {
        let line = |number: usize| {
            (0..40).map(|x| if x < 8 { number >> x & 1 == 1 } else { x % 5 != 0 }).collect()
        };
        (1..=lines).map(line).collect()
    }

    #[test]
    fn lines_that_look_alike_are_all_read() {
        for lines in 40..64 {
            let mut fake = Fake::of(&numbered(lines));
            let (end, all) = read_all(&mut fake);
            assert_eq!(end, Ok(End::Scrolled));
            assert!(all == fake.page, "{lines}");
        }
    }

    #[test]
    fn columns_headings_and_wide_lines_are_read() {
        let mut lines = vec![vec![false; 50]; 80];
        lines[0] = vec![true; 6];
        for (index, line) in lines.iter_mut().enumerate().skip(9) {
            (0..5).for_each(|x| line[x] = index >> x & 1 == 1 || x == 0);
            (24..30).for_each(|x| line[x] = index % (x - 20) == 0 || x == 25);
            (30..46).for_each(|x| line[x] = index > 40 && x % 6 != 0);
        }
        let mut fake = Fake::of(&lines);
        let (end, all) = read_all(&mut fake);
        assert_eq!(end, Ok(End::Scrolled));
        assert!(all == fake.page);
    }

    #[test]
    fn a_border_down_the_side_cuts_no_letters() {
        let mut fake = Fake::of(&text(9, 80));
        let (width, rows) = (fake.page.width, fake.page.height);
        (0..rows).for_each(|y| fake.page.pixels[y * width + 370] = 20);
        let end = read(&mut fake, false, |strip| {
            // A cut is above an empty row, which begins the next strip.
            let first = strip.picture.row(0);
            assert!(strip.down == 24 || first[..360.min(first.len())].iter().all(|p| *p > 200));
            Ok(())
        });
        assert_eq!(end, Ok(End::Scrolled));
    }

    #[test]
    fn a_window_that_freezes_is_not_at_its_end() {
        let mut fake = Fake::of(&text(9, 80));
        fake.frozen_after = 2;
        assert_eq!(read_all(&mut fake).0, Err("That window stopped answering.".into()));
    }

    #[test]
    fn something_that_keeps_moving_is_not_waited_for() {
        let mut fake = Fake::of(&text(9, 80));
        fake.spinner = Some(120);
        assert_eq!(read_all(&mut fake).0, Ok(End::Scrolled));
        assert_eq!(fake.at, fake.page.height - fake.seen);
        assert!(fake.time < Duration::from_secs(60), "{:?}", fake.time);
        let mut fake = Fake::of(&text(9, 80));
        fake.spinner = Some(120);
        fake.frozen_after = 2;
        assert_eq!(read_all(&mut fake).0, Err("That window stopped answering.".into()));
    }

    /// Reads the letters of a strip as recognition would. A line that is cut in two gives
    /// other letters.
    fn letters(strip: &Picture) -> String {
        let is_ink = |y: usize, x: usize| strip.row(y).get(x).is_some_and(|pixel| *pixel < 100);
        let has_ink = |y: &usize| (0..strip.width).any(|x| is_ink(*y, x));
        let mut lines: Vec<(usize, usize)> = Vec::new();
        for y in (0..strip.height).filter(has_ink) {
            match lines.last_mut() {
                Some((_, last)) if y - *last < 5 => *last = y,
                _ => lines.push((y, y)),
            }
        }
        let line = |&(from, to): &(usize, usize)| {
            let dark =
                |cell: usize| (from..=to).any(|y| (cell * 8..cell * 8 + 8).any(|x| is_ink(y, x)));
            let letter = |four: usize| {
                let bits = (0..4).map(|i| usize::from(dark(four * 4 + i)) << i).sum::<usize>();
                char::from(b"abcdefghkmnpstuv"[bits])
            };
            (0..12).map(letter).collect::<String>() + "\r\n"
        };
        lines.iter().map(line).collect()
    }

    /// Reads the fake window as typing does, and returns what was typed.
    fn typed(fake: &mut Fake) -> (Result<End, String>, String) {
        let typed = std::cell::RefCell::new(String::new());
        let go = |view: &mut Fake, again: bool| {
            let known = typed.borrow().clone();
            let mut follower = again.then(|| Follower::new(&known, Goal::GoOn, 400));
            let add = |follower: &Follower, rest: String| {
                if rest.is_empty() || follower.reached_end() {
                    typed.borrow_mut().push_str(&rest);
                    return Ok(());
                }
                Err(NO_PLACE.to_string())
            };
            let end = read(view, again, |strip| {
                let text = letters(&strip.picture);
                let Some(follower) = &mut follower else {
                    typed.borrow_mut().push_str(&text);
                    return Ok(());
                };
                let rest = follower.add(&text).map_err(|_| NO_PLACE)?;
                add(follower, rest)
            });
            if let Some(follower) = &mut follower {
                let rest = follower.finish().map_err(|_| NO_PLACE)?;
                add(follower, rest)?;
                if !follower.reached_end() {
                    return Err(NO_PLACE.into());
                }
            }
            end
        };
        let end = read_on(fake, go, || Ok(typed.borrow().len()));
        (end, typed.into_inner())
    }

    /// Every line is there once.
    fn assert_whole(fake: &mut Fake, about: &str) {
        let (end, typed) = typed(fake);
        assert_eq!(end, Ok(End::Scrolled), "{about}");
        let whole = letters(&fake.page);
        let first = typed.lines().zip(whole.lines()).position(|(one, two)| one != two);
        let counts = (typed.lines().count(), whole.lines().count());
        assert!(typed.lines().eq(whole.lines()), "{about}: {counts:?}, from {first:?}");
    }

    #[test]
    fn typing_goes_on_after_the_window_froze() {
        for from in [2, 4, 5] {
            for long in [1, 4, 50, 200] {
                for keeps_turns in [false, true] {
                    let mut fake = Fake::of(&text(9, 120));
                    let times = Duration::from_secs(from)..Duration::from_secs(from + long);
                    fake.stall = Some((times, keeps_turns));
                    assert_whole(&mut fake, &format!("{from} {long} {keeps_turns}"));
                }
            }
        }
    }

    #[test]
    fn a_turn_that_is_lost_is_not_the_end() {
        for (kind, lines) in [text(9, 80), numbered(80)].iter().enumerate() {
            for lost in 1..=12 {
                let mut fake = Fake::of(lines);
                fake.loses = vec![lost];
                assert_whole(&mut fake, &format!("{kind} {lost}"));
            }
        }
    }

    #[test]
    fn a_short_stall_that_loses_turns_is_not_the_end() {
        for lines in [text(9, 80), numbered(80)] {
            for from in (0..6000).step_by(1500) {
                for long in [700, 3500] {
                    let mut fake = Fake::of(&lines);
                    let times = Duration::from_millis(from)..Duration::from_millis(from + long);
                    fake.stall = Some((times, false));
                    assert_whole(&mut fake, &format!("{from} {long}"));
                }
            }
        }
    }

    #[test]
    fn two_turns_that_are_lost_are_not_the_end() {
        for (kind, lines) in [text(12, 44), numbered(20)].iter().enumerate() {
            for lost in 2..=7 {
                for later in [1, 3] {
                    let mut fake = Fake::of(lines);
                    fake.loses = vec![lost, lost + later];
                    assert_whole(&mut fake, &format!("{kind} {lost} {later}"));
                }
            }
        }
    }

    /// Lines that look alike seem to fit in a wrong place too.
    #[test]
    fn a_stall_in_lines_that_look_alike_doubles_and_skips_none() {
        let mut cases = vec![(83, 2400, 900), (83, 2400, 2500), (83, 2400, 6000)];
        for from in (2100..3000).step_by(120) {
            cases.extend([(20, from, 1700), (20, from, 3500)]);
        }
        for from in (2060..2560).step_by(30) {
            cases.push((42 + (from / 30 % 2) as usize * 41, from, 900));
        }
        for (lines, from, long) in cases {
            for keeps_turns in [false, true] {
                let mut fake = Fake::of(&numbered(lines));
                let times = Duration::from_millis(from)..Duration::from_millis(from + long);
                fake.stall = Some((times, keeps_turns));
                assert_whole(&mut fake, &format!("{lines} {from} {long} {keeps_turns}"));
            }
        }
    }

    #[test]
    fn a_window_that_stays_unsharp_gives_no_wrong_lines() {
        for (most, until) in [(40, 2500), (60, 600), (60, 2500)] {
            let mut fake = Fake::of(&numbered(83));
            fake.lossy = Some((most, Duration::from_millis(until)));
            let (end, typed) = typed(&mut fake);
            let count = typed.lines().count();
            assert!(end.is_err() || count == 83, "{most} {until}: {count}");
        }
    }

    /// It is beside the text, and no part of it.
    #[test]
    fn a_stall_next_to_something_that_turns_loses_no_line() {
        let read = |stall: Option<(u64, u64)>| {
            let mut fake = Fake::of(&text(9, 80));
            fake.spinner = Some(120);
            fake.stall = stall.map(|(from, long)| {
                (Duration::from_millis(from)..Duration::from_millis(from + long), true)
            });
            typed(&mut fake)
        };
        let whole = letters(&Fake::of(&text(9, 80)).page);
        for stall in [None, Some((2300, 900)), Some((2600, 900)), Some((2900, 2500))] {
            let (end, typed) = read(stall);
            assert_eq!(end, Ok(End::Scrolled), "{stall:?}");
            assert!(typed.lines().eq(whole.lines()), "{stall:?}");
        }
    }

    #[test]
    fn a_first_answer_that_is_late_mixes_nothing_up() {
        for lines in [text(9, 60), numbered(60)] {
            for answer in [2900, 3300, 4500, 6200] {
                let mut fake = Fake::of(&lines);
                fake.delay = Duration::from_millis(answer);
                assert_whole(&mut fake, &format!("{answer}"));
            }
        }
    }

    #[test]
    fn typing_goes_on_after_a_message_covered_the_text() {
        for from in [4, 5] {
            for long in [1, 10, 100] {
                let mut fake = Fake::of(&text(9, 120));
                fake.message = Some(Duration::from_secs(from)..Duration::from_secs(from + long));
                assert_whole(&mut fake, &format!("{from} {long}"));
            }
        }
    }

    /// As a remote desktop on a slow line does.
    #[test]
    fn a_window_that_answers_late_and_not_sharply_is_read_whole() {
        for answer in [30, 1600, 2900] {
            for (most, until) in [(0, 0), (40, 400), (40, 100_000)] {
                let mut fake = Fake::of(&text(9, 60));
                fake.delay = Duration::from_millis(answer);
                fake.lossy = Some((most, Duration::from_millis(until)));
                assert_whole(&mut fake, &format!("{answer} {most} {until}"));
            }
        }
    }

    #[test]
    fn the_last_page_is_read_without_menus() {
        let mut fake = Fake::of(&text(9, 60));
        fake.at = fake.page.height - fake.seen;
        let from = fake.at;
        let mut rows = Vec::new();
        let end = read(&mut fake, false, |strip| {
            rows.extend(strip.down..strip.down + strip.picture.height);
            Ok(())
        });
        assert_eq!(end, Ok(End::Scrolled));
        // What came into view by going back one step isn't read. A title is above the text.
        assert_eq!(rows.first(), Some(&(24 + 12)));
        assert_eq!(fake.at, from);
        assert!(rows.is_sorted() && rows.len() <= fake.seen + TILE, "{}", rows.len());
    }

    #[test]
    fn a_window_that_scrolled_before_is_not_read_while_it_is_frozen() {
        let mut fake = Fake::of(&text(9, 60));
        fake.frozen_after = 0;
        let end = read(&mut fake, true, |_| panic!("nothing is read"));
        assert_eq!(end, Err(NOT_ANSWERING.into()));
    }

    #[test]
    fn a_page_that_is_drawn_in_parts_is_read_whole() {
        for (late, places) in [(50, [40, 140, 240]), (200, [40, 100, 200])] {
            for from in places {
                let mut fake = Fake::of(&text(9, 120));
                fake.torn = Some((from, Duration::from_millis(late)));
                let (end, typed) = typed(&mut fake);
                assert_eq!(end, Ok(End::Scrolled), "{late} {from}");
                assert!(typed == letters(&fake.page), "{late} {from}");
            }
        }
    }

    #[test]
    fn a_window_that_is_very_late_with_a_part_is_read_whole() {
        let mut lost = Vec::new();
        for late in [500, 1100, 1800] {
            for from in [36, 52, 100, 200, 244] {
                for lines in [22, 30, 60] {
                    let mut fake = Fake::of(&text(9, lines));
                    fake.torn = Some((from, Duration::from_millis(late)));
                    let (end, typed) = typed(&mut fake);
                    let whole = letters(&fake.page);
                    let count = typed.lines().count();
                    if end.is_err() {
                        lost.push((late, from, lines));
                    } else {
                        assert!(typed == whole, "{late} {from} {lines}: {count}");
                    }
                }
            }
        }
        assert!(lost.is_empty(), "{lost:?}");
    }

    #[test]
    fn a_moving_picture_below_is_no_part_of_the_text() {
        let mut fake = Fake::of(&text(9, 60));
        fake.film = true;
        let (end, all) = read_all(&mut fake);
        assert_eq!(end, Ok(End::Scrolled));
        assert!(all == fake.page);
    }

    #[test]
    fn the_place_is_found_again_after_an_image_that_came_late() {
        let mut searched = 0;
        for late in [100, 200, 800] {
            for rows in [320..560, 320..700, 1000..1300] {
                let mut fake = Fake::of(&text(9, 120));
                let whole = letters(&fake.page);
                let whole: Vec<_> = whole.lines().collect();
                fake.image = Some((rows.clone(), Duration::from_millis(late)));
                searched += usize::from(read_all(&mut fake).0.is_err());
                (fake.at, fake.image_since) = (0, None);
                let (end, typed) = typed(&mut fake);
                // Next to an image that fills the window, the typed lines were read without
                // what the image covers now, so the place can't be certain.
                let filled = rows.len() > fake.seen && lost(&end);
                assert!(filled || end == Ok(End::Scrolled), "{late} {rows:?}: {end:?}");
                // Text behind the image is lost, but every other line is there once.
                let once = |line: &&str| whole.iter().filter(|one| *one == line).count() == 1;
                let clear: Vec<_> = whole.iter().copied().filter(once).collect();
                let read: Vec<_> = typed.lines().filter(|line| clear.contains(line)).collect();
                assert!(read.is_sorted_by_key(|line| clear.iter().position(|one| one == line)));
                let count = read.len();
                let hidden = rows.len().div_ceil(PITCH) + 1;
                assert!(
                    (filled || count + hidden >= clear.len()) && count <= clear.len(),
                    "{late} {rows:?}: {count}"
                );
                assert!(typed.lines().count() <= whole.len() + hidden, "{late} {rows:?}");
            }
        }
        assert!(searched >= 3, "{searched}");
    }

    #[test]
    fn looking_for_the_place_ends() {
        let mut fake = Fake::of(&text(9, 120));
        let mut length = 0;
        let mut go = |more: usize, others: &str| {
            let (mut runs, mut again) = (0, 0);
            let end = read_on(
                &mut fake,
                |_, is_again| {
                    (runs, again) = (runs + 1, again + usize::from(is_again));
                    let why = if is_again { others } else { LOST };
                    Err(why.into())
                },
                || {
                    length += more;
                    Ok(length)
                },
            );
            (end, runs, again)
        };
        // Nothing was read, so there is no place to look for.
        assert_eq!(go(0, LOST), (Err(LOST.into()), 1, 0));
        // It never gets anywhere, or always loses its place again.
        assert_eq!(go(1, LOST), (Err(LOST.into()), MOST_SEARCHES + 1, MOST_SEARCHES));
        assert_eq!(go(0, LOST), (Err(LOST.into()), SEARCH_AFTER.len(), SEARCH_AFTER.len() - 1));
        assert_eq!(go(0, NO_PLACE), (Err(LOST.into()), SEARCH_AFTER.len(), SEARCH_AFTER.len() - 1));
        // A stop isn't followed by another try, also if the place wasn't found before it.
        let covered = ended("Something covers it.".into(), Some(NO_PLACE.into()));
        assert_eq!(go(0, &covered), (Err("Something covers it.".into()), 2, 1));
        let lost = ended(LOST.into(), Some(NO_PLACE.into()));
        assert_eq!(go(0, &lost).1, SEARCH_AFTER.len());
        assert_eq!(go(0, "You stopped this."), (Err("You stopped this.".into()), 2, 1));
    }

    #[test]
    fn many_lines_that_stay_alike_take_little_longer() {
        // Every third line is a rule, so some always seem to stay where they were.
        let mut lines = text(9, 300);
        lines.iter_mut().step_by(3).for_each(|line| *line = vec![true; 40]);
        let mut fake = Fake::of(&lines);
        assert_eq!(read_all(&mut fake).0, Ok(End::Scrolled));
        assert!(fake.time < Duration::from_secs(20), "{:?}", fake.time);
    }

    #[test]
    fn no_cut_goes_between_two_strokes() {
        let rules = Picture {
            width: 100,
            height: 300,
            pixels: (0..30_000)
                .map(|i| if [4, 5, 8, 9].contains(&(i / 100 % 19)) { 20 } else { 250 })
                .collect(),
        };
        for first in 0..250 {
            let cut = gap_after(&rules, rules.whole(), first);
            assert!(first > 230 || ![5, 6, 7, 8, 9].contains(&(cut % 19)), "{first} {cut}");
        }
    }

    #[test]
    fn a_window_that_takes_many_steps_as_one_is_read() {
        let mut fake = Fake::of(&text(9, 80));
        fake.lazy = true;
        let (end, all) = read_all(&mut fake);
        assert_eq!(end, Ok(End::Scrolled));
        assert!(fake.step_by_step && all == fake.page);
    }

    #[test]
    fn a_blank_page_is_not_the_end() {
        let mut lines = text(9, 90);
        lines[25..60].iter_mut().for_each(Vec::clear);
        lines[89] = vec![true; 20];
        let mut fake = Fake::of(&lines);
        let mut last = 0;
        let end = read(&mut fake, false, |strip| {
            let ink = strip.picture.pixels.iter().filter(|pixel| **pixel < 200).count();
            last = if ink > 0 { ink } else { last };
            Ok(())
        });
        assert_eq!(end, Ok(End::Scrolled));
        assert_eq!(fake.at, fake.page.height - fake.seen);
        assert!(last > 0);
    }

    #[test]
    fn a_window_that_does_not_scroll_is_read_whole() {
        let mut fake = Fake::of(&text(9, 20));
        fake.seen = fake.page.height;
        let mut strips = 0;
        assert_eq!(
            read(&mut fake, false, |_| {
                strips += 1;
                Ok(())
            }),
            Ok(End::Still)
        );
        assert_eq!(strips, 1);
    }

    #[test]
    fn enlarging_keeps_the_picture() {
        let small = Picture { width: 2, height: 1, pixels: vec![0, 200] };
        let large = small.enlarged(3, 1);
        assert_eq!((large.width, large.height), (8, 5));
        assert_eq!(large.pixels[8..16], [200, 0, 0, 66, 133, 200, 200, 200]);
    }

    #[test]
    fn lines_with_one_pattern_are_not_skipped() {
        for kind in 0..3 {
            let letter = |i: usize, x: usize| match kind {
                0 => !x.is_multiple_of(5),
                1 => i.is_multiple_of(2) && !x.is_multiple_of(5),
                _ => i % 20 == 3 && x > 3 || !x.is_multiple_of(7),
            };
            let lines: Vec<Vec<bool>> =
                (0..80).map(|i| (0..30).map(|x| letter(i, x)).collect()).collect();
            let mut fake = Fake::of(&lines);
            let mut rows = 0;
            let end = read(&mut fake, false, |strip| {
                rows += strip.picture.height;
                Ok(())
            });
            // Lines that are all the same can't be told apart, and that is said.
            assert!(end.is_err() || rows + 60 > fake.page.height, "{kind}: {end:?} {rows}");
        }
    }

    /// Short lines after blank ones, at the end. The two differ, because pictures can't tell
    /// a lone line from the same line that a whole turn brought to the same place.
    fn sparse(seed: u64) -> Vec<Vec<bool>> {
        let mut state = seed * 7919 + 3;
        let mut below = |limit: usize| {
            state =
                state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963);
            (state >> 33) as usize % limit
        };
        let (dense, blank, tail) = (18 + below(30), below(24), below(20));
        let mut lines = text(seed + 1, dense);
        lines[0] = vec![true; 40];
        lines[17] = vec![true; 40];
        lines.extend(vec![vec![]; blank]);
        let short = 1 + below(8);
        lines.push(vec![true; short]);
        if below(2) == 0 {
            lines.extend(vec![vec![]; below(6)]);
            lines.push(vec![true; (short + below(7)) % 8 + 1]);
        }
        lines.extend(vec![vec![]; tail]);
        lines
    }

    #[test]
    fn short_lines_after_blank_ones_are_read_or_missed_aloud() {
        let dark = |picture: &Picture| picture.pixels.iter().filter(|p| **p < 100).count();
        let mut read_whole = 0;
        for seed in 0..30 {
            let mut fake = Fake::of(&sparse(seed));
            let mut ink = 0;
            let end = read(&mut fake, false, |strip| {
                ink += dark(&strip.picture);
                Ok(())
            });
            assert!(end.is_err() || ink == dark(&fake.page), "{seed}: {ink}");
            read_whole += usize::from(end.is_ok());
        }
        assert!(read_whole > 22, "{read_whole}");
    }

    #[test]
    fn something_that_blinks_on_an_empty_page_is_not_followed() {
        const LINES: usize = 40;
        for (wide, places) in [(2, 1), (8, 1), (24, 1), (24, 2), (24, 7)] {
            let mut lines = text(3, LINES);
            lines.extend(vec![vec![]; 25]);
            let mut fake = Fake::of(&lines);
            fake.blinking = Some((wide, places));
            let (mut strips, mut bottom) = (0, 0);
            let end = read(&mut fake, false, |strip| {
                strips += 1;
                bottom = bottom.max(strip.down + strip.picture.height);
                if strips < 40 { Ok(()) } else { Err("endless".into()) }
            });
            assert!(
                strips < 40 && fake.time < Duration::from_secs(60),
                "{wide} {places}: {strips}"
            );
            // The text above was read. It is at the end, or says that it couldn't tell.
            assert!(bottom >= 24 + LINES * PITCH, "{wide} {places}: {bottom}");
            let at_end = end == Ok(End::Scrolled) && fake.at == fake.page.height - fake.seen;
            assert!(at_end || lost(&end), "{wide} {places}: {end:?}");
        }
    }

    #[test]
    fn goes_up_to_the_beginning() {
        let mut lines = text(3, 700);
        lines[300..380].fill(vec![]);
        for (lazy, spinner) in [(false, None), (true, None), (false, Some(60))] {
            let mut fake = Fake::of(&lines[..if lazy { 200 } else { 700 }]);
            fake.at = fake.page.height - fake.seen;
            (fake.lazy, fake.spinner) = (lazy, spinner);
            assert_eq!(to_beginning(&mut fake), Ok(true));
            assert_eq!(fake.at, 0, "{lazy} {spinner:?}");
        }
        // It stops answering on the way, also while something else keeps moving.
        for (spinner, turns) in [(None, 2), (Some(60), 1), (Some(60), 2), (Some(60), 3)] {
            let mut fake = Fake::of(&lines);
            (fake.at, fake.frozen_after, fake.spinner) = (9000, turns, spinner);
            assert!(to_beginning(&mut fake).is_err(), "{spinner:?} {turns}");
        }
        let mut fake = Fake::of(&lines);
        fake.frozen_after = 0;
        assert_eq!(to_beginning(&mut fake), Ok(false));
    }

    #[test]
    fn lone_lines_on_long_empty_pages_are_all_read() {
        let dark = |picture: &Picture| picture.pixels.iter().filter(|p| **p < 100).count();
        for gap in [22, 24, 25] {
            let mut lines = text(3, 40);
            for line in text(5, 12) {
                lines.extend(vec![vec![]; gap]);
                lines.push(line);
            }
            let mut fake = Fake::of(&lines);
            let mut ink = 0;
            let end = read(&mut fake, false, |strip| {
                ink += dark(&strip.picture);
                Ok(())
            });
            assert_eq!(end, Ok(End::Scrolled), "{gap}");
            // The title above the text is read too.
            assert!(ink >= dark(&fake.page), "{gap}: {ink}");
        }
    }

    #[test]
    fn a_text_that_ends_like_it_goes_on_is_read_once() {
        for repeated in [0, 5, 6] {
            let mut lines = text(9, 60);
            for (i, line) in lines.iter_mut().enumerate() {
                line.resize(50, false);
                (30..50).for_each(|x| line[x] = (i * 7 + x * x + i * i * x) % 5 > 1);
            }
            for i in 0..repeated {
                lines[60 - repeated + i] = lines[60 - 276 / PITCH + i - 1].clone();
            }
            let mut fake = Fake::of(&lines);
            fake.spinner = Some(120);
            let mut rows = 0;
            let end = read(&mut fake, false, |strip| {
                rows += strip.picture.height;
                if rows < 3_000 { Ok(()) } else { Err("endless".into()) }
            });
            assert_eq!(end, Ok(End::Scrolled), "{repeated}");
            assert!(rows.abs_diff(fake.page.height) < 60, "{repeated}: {rows}");
        }
    }

    #[test]
    fn a_late_answer_is_not_taken_for_the_end() {
        for delay in [1550, 1700] {
            let mut fake = Fake::of(&text(2, 60));
            fake.delay = Duration::from_millis(delay);
            fake.spinner = Some(250);
            let end = read(&mut fake, false, |_| Ok(()));
            let last = fake.page.height - fake.seen;
            assert!(end.is_err() || fake.at + 60 > last, "{delay}: {end:?}");
        }
    }

    /// Letters are 10 wide and lines 20 apart.
    fn word(text: &str, column: usize, line: usize) -> Word {
        let left = 7.0 + column as f32 * 10.0;
        let top = line as f32 * 20.0;
        let right = left + text.len() as f32 * 10.0 - 2.0;
        Word { text: text.into(), left, right, top, bottom: top + 12.0, space: None }
    }

    #[test]
    fn quotes_and_dots_stay_in_their_line() {
        let small = |text: &str, column: usize, top: f32| Word {
            top,
            bottom: top + 3.0,
            ..word(text, column, 0)
        };
        let words = vec![
            small("\"", 0, -1.0),
            word("first", 1, 0),
            word("line", 0, 1),
            small("...", 5, 30.0),
            word("last", 0, 2),
        ];
        assert_eq!(Writer::default().write(words), "\"first\r\nline ...\r\nlast");
    }

    #[test]
    fn spaces_and_empty_lines_come_back() {
        let mut writer = Writer::default();
        let first = vec![
            word("main", 3, 0),
            word("fn", 0, 0),
            word("();", 7, 0),
            word("return", 4, 1),
            word("total", 11, 1),
            word("done", 0, 2),
            word("next", 0, 4),
        ];
        assert_eq!(writer.write(first), "fn main();\r\n    return total\r\ndone\r\n\r\nnext");
        let second = vec![word("column", 0, 6), word("other", 12, 6)];
        assert_eq!(writer.write(second), "\r\n\r\ncolumn      other");
        assert_eq!(writer.write(vec![]), "");
        assert_eq!(writer.write(vec![word("end", 2, 7)]), "\r\n  end");
    }
}
