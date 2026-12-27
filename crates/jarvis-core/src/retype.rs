//! "Type the text from the right window into the left one", in three languages.
//!
//! Every word of the request must be one that belongs in it. So "write a poem about
//! the right to left" is not a command, whatever it mentions.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

struct Language {
    left: &'static [&'static str],
    right: &'static [&'static str],
    verbs: &'static [&'static str],
    /// Words that mark the side next to them as where the text is.
    from: &'static [&'static str],
    /// Words that mark the side next to them as where the text goes.
    to: &'static [&'static str],
    /// Without one of these, "type right to left" is about the direction of writing.
    things: &'static [&'static str],
    others: &'static [&'static str],
    /// Endings that are written as part of the word before them.
    endings: &'static [&'static str],
    /// Hindi and Telugu put these words after the side, and the verb last.
    marks_follow: bool,
}

const ENGLISH: Language = Language {
    left: &["left", "left-hand"],
    right: &["right", "right-hand"],
    verbs: &["type", "retype", "copy", "write", "rewrite", "transcribe"],
    from: &["from", "what", "what's", "whatever"],
    to: &["to", "into", "onto"],
    things: &["side", "hand", "window", "one", "notepad", "the"],
    others: &[
        "out", "all", "everything", "of", "text", "words", "lines", "content", "contents", "is",
        "you", "see", "on", "in", "it", "that", "that's", "and", "exactly", "same",
    ],
    endings: &[],
    marks_follow: false,
};

const HINDI: Language = Language {
    left: &["बाएं", "बाईं", "बायीं", "बायें", "लेफ्ट", "left", "baayein", "baye", "bayen"],
    right: &["दाएं", "दाईं", "दायीं", "दायें", "राइट", "right", "daayein", "daye", "dayen"],
    verbs: &[
        "करो", "कर", "दो", "लिखो", "लिख", "दीजिए", "karo", "kar", "do", "likho", "likh", "dijiye",
    ],
    from: &["से", "का", "की", "वाला", "वाली", "se", "ka", "ki", "wala", "wali"],
    to: &["में", "पर", "mein", "me", "par"],
    things: &["तरफ", "ओर", "विंडो", "नोटपैड", "टेक्स्ट", "taraf", "side", "window", "notepad", "text"],
    others: &[
        "सब", "सारा", "पूरा", "कुछ", "टाइप", "कॉपी", "sab", "saara", "poora", "kuch", "type", "copy",
    ],
    endings: &[],
    marks_follow: true,
};

const TELUGU: Language = Language {
    left: &["ఎడమ", "లెఫ్ట్", "left", "edama"],
    right: &["కుడి", "రైట్", "right", "kudi"],
    verbs: &["చెయ్యి", "చేయి", "చేయండి", "రాయి", "cheyyi", "cheyi", "chey", "cheyandi", "raayi"],
    from: &["నుండి", "నుంచి", "ఉన్న", "nundi", "nunchi", "unna"],
    to: &["లో", "లోకి", "కి", "lo", "loki", "ki"],
    things: &["వైపు", "విండో", "నోట్ప్యాడ్", "టెక్స్ట్", "vaipu", "side", "window", "notepad", "text"],
    others: &["అంతా", "మొత్తం", "టైప్", "కాపీ", "antha", "mottam", "type", "copy"],
    endings: &["లోకి", "లో", "కి", "నుండి", "నుంచి"],
    marks_follow: true,
};

impl Language {
    /// The side to read, if the request says plainly which one that is.
    fn source(&self, words: &[&str]) -> Option<Side> {
        let is = |list: &[&str], word: &str| list.iter().any(|w| crate::indic::plain(w) == word);
        let known =
            [self.left, self.right, self.verbs, self.from, self.to, self.things, self.others];
        let knows = |word: &str| known.iter().any(|list| is(list, word));
        let mut parts: Vec<&str> = Vec::new();
        for word in words {
            let stem = |ending: &&str| {
                let stem = word.strip_suffix(ending).filter(|stem| knows(stem))?;
                Some([stem, &word[stem.len()..]])
            };
            match self.endings.iter().find_map(stem) {
                Some(split) if !knows(word) => parts.extend(split),
                _ => parts.push(word),
            }
        }
        let words = parts;
        let verb = if self.marks_follow { words.last() } else { words.first() }?;
        let about_windows = words.iter().any(|word| is(self.things, word));
        if !is(self.verbs, verb) || !about_windows || !words.iter().all(|word| knows(word)) {
            return None;
        }
        let sides: Vec<_> = words
            .iter()
            .enumerate()
            .filter_map(|(at, word)| {
                let left = is(self.left, word).then_some(Side::Left);
                left.or(is(self.right, word).then_some(Side::Right)).map(|side| (at, side))
            })
            .collect();
        let [(first, one), (second, two)] = sides[..] else { return None };
        let marks = if self.marks_follow {
            [&words[first..second], &words[second..]]
        } else {
            [&words[..first], &words[first..second]]
        };
        if one == two {
            return None;
        }
        let marked = |list: &[&str]| marks.map(|words| words.iter().any(|word| is(list, word)));
        // "Type in the left window ..." says where to type.
        let first_is_target = matches!(words[..], ["type" | "write", "in", ..]);
        let to = marked(self.to);
        // Where it goes is the clearer sign. "Right ka text left mein" has both.
        match ([to[0] || first_is_target, to[1]], marked(self.from)) {
            ([false, true], [_, false]) | ([false, false], [true, false]) => Some(one),
            ([true, false], [false, _]) | ([false, false], [false, true]) => Some(two),
            _ => None,
        }
    }
}

/// The side to read from. The other side is typed into.
pub fn parse(text: &str) -> Option<Side> {
    let text = crate::indic::plain(text);
    let words: Vec<_> = text.split(' ').collect();
    if words.len() > 30 {
        return None;
    }
    [ENGLISH, HINDI, TELUGU].iter().find_map(|language| language.source(&words))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn says_which_side_to_read() {
        for (text, side) in [
            ("type the text from the right window into the left window", Side::Right),
            ("Copy everything on the right to the left", Side::Right),
            ("type what's on the right side in the left notepad", Side::Right),
            ("copy the left notepad to the right notepad", Side::Left),
            ("type into the left window what you see on the right", Side::Right),
            ("write to the right from the left", Side::Left),
            ("right wala text left mein type karo", Side::Right),
            ("left ka text right mein copy karo", Side::Left),
            ("दाईं तरफ का टेक्स्ट बाईं तरफ टाइप करो", Side::Right),
            ("बाएं विंडो से दाएं में कॉपी करो", Side::Left),
            ("కుడి వైపు ఉన్న టెక్స్ట్ ఎడమ వైపు టైప్ చెయ్యి", Side::Right),
            ("ఎడమ విండో నుండి కుడి విండోలో టైప్ చేయి", Side::Left),
            ("right side text left side lo type cheyyi", Side::Right),
            ("కుడి విండో నుండి ఎడమ విండోకి కాపీ చెయ్యి", Side::Right),
            ("కుడి వైపు నుండి ఎడమకి టైప్ చేయి", Side::Right),
            ("right side ka text left side mein likh do", Side::Right),
            ("right window se left window mein type kar dijiye", Side::Right),
            ("type in the left window the text on the right", Side::Right),
        ] {
            assert_eq!(parse(text), Some(side), "{text}");
        }
    }

    #[test]
    fn anything_unclear_is_not_a_command() {
        for text in [
            "copy the right window", "type the right and the left", "copy right to right",
            "write a poem about the right to vote and the left", "copy left right",
            "copy from the left to the right to the left", "the right window to the left",
            "copy what's on the left from the right", "type", "", "left right karo",
            "type right to left", "write text left to right", "type it out left to right",
            "write in right to left", "write everything that's right and what's left",
            "right se left mein likho", "కుడి నుండి ఎడమకి రాయి",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_panics(text in "((type|copy|left|right|from|to|mein|karo|లో|\\PC{0,4}) ?){0,12}") {
            let _ = parse(&text);
        }
    }
}
