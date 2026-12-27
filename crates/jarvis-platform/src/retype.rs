//! Enters a long text in a page block by block, and checks the result.
#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicBool, Ordering};

use jarvis_core::retype::Side;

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
const BORDER: i32 = 24;

/// The left and the right one, if there are exactly two and they are side by side.
pub fn side_by_side(places: &[Place]) -> Result<(usize, usize), String> {
    let [one, two] = places else {
        return Err(format!(
            "I need two windows with plain text areas side by side, such as two Notepads, and I \
             see {}. Minimize any others.",
            places.len()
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
    /// Adds text at the end.
    fn append(&self, text: &[u16]) -> Result<(), String>;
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

fn counted(count: usize, what: &str) -> String {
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

/// Types the text of `source` into `target`, which must be empty.
pub fn retype(
    source: &impl Page,
    target: &impl Page,
    to: Side,
    stop: &AtomicBool,
) -> Result<String, String> {
    in_blocks(source, target, to, stop, BLOCK)
}

fn in_blocks(
    source: &impl Page,
    target: &impl Page,
    to: Side,
    stop: &AtomicBool,
    size: usize,
) -> Result<String, String> {
    let (from, to) = (to.other().name(), to.name());
    if target.length()? != 0 {
        return Err(format!("The {to} window already has text. Empty it first, then ask again."));
    }
    let length = source.length()?;
    if length > MOST {
        let most = counted(MOST, "character");
        return Err(format!("The {from} window's text is too long. I can type up to {most}."));
    }
    let text = source.read()?;
    // The reported length may count two units for a line ending that is only one.
    let pairs = text.windows(2).filter(|two| **two == [RETURN, NEWLINE]).count();
    if text.len() + finished_lines(&text) - pairs < length {
        return Err(format!("Windows didn't hand over all of the {from} window's text."));
    }
    if text.is_empty() {
        return Err(format!("The {from} window has no text."));
    }
    let mut left = &text[..];
    let mut length = 0;
    while !left.is_empty() {
        let so_far = || counted(finished_lines(&text[..text.len() - left.len()]), "line");
        if stop.load(Ordering::Relaxed) {
            return Err(format!("You stopped this. The {to} window has the first {}.", so_far()));
        }
        // The person may type there, or open another file in it, while this runs.
        if target.length()? != length {
            let so_far = so_far();
            return Err(format!("The {to} window changed, so I stopped after {so_far}."));
        }
        let next = block(left, size);
        target.append(next).map_err(|why| {
            format!(
                "{why} The {to} window has only part of the text: {}, or a little more.",
                so_far()
            )
        })?;
        let grown = target.length()?;
        if grown <= length {
            return Err(format!("The {to} window took no more text after {}.", so_far()));
        }
        length = grown;
        left = &left[next.len()..];
    }
    let count = counted(lines(&text), "line");
    if stop.load(Ordering::Relaxed) {
        return Err(format!("I typed {count} into the {to} window. You stopped me checking them."));
    }
    let written = target.read().map_err(|why| {
        format!("I typed {count} into the {to} window, but couldn't check them. {why}")
    })?;
    if plain(&written).eq(plain(&text)) {
        Ok(format!(
            "I typed {count} into the {to} window and checked that every character matches."
        ))
    } else {
        Err(format!("I typed {count} into the {to} window, but the text there isn't the same."))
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
        /// How much more it says it has than it hands over.
        missing: usize,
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
            Ok(self.text.borrow().len() + self.missing)
        }
        fn read(&self) -> Result<Vec<u16>, String> {
            Ok(self.text.borrow().clone())
        }
        fn append(&self, text: &[u16]) -> Result<(), String> {
            String::from_utf16(text).expect("no block splits a character");
            self.blocks.set(self.blocks.get() + 1);
            if let Some((after, how)) = self.trouble
                && self.blocks.get() > after
            {
                return how(self);
            }
            self.text.borrow_mut().extend(text);
            Ok(())
        }
    }

    fn run(source: &Paper, target: &Paper) -> Result<String, String> {
        in_blocks(source, target, Side::Left, &AtomicBool::new(false), 4)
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
    fn never_adds_to_a_window_that_has_text() {
        let target = Paper::with("mine");
        let said = run(&Paper::with("other"), &target).expect_err("refused");
        assert!(said.contains("already has text"), "{said}");
        assert_eq!(target.text(), "mine");
        assert!(run(&Paper::default(), &Paper::default()).expect_err("empty").contains("no text"));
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
    fn a_text_that_arrives_short_is_not_typed() {
        let source = Paper { missing: 2, ..Paper::with("a\nb") };
        let target = Paper::default();
        assert!(run(&source, &target).expect_err("short").contains("didn't hand over all"));
        assert_eq!(target.text(), "");
        let paired = Paper { missing: 5, ..Paper::with("a\r\nb\r\nc\r\nd\r\ne\r\n") };
        assert!(run(&paired, &target).is_err());
        assert_eq!(target.text(), "");
        let doubled = Paper { missing: 1, ..Paper::with("a\nb") };
        assert!(run(&doubled, &target).is_ok());
    }

    #[test]
    fn only_two_windows_side_by_side_will_do() {
        let at = |left, right| Place { left, right };
        assert_eq!(side_by_side(&[at(0, 500), at(490, 1000)]), Ok((0, 1)));
        assert_eq!(side_by_side(&[at(500, 1000), at(0, 500)]), Ok((1, 0)));
        for places in [
            &[][..],
            &[at(0, 500)],
            &[at(0, 500), at(500, 900), at(900, 1000)],
            &[at(0, 500), at(30, 530)],
            &[at(0, 500), at(0, 500)],
        ] {
            assert!(side_by_side(places).is_err(), "{places:?}");
        }
    }

    #[test]
    fn stops_between_blocks() {
        let stop = AtomicBool::new(true);
        let target = Paper::default();
        let said = in_blocks(&Paper::with("a\nb"), &target, Side::Left, &stop, 1);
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
        fn any_text_arrives_whole(text in "([a-c🙂త]|\r\n|\n|\r){1,40}", size in 2usize..9) {
            let (source, target) = (Paper::with(&text), Paper::default());
            let stop = AtomicBool::new(false);
            prop_assert!(in_blocks(&source, &target, Side::Right, &stop, size).is_ok());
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
