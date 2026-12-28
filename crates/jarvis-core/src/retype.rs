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
    from: &["from", "what", "what's", "whatever", "see", "look", "read"],
    to: &["to", "into", "onto"],
    things: &["side", "hand", "window", "one", "notepad"],
    others: &[
        "out", "at", "then", "whole", "fast", "quickly", "automatically", "screen", "page",
        "chrome", "browser", "citrix", "plus", "notepad++", "the", "all", "everything", "of",
        "text", "words", "lines", "content", "contents", "is", "you", "on", "in", "it", "that",
        "that's", "and", "exactly", "same",
    ],
    endings: &[],
    marks_follow: false,
};

const HINDI: Language = Language {
    left: &["बाएं", "बाईं", "बायीं", "बायें", "लेफ्ट", "left", "baayein", "baye", "bayen"],
    right: &["दाएं", "दाईं", "दायीं", "दायें", "राइट", "right", "daayein", "daye", "dayen"],
    verbs: &[
        "करो", "कर", "दो", "लिखो", "लिख", "दीजिए", "करें", "कीजिए", "karen", "kijiye", "karo", "kar",
        "do", "likho", "likh", "dijiye",
    ],
    from: &[
        "से", "का", "की", "वाला", "वाली", "देखो", "देखकर", "dekho", "dekhkar", "se", "ka", "ki",
        "wala", "wali",
    ],
    to: &["में", "पर", "mein", "me", "par"],
    things: &[
        "तरफ", "ओर", "विंडो", "नोटपैड", "का", "की", "वाला", "वाली", "taraf", "side", "window",
        "notepad", "ka", "ki", "wala", "wali",
    ],
    others: &[
        "और", "aur", "जल्दी", "jaldi", "टेक्स्ट", "text", "सब", "सारा", "पूरा", "कुछ", "टाइप", "कॉपी",
        "sab", "saara", "poora", "kuch", "type", "copy",
    ],
    endings: &[],
    marks_follow: true,
};

const TELUGU: Language = Language {
    left: &["ఎడమ", "లెఫ్ట్", "left", "edama"],
    right: &["కుడి", "రైట్", "right", "kudi"],
    verbs: &["చెయ్యి", "చేయి", "చేయండి", "రాయి", "cheyyi", "cheyi", "chey", "cheyandi", "raayi"],
    from: &["నుండి", "నుంచి", "ఉన్న", "లోని", "nundi", "nunchi", "unna", "loni", "చూసి", "choosi"],
    to: &["లో", "లోకి", "కి", "lo", "loki", "ki"],
    things: &[
        "వైపు", "విండో", "నోట్ప్యాడ్", "ఉన్న", "లోని", "vaipu", "side", "window", "notepad", "unna", "loni",
    ],
    others: &[
        "త్వరగా", "twaraga", "టెక్స్ట్", "text", "అంతా", "మొత్తం", "టైప్", "కాపీ", "antha", "mottam", "type",
        "copy",
    ],
    endings: &[
        "లోకి", "లోని", "లో", "కి", "నుండి", "నుంచి", "వైపు", "loki", "loni", "lo", "ki", "nundi", "nunchi",
    ],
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
            let mut stem = *word;
            let at = parts.len();
            // "విండోలోకి" is a window, and into it. A word has two endings at most.
            for _ in 0..2 {
                let ends =
                    |ending: &&str| stem.strip_suffix(ending).filter(|rest| !rest.is_empty());
                let Some(rest) = self.endings.iter().find_map(ends).filter(|_| !knows(stem)) else {
                    break;
                };
                parts.insert(at, &stem[rest.len()..]);
                stem = rest;
            }
            parts.insert(at, stem);
        }
        let words = parts;
        // "See the right side and type it on the left" begins with where to look.
        let looks = !self.marks_follow && matches!(words.first(), Some(&("see" | "look" | "read")));
        let verb = if self.marks_follow { words.last() } else { words.get(usize::from(looks)) };
        let commands = if looks {
            words.iter().any(|word| is(self.verbs, word))
        } else {
            verb.is_some_and(|verb| is(self.verbs, verb))
        };
        let sided = |word: &str| is(self.left, word) || is(self.right, word);
        let about_windows = words.iter().any(|word| is(self.things, word))
            || words.windows(2).any(|two| two[0] == "the" && sided(two[1]));
        if !commands || !about_windows || !words.iter().all(|word| knows(word)) {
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
        if let ([(at, side)], false) = (&sides[..], self.marks_follow) {
            // "Type what's on the right side": there is only one other side to type into.
            let before = &words[..*at];
            let is_source = before.iter().any(|word| is(self.from, word))
                && (before.ends_with(&["on", "the"]) || before.ends_with(&["from", "the"]));
            let place = words
                .get(at + 1)
                .is_some_and(|word| is(self.things, word) || ["screen", "page"].contains(word));
            let is_target = words.iter().any(|word| is(self.to, word));
            return (is_source && place && !is_target).then_some(*side);
        }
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
        let from = marked(self.from);
        let mut to = marked(self.to);
        if self.marks_follow {
            // "The text that is in the right window": there, "in" says where from.
            let there = ["ఉన్న", "unna"];
            for (to, words) in to.iter_mut().zip(marks) {
                *to &= !words.iter().any(|word| there.contains(word));
            }
        } else if to == [false; 2] {
            // "Type in the left ..." and "... in the left" also say where to type.
            let starts = words[1] == "in" && (first == 2 || first == 3 && words[2] == "the");
            to = [starts, !starts && ["in", "on"].iter().any(|word| marks[1].contains(word))];
        }
        // Where it goes is the clearer sign. "Right ka text left mein" has both.
        match (to, from) {
            ([false, true], [_, false]) | ([false, false], [true, false]) => Some(one),
            ([true, false], [false, _]) | ([false, false], [false, true]) => Some(two),
            _ => None,
        }
    }
}

/// The side to read from. The other side is typed into.
pub fn parse(text: &str) -> Option<Side> {
    let mut text = crate::indic::plain(text);
    if text.split(' ').any(|word| word == "u") {
        // As people write in chats.
        let words = text.split(' ').map(|word| if word == "u" { "you" } else { word });
        text = words.collect::<Vec<_>>().join(" ");
    }
    if GO_ON.iter().any(|phrase| crate::indic::plain(phrase) == text) {
        // From right to left is usual. The other way round, the text on the left isn't the
        // beginning of the other one, and nothing is typed.
        return Some(Side::Right);
    }
    let words: Vec<_> = text.split(' ').collect();
    if words.len() > 30 {
        return None;
    }
    [ENGLISH, HINDI, TELUGU].iter().find_map(|language| language.source(&words))
}

/// Typing goes on after what is there already.
const GO_ON: &[&str] = &[
    "continue typing", "continue the typing", "keep typing", "carry on typing", "resume typing",
    "go on typing", "finish typing", "continue typing from where you stopped",
    "continue from where you stopped", "continue where you stopped", "continue where you left off",
    "continue from where you left off", "start typing from where you stopped",
    "continue from there", "go on from there", "go on from where you stopped",
    "go on where you stopped", "resume where you stopped", "resume from where you stopped",
    "continue it from where you stopped", "start from where you stopped",
    "जहां रुके थे वहां से जारी रखो", "वहीं से जारी रखो", "jahan ruke the wahan se jaari rakho",
    "wahin se jaari rakho", "ఆపిన చోటు నుండి కొనసాగించు", "అక్కడి నుండి కొనసాగించు",
    "aapina chotu nundi konasaginchu", "akkadi nundi konasaginchu", "टाइप करना जारी रखो",
    "टाइपिंग जारी रखो", "आगे टाइप करो", "जहां रुके थे वहां से टाइप करो", "type karna jaari rakho",
    "typing jaari rakho", "aage type karo", "jahan ruke the wahan se type karo", "టైప్ చేయడం కొనసాగించు",
    "టైపింగ్ కొనసాగించు", "ఆపిన చోటు నుండి టైప్ చేయి", "type cheyadam konasaginchu", "typing konasaginchu",
    "aapina chotu nundi type cheyyi",
];

/// These don't say what to check, but nothing else that JARVIS does can be meant.
const CHECK_IT: &[&str] = &[
    "check if everything is correct",
    "check if everything is right",
    "check that everything is correct",
    "is everything correct",
    "is everything right",
    "check your work",
    "double check your work",
    "check if anything is missing",
    "check if something is missing",
    "is anything missing",
    "did you miss anything",
    "did you miss any line",
    "did you miss any lines",
    "did you make any mistakes",
    "verify the text",
    "check the text",
    "check if both are same",
    "check if both are the same",
    "check whether both are same",
    "check whether both are the same",
    "sab sahi hai kya check karo",
    "check karo sab sahi hai ya nahi",
    "check karo sab sahi hai kya",
    "सब सही है क्या चेक करो",
    "चेक करो सब सही है या नहीं",
    "चेक करो कि सब सही है या नहीं",
    "anni correct ga unnaya check cheyyi",
    "antha correct ga unda check cheyyi",
    "antha sarigga unda check cheyyi",
    "అన్నీ కరెక్ట్ గా ఉన్నాయా చెక్ చెయ్యి",
    "అంతా సరిగ్గా ఉందా చెక్ చెయ్యి",
];

/// "Check if everything typed is correct", in one language. As above, every word must
/// belong in it.
struct Check {
    /// One of these must be there. English begins with it, or with "look at".
    asks: &'static [&'static str],
    /// What to find out.
    whether: &'static [&'static str],
    /// Without one of these, or both sides, it could be about anything.
    about: &'static [&'static str],
    others: &'static [&'static str],
}

const CHECKS: [Check; 3] = [
    Check {
        asks: &[
            "check", "recheck", "double-check", "verify", "compare", "confirm", "did", "is", "are",
            "does", "has", "double", "make",
        ],
        whether: &[
            "correct", "correctly", "same", "match", "matches", "mistake", "mistakes", "error",
            "errors", "missing", "missed", "difference", "differences", "different", "accurate",
            "accurately", "properly", "wrong", "exactly", "verify", "compare", "against", "typo",
            "typos",
        ],
        about: &[
            "typed", "types", "type", "typing", "copied", "copying", "windows", "notepads",
            "sides", "window", "notepad",
        ],
        others: &[
            "look", "see", "at", "the", "and", "then", "if", "whether", "that", "everything",
            "all", "it", "you", "i", "or", "not", "no", "any", "anything", "there", "for", "of",
            "in", "on", "with", "against", "to", "from", "as", "both", "two", "text", "lines",
            "words", "what", "what's", "was", "were", "been", "have", "left", "right", "side",
            "one", "sure", "check", "again", "once", "is", "are", "notepad++", "each", "other",
            "into", "between", "work", "your", "up", "letter", "line", "every", "character",
        ],
    },
    Check {
        asks: &[
            "चेक", "जांच", "जांचो", "जांचें", "देखो", "मिलाओ", "मिलान", "check", "jaanch", "jaancho",
            "janch", "dekho", "milao", "milaan", "verify", "compare", "kya", "क्या",
        ],
        whether: &[
            "सही", "गलत", "गलती", "ठीक", "बराबर", "एक", "फर्क", "मिलाओ", "मिलान", "sahi", "galat",
            "galti", "theek", "thik", "barabar", "correct", "same", "farak", "fark", "milao",
            "milaan", "match", "verify", "compare",
        ],
        about: &[
            "टाइप", "कॉपी", "विंडो", "नोटपैड", "type", "typed", "copy", "window", "windows",
            "notepad", "typing", "टाइपिंग",
        ],
        others: &[
            "करो", "कर", "करके", "करें", "कीजिए", "दो", "लो", "कि", "सब", "सारा", "पूरा", "कुछ", "हुआ",
            "हुई", "है", "हैं", "या", "नहीं", "और", "क्या", "तो", "में", "का", "की", "के", "को", "से", "बाएं",
            "बाईं", "बायीं", "बायें", "दाएं", "दाईं", "दायीं", "दायें", "लेफ्ट", "राइट", "तरफ", "ओर", "दोनों",
            "टेक्स्ट", "वाला", "जैसा", "देखकर", "कोई", "karo", "kar", "karke", "karein", "karen",
            "kijiye", "do", "lo", "ki", "sab", "saara", "poora", "kuch", "hua", "hui", "hai",
            "hain", "ya", "nahi", "nahin", "aur", "kya", "to", "mein", "me", "ka", "ke", "ko",
            "se", "left", "right", "side", "taraf", "dono", "donon", "text", "wala", "jaisa",
            "dekhkar", "koi", "dayein", "daayein", "bayein", "baayein",
        ],
    },
    Check {
        asks: &[
            "చెక్", "చూడు", "చూడండి", "పోల్చు", "పోల్చి", "సరిచూడు", "check", "choodu", "chudu", "polchu",
            "polchi", "sarichoodu", "verify", "compare", "unda", "unnaya", "ayinda", "ఉందా", "ఉన్నాయా",
            "అయిందా",
        ],
        whether: &[
            "సరిగ్గా", "సరిగా", "కరెక్ట్", "కరెక్ట్గా", "తప్పు", "తప్పులు", "ఒకేలా", "పోల్చు", "పోల్చి", "సరిచూడు", "తేడా",
            "sarigga", "sariga", "correct", "correctga", "tappu", "tappulu", "okela", "teda",
            "polchu", "polchi", "sarichoodu", "same", "verify", "compare",
        ],
        about: &[
            "టైప్", "కాపీ", "విండో", "విండోని", "విండోతో", "విండోలు", "నోట్ప్యాడ్", "type", "typed", "copy", "window",
            "windows", "windowni", "windowtho", "notepad", "typing",
        ],
        others: &[
            "చెయ్యి", "చేయి", "చేయండి", "చేసి", "అంతా", "అన్నీ", "మొత్తం", "అయిందా", "అయ్యిందా", "అయిందో", "లేదో", "లేదా",
            "ఉందా", "ఉన్నాయా", "ఉందో", "కుడి", "ఎడమ", "లెఫ్ట్", "రైట్", "వైపు", "రెండు", "టెక్స్ట్", "చూసి", "మరియు",
            "గా", "ఏమైనా", "ఉన్న", "cheyyi", "cheyi", "chey", "cheyandi", "chesi", "antha", "anni",
            "mottam", "ayinda", "ayyinda", "ayindo", "ayyayo", "ayyaya", "ledo", "leda", "unda",
            "unnaya", "undo", "kudi", "edama", "left", "right", "side", "vaipu", "rendu", "text",
            "choosi", "chusi", "ga", "emaina", "unna",
        ],
    },
];

/// Words that only ask, where the others say to check.
const QUESTIONS: &[&str] = &["kya", "क्या", "unda", "unnaya", "ayinda", "ఉందా", "ఉన్నాయా", "అయిందా"];
const TYPING: &[&str] =
    &["typed", "types", "typing", "copied", "copy", "टाइप", "टाइपिंग", "कॉपी", "టైప్", "టైపింగ్", "కాపీ"];
/// "Is the left window the same as the right one" is about both windows.
const COMPARED: [&str; 4] = ["same", "match", "matches", "different"];

/// The side with the text that was typed from, if the request is to check the typing.
pub fn parse_check(text: &str) -> Option<Side> {
    let text = crate::indic::plain(text);
    let words: Vec<_> = text.split(' ').collect();
    if words.len() > 30 {
        return None;
    }
    let is = |list: &[&str], word: &str| list.iter().any(|w| crate::indic::plain(w) == word);
    let has = |list: &[&str]| words.iter().any(|word| is(list, word));
    if is(CHECK_IT, &text) {
        return Some(Side::Right);
    }
    // "Check what you typed" is enough, but "is typing work" asks something else.
    let typing = matches!(words[0], "check" | "recheck" | "verify" | "double" | "double-check")
        && has(&["typed", "types", "typing", "copied"]);
    // "Make both sides the same" and "double the typing" ask for a change.
    let next = words.get(1).copied().unwrap_or_default();
    let wishes = words[0] == "make" && next != "sure" || words[0] == "double" && next != "check";
    // "Windows" alone may be the system.
    let system = words.iter().enumerate().any(|(at, word)| {
        *word == "windows" && (at == 0 || !["the", "both", "two"].contains(&words[at - 1]))
    });
    let checks = CHECKS.iter().enumerate().any(|(number, check)| {
        let known = [check.asks, check.whether, check.about, check.others];
        let begins = number > 0
            || is(check.asks, words[0])
            || matches!(words[0], "look" | "see") && has(check.asks);
        let sides = [&["left", "ఎడమ", "edama"][..], &["right", "కుడి", "kudi"]];
        // "Kya window sahi hai" and "is the type correct" may be about anything.
        let only_asks = words[0] == "is"
            || number > 0 && !words.iter().any(|word| is(check.asks, word) && !is(QUESTIONS, word));
        let names_typing = has(TYPING) || !["is", "are"].contains(&words[0]) && has(&["type"]);
        let names_typing = names_typing || number == 0 && words[0] == "is" && has(&COMPARED);
        begins
            && has(check.asks)
            && (has(check.whether) || number == 0 && typing)
            && !(number == 0 && (system || wishes))
            && (names_typing || !only_asks)
            && (has(check.about) || sides.iter().all(|side| has(side)))
            && words.iter().all(|word| known.iter().any(|list| is(list, word)))
    });
    // For two text windows the side makes no difference, and a window that only shows a
    // picture is always the one that was typed from.
    let left = ["at the left", "against the left", "with the left", "from the left"];
    let side = if left.iter().any(|part| text.contains(part)) { Side::Left } else { Side::Right };
    checks.then_some(side)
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
            ("see the right side and type it fast on the left side", Side::Right),
            ("look at the right window and type it in the left notepad", Side::Right),
            ("read the left screen and copy it to the right notepad++", Side::Left),
            ("type what's on the right side", Side::Right),
            ("type the right side in the left notepad plus plus fast", Side::Right),
            ("right side dekho aur left side mein type karo", Side::Right),
            ("दाईं तरफ देखकर बाईं तरफ जल्दी टाइप करो", Side::Right),
            ("కుడి వైపు చూసి ఎడమ వైపు త్వరగా టైప్ చేయి", Side::Right),
            ("type in the text from the right window into the left window", Side::Right),
            ("type in the text on the right to the left", Side::Right),
            ("write in the text from the left window to the right window", Side::Left),
            ("type the text of the right window in the left window", Side::Right),
            ("type the text on the right in the left", Side::Right),
            ("right window ka text left window mein type kijiye", Side::Right),
            ("दाईं विंडो का टेक्स्ट बाईं विंडो में टाइप करें", Side::Right),
            ("కుడి విండోలో ఉన్న టెక్స్ట్ ఎడమ విండోలో టైప్ చేయి", Side::Right),
            ("కుడి విండోలోని టెక్స్ట్ ఎడమ విండోలోకి టైప్ చేయి", Side::Right),
            ("కుడివైపు ఉన్న టెక్స్ట్ ఎడమవైపు టైప్ చేయి", Side::Right),
            ("right windowlo unna text left windowlo type cheyyi", Side::Right),
        ] {
            assert_eq!(parse(text), Some(side), "{text}");
        }
    }

    #[test]
    fn goes_on_typing() {
        for text in [
            "Continue typing", "continue the typing", "continue from where you stopped",
            "टाइप करना जारी रखो", "aage type karo", "టైప్ చేయడం కొనసాగించు", "typing konasaginchu",
            "Continue where u stopped", "continue from where u left off", "Go on from there.",
            "जहां रुके थे वहां से जारी रखो", "wahin se jaari rakho", "ఆపిన చోటు నుండి కొనసాగించు",
            "akkadi nundi konasaginchu", "type what u see on the right side into the left side",
        ] {
            assert_eq!(parse(text), Some(Side::Right), "{text}");
        }
        for text in ["continue", "keep going", "continue typing my essay", "resume"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn checks_the_typing() {
        for text in [
            "Look at the right window and check if everything types is correct or not",
            "check if everything typed is correct",
            "check whether the text in the left window is the same as in the right window",
            "check the left window against the right window for mistakes",
            "compare the two windows",
            "compare the left window with the right window",
            "verify what you typed",
            "did you type everything correctly?",
            "is everything typed correctly?",
            "does the left window match the right one?",
            "check that no lines are missing in the left notepad",
            "चेक करो कि सब सही टाइप हुआ है या नहीं",
            "दाईं विंडो देखो और चेक करो कि सब सही है या नहीं",
            "दोनों विंडो मिलाओ",
            "check karo sab sahi type hua hai ya nahi",
            "right window dekho aur check karo sab sahi hai ya nahi",
            "అంతా సరిగ్గా టైప్ అయిందా చెక్ చెయ్యి",
            "రెండు విండోలు పోల్చు",
            "antha correct ga type ayinda check cheyyi",
            "right window choosi anni sarigga type ayyaya ledo check cheyyi",
            "check if everything is correct",
            "is everything correct?",
            "make sure everything is typed correctly",
            "double check the typing",
            "check the typing for typos",
            "check your work",
            "did you miss any lines?",
            "check whether both are same",
            "sab sahi hai kya check karo",
            "sab sahi type hua kya",
            "type sahi hua kya",
            "anni correct ga unnaya check cheyyi",
            "typing correct ga unda",
        ] {
            assert_eq!(parse_check(text), Some(Side::Right), "{text}");
            assert_eq!(parse(text), None, "{text}");
        }
        assert_eq!(parse_check("check the right window against the left window"), Some(Side::Left));
    }

    #[test]
    fn other_checks_are_not_about_the_typing() {
        for text in [
            "check", "check the weather", "check windows for errors",
            "check for errors in windows", "is typing work", "are windows the same",
            "is a typed letter different from a page", "make sure", "make both sides the same",
            "make the windows match", "make everything typed correctly",
            "make the left the same as the right", "double the typing", "is the type correct",
            "kya window sahi hai", "window theek hai kya", "notepad correct ga unda",
            "check my email", "check the right window", "check notepad", "is notepad open",
            "is it correct", "is the earth the same as the moon", "compare iPhone and Android",
            "verify my account", "look at the right window", "check if my essay is correct",
            "type everything correctly", "चेक करो", "मौसम देखो", "window dekho", "చెక్ చెయ్యి", "",
        ] {
            assert_eq!(parse_check(text), None, "{text}");
        }
    }

    #[test]
    fn anything_unclear_is_not_a_command() {
        for text in [
            "copy the right window",
            "see the right side",
            "look at the right and the left",
            "read what's on the left",
            "type it into the right window",
            "type the right and the left",
            "copy right to right",
            "write a poem about the right to vote and the left",
            "copy left right",
            "copy from the left to the right to the left",
            "the right window to the left",
            "copy what's on the left from the right",
            "type",
            "",
            "left right karo",
            "type right to left",
            "write text left to right",
            "type it out left to right",
            "write in right to left",
            "write everything that's right and what's left",
            "write the text right to left",
            "type the words left to right",
            "type the text from left to right",
            "text right se left mein likho",
            "दाएं से बाएं टेक्स्ट लिखो",
            "కుడి నుండి ఎడమకి టెక్స్ట్ రాయి",
            "right se left mein likho",
            "కుడి నుండి ఎడమకి రాయి",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    proptest! {
        #[test]
        fn never_panics(text in "((type|copy|left|right|from|to|mein|karo|లో|\\PC{0,4}) ?){0,12}") {
            let _ = (parse(&text), parse_check(&text));
        }
    }
}
