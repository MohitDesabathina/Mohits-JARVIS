//! Reads a long text from pictures of a window that scrolls.
//!
//! What moves when the window scrolls is where the text is. How far it moved says
//! which rows are new, so every row is read once, from a picture that shows it whole.
#![cfg_attr(not(windows), allow(dead_code))]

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
fn background(pixels: &[u8]) -> u8 {
    let mut counts = [0usize; 256];
    for pixel in pixels {
        counts[usize::from(*pixel)] += 1;
    }
    (0..=255).max_by_key(|shade: &u8| counts[usize::from(*shade)]).unwrap_or(255)
}

/// Whether more changed than a blinking caret or a clock would.
pub fn moved(before: &Picture, after: &Picture, area: Area) -> bool {
    let changed: usize = (area.top..area.bottom)
        .map(|y| {
            let (one, two) = (before.row(y), after.row(y));
            let pairs = one[area.left..area.right].iter().zip(&two[area.left..area.right]);
            pairs.filter(|(one, two)| one.abs_diff(**two) >= CONTRAST).count()
        })
        .sum();
    changed > 150
}

/// The largest connected region that changed between two pictures of one window.
pub fn scrolled_area(before: &Picture, after: &Picture) -> Option<Area> {
    let (columns, rows) = (before.width.div_ceil(TILE), before.height.div_ceil(TILE));
    let mut changed = vec![false; columns * rows];
    for y in 0..before.height {
        for (x, (one, two)) in before.row(y).iter().zip(after.row(y)).enumerate() {
            if one.abs_diff(*two) >= CONTRAST {
                changed[y / TILE * columns + x / TILE] = true;
            }
        }
    }
    let mut best: Option<(usize, Area)> = None;
    for start in 0..changed.len() {
        if !changed[start] {
            continue;
        }
        let mut area = Area { left: columns, top: rows, right: 0, bottom: 0 };
        let mut size = 0;
        let mut queue = vec![start];
        changed[start] = false;
        while let Some(tile) = queue.pop() {
            let (x, y) = (tile % columns, tile / columns);
            size += 1;
            area.left = area.left.min(x);
            area.top = area.top.min(y);
            area.right = area.right.max(x + 1);
            area.bottom = area.bottom.max(y + 1);
            for near_y in y.saturating_sub(REACH)..(y + REACH + 1).min(rows) {
                for near_x in x.saturating_sub(REACH)..(x + REACH + 1).min(columns) {
                    let near = near_y * columns + near_x;
                    if std::mem::take(&mut changed[near]) {
                        queue.push(near);
                    }
                }
            }
        }
        if best.is_none_or(|(most, _)| size > most) {
            best = Some((size, area));
        }
    }
    let (_, tiles) = best?;
    let area = Area {
        left: tiles.left * TILE,
        top: tiles.top * TILE,
        right: (tiles.right * TILE).min(before.width),
        bottom: (tiles.bottom * TILE).min(before.height),
    };
    (area.bottom - area.top >= 40 && area.right - area.left >= 40).then_some(area)
}

/// How much ink each row has, in each of [`COLUMNS`] parts.
pub struct Rows(Vec<[u16; COLUMNS]>);

impl Rows {
    pub fn of(picture: &Picture, area: Area) -> Self {
        let paper = background(&picture.crop(area).pixels);
        let part = (area.right - area.left).div_ceil(COLUMNS);
        let row = |y| {
            let mut ink = [0; COLUMNS];
            for (x, pixel) in picture.row(y)[area.left..area.right].iter().enumerate() {
                ink[x / part] += u16::from(pixel.abs_diff(paper) >= CONTRAST);
            }
            ink
        };
        Self((area.top..area.bottom).map(row).collect())
    }

    fn ink(row: &[u16; COLUMNS]) -> usize {
        row.iter().map(|ink| usize::from(*ink)).sum()
    }

    /// How many rows the text moved up from `self` to `after`. If a repeating text fits
    /// in several ways, the one nearest to `expected`.
    pub fn moved_up(&self, after: &Self, expected: Option<usize>) -> Option<usize> {
        let (before, after) = (&self.0, &after.0);
        let total: usize = before.iter().map(Self::ink).sum();
        let score = |by: usize| {
            let (mut apart, mut ink) = (0, 0);
            for (one, two) in before[by..].iter().zip(after) {
                ink += Self::ink(one) + Self::ink(two);
                apart +=
                    one.iter().zip(two).map(|(a, b)| usize::from(a.abs_diff(*b))).sum::<usize>();
            }
            // Too little in common proves nothing.
            (ink * 10 >= total && ink > 0).then(|| apart as f64 / ink as f64)
        };
        let scores: Vec<_> = (1..before.len()).filter_map(|by| Some((by, score(by)?))).collect();
        let best = scores.iter().map(|(_, score)| *score).min_by(f64::total_cmp)?;
        if best > 0.12 {
            return None;
        }
        let fits = scores.iter().filter(|(_, score)| *score <= best + 0.01).map(|(by, _)| *by);
        fits.min_by_key(|by| expected.map_or(*by, |expected| by.abs_diff(expected)))
    }

    /// The empty row nearest to the middle of the rows from `first` on, so that a cut
    /// there goes through no letter.
    pub fn gap_after(&self, first: usize) -> usize {
        let middle = usize::midpoint(first, self.0.len());
        (first..self.0.len())
            .filter(|y| Self::ink(&self.0[*y]) == 0)
            .min_by_key(|y| y.abs_diff(middle))
            .unwrap_or(middle)
    }
}

/// A recognised word, with its place in pixels from the start of the text.
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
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
    /// The middle of the last line.
    last: Option<f32>,
}

impl Writer {
    pub fn write(&mut self, mut words: Vec<Word>) -> String {
        words.retain(|word| !word.text.is_empty());
        words.sort_by(|a, b| middle(a).total_cmp(&middle(b)));
        let height = quantile(words.iter().map(|w| w.bottom - w.top).collect(), 0.5).unwrap_or(1.0);
        let mut lines: Vec<Vec<Word>> = Vec::new();
        for word in words {
            match lines.last_mut() {
                Some(line) if middle(&word) - middle(&line[0]) < height * 0.6 => line.push(word),
                _ => lines.push(vec![word]),
            }
        }
        let place =
            |line: &Vec<Word>| quantile(line.iter().map(middle).collect(), 0.5).unwrap_or_default();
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
        let mut out = String::new();
        if let Some(layout) = &layout {
            for (line, place) in lines.iter_mut().zip(places) {
                let down = self.last.map_or(0.0, |last| ((place - last) / layout.pitch).max(1.0));
                self.last = Some(place);
                out.push_str(&"\r\n".repeat((down.round() as usize).min(50)));
                line.sort_by(|a, b| a.left.total_cmp(&b.left));
                let mut end = layout.margin;
                for (index, word) in line.iter().enumerate() {
                    let gap = (word.left - end) / layout.letter;
                    let spaces = match (index, gap) {
                        (0, gap) => gap.round().max(0.0),
                        (_, gap) if gap < 0.35 => 0.0,
                        (_, gap) if gap < 2.0 => 1.0,
                        (_, gap) => gap.round(),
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

    const PITCH: usize = 16;

    /// A window with a title, a text of blocks for letters, and a status line.
    fn window(lines: &[Vec<bool>], scroll: usize) -> Picture {
        let (width, height) = (400, 320);
        let mut pixels = vec![250; width * height];
        for y in 0..height {
            for x in 0..width {
                let ink = if y < 24 {
                    y % 5 == 0
                } else if y >= 300 {
                    x < 40 && y % 3 == 0
                } else {
                    let row = y - 24 + scroll;
                    let letter = lines.get(row / PITCH).and_then(|line| line.get(x / 8));
                    row % PITCH < 10 && letter == Some(&true) && !(x + row).is_multiple_of(3)
                };
                if ink && (24..300).contains(&y) || ink && y % 2 == 0 {
                    pixels[y * width + x] = 20;
                }
            }
        }
        Picture { width, height, pixels }
    }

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

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(40))]
        #[test]
        fn finds_the_text_and_how_far_it_moved(seed: u64, from in 0usize..200, by in 5usize..200) {
            let lines = text(seed, 60);
            let (before, after) = (window(&lines, from), window(&lines, from + by));
            let area = scrolled_area(&before, &after).expect("it moved");
            // Never the title or the status line.
            prop_assert!(area.top >= 24 && area.bottom <= 304, "{area:?}");
            let (one, two) = (Rows::of(&before, area), Rows::of(&after, area));
            prop_assert_eq!(one.moved_up(&two, None), Some(by));
            let cut = one.gap_after(by);
            prop_assert!(cut >= by && Rows::ink(&one.0[cut]) == 0);
            prop_assert_eq!(&one.0[cut], &two.0[cut - by]);
        }
    }

    #[test]
    fn a_repeating_text_moves_as_far_as_expected() {
        let lines = vec![vec![true; 30]; 80];
        let (before, after) = (window(&lines, 0), window(&lines, 6 * PITCH));
        let rows = |picture| Rows::of(picture, Area { left: 0, top: 24, right: 400, bottom: 300 });
        let moved = |expected| rows(&before).moved_up(&rows(&after), expected);
        assert_eq!(moved(Some(100)), Some(6 * PITCH));
        assert_eq!(moved(None), Some(3 * PITCH)); // The pattern repeats every three lines.
    }

    #[test]
    fn another_page_is_not_a_scroll() {
        let area = Area { left: 0, top: 24, right: 400, bottom: 300 };
        let rows = |seed| Rows::of(&window(&text(seed, 60), 0), area);
        assert_eq!(rows(3).moved_up(&rows(4), None), None);
    }

    #[test]
    fn a_blinking_caret_is_not_a_scroll() {
        let before = window(&text(5, 60), 0);
        let mut after = before.clone();
        (100..116).for_each(|y| after.pixels[y * 400 + 390..][..2].fill(0));
        assert!(!moved(&before, &after, before.whole()));
        assert!(moved(&before, &window(&text(5, 60), 48), before.whole()));
    }

    #[test]
    fn enlarging_keeps_the_picture() {
        let small = Picture { width: 2, height: 1, pixels: vec![0, 200] };
        let large = small.enlarged(3, 1);
        assert_eq!((large.width, large.height), (8, 5));
        assert_eq!(large.pixels[8..16], [200, 0, 0, 66, 133, 200, 200, 200]);
    }

    /// Letters are 10 wide and lines 20 apart.
    fn word(text: &str, column: usize, line: usize) -> Word {
        let left = 7.0 + column as f32 * 10.0;
        let top = line as f32 * 20.0;
        let right = left + text.len() as f32 * 10.0 - 2.0;
        Word { text: text.into(), left, right, top, bottom: top + 12.0 }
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
