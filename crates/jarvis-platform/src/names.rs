//! Matches what a person calls an app to what the system calls it.
#![cfg_attr(not(windows), allow(dead_code))]

fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric() && c != '+' && c != '#')
        .filter(|word| !word.is_empty())
        .map(Into::into)
        .collect()
}

#[derive(Debug, PartialEq)]
enum Match {
    One(usize),
    /// Too many to choose from safely.
    Several(Vec<usize>),
    None,
}

/// Letters from both Indian scripts as rough English ones: क्रोम and క్రోమ్ are "krom".
fn in_latin(c: char) -> Option<&'static str> {
    // The two blocks list the same sounds in the same order.
    let offset = match c {
        '\u{0900}'..='\u{097F}' => c as u32 - 0x0900,
        '\u{0C00}'..='\u{0C7F}' => c as u32 - 0x0C00,
        _ => return None,
    };
    Some(match offset {
        0x01 | 0x02 => "n",
        0x15 | 0x16 => "k",
        0x17 | 0x18 => "g",
        0x1A | 0x1B => "k", // "ch", which English also writes for "k".
        0x1C | 0x1D => "j",
        0x1F | 0x20 | 0x24 | 0x25 => "t",
        0x21 | 0x22 | 0x26 | 0x27 => "d",
        0x19 | 0x1E | 0x23 | 0x28 => "n",
        0x2A => "p",
        0x2B => "f",
        0x2C | 0x2D => "b",
        0x2E => "m",
        0x30 | 0x31 => "r",
        0x32 | 0x33 => "l",
        0x35 => "v",
        0x36..=0x38 => "s",
        _ => "", // Vowels, and "h" and "y", which are often silent.
    })
}

/// The letters a word sounds like, so "krome" is "chrome" and "exel" is "excel".
fn simple(word: &str) -> String {
    let mut word: String = word.to_lowercase();
    for (from, to) in [
        ("ch", "k"),
        ("ph", "f"),
        ("ck", "k"),
        ("sh", "s"),
        ("ce", "se"),
        ("ci", "si"),
        ("cy", "sy"),
        ("c", "k"),
        ("q", "k"),
        ("x", "ks"),
        ("z", "s"),
        ("w", "v"),
    ] {
        word = word.replace(from, to);
    }
    let mut out = String::new();
    for c in word.trim_end_matches('e').chars() {
        if !out.ends_with(c) {
            out.push(c);
        }
    }
    out
}

/// The consonants of a word as they sound. The two Indian scripts write English names
/// with many different vowels.
fn sound(word: &str) -> String {
    let mut out = String::new();
    for c in simple(word).chars() {
        let sound = match c {
            'a' | 'e' | 'i' | 'o' | 'u' | 'h' | 'y' => continue,
            _ => in_latin(c).map_or_else(|| c.to_string(), Into::into),
        };
        if !sound.is_empty() && !out.ends_with(&sound) {
            out += &sound;
        }
    }
    out
}

/// Whether two spellings are the same or, in a long name, one letter apart.
fn alike(a: &str, b: &str) -> bool {
    let (a, b): (Vec<_>, Vec<_>) = (a.chars().collect(), b.chars().collect());
    let same = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let (a, b) = (&a[same..], &b[same..]);
    let end = a.iter().rev().zip(b.iter().rev()).take_while(|(a, b)| a == b).count();
    let most = usize::from(same + end >= 5);
    a.len().max(b.len()) - end <= most
}

/// Names too short to know by their consonants.
const SHORT: &[(&str, &[&str])] = &[
    ("zoom", &["जूम", "ज़ूम", "జూమ్"]),
    ("edge", &["एज", "ఎడ్జ్"]),
    ("vlc", &["वीएलसी", "వీఎల్సీ", "వీఎల్‌సీ"]),
    ("mail", &["मेल", "మెయిల్"]),
    ("youtube", &["यूट्यूब", "यूटूब", "యూట్యూబ్", "you tube"]),
    ("gmail", &["जीमेल", "జీమెయిల్", "జీమెయిల్‌"]),
    ("google", &["गूगल", "గూగుల్"]),
    ("facebook", &["फेसबुक", "ఫేస్బుక్", "ఫేస్‌బుక్"]),
    ("instagram", &["इंस्टाग्राम", "ఇన్స్టాగ్రామ్", "ఇన్‌స్టాగ్రామ్"]),
    ("whatsapp", &["व्हाट्सएप", "व्हाट्सऐप", "वॉट्सऐप", "వాట్సాప్", "whats app"]),
    ("netflix", &["नेटफ्लिक्स", "నెట్ఫ్లిక్స్", "నెట్‌ఫ్లిక్స్"]),
];

fn full_name(spoken: &str) -> String {
    let spoken = spoken.trim().to_lowercase();
    let known = SHORT.iter().find(|(_, names)| names.contains(&spoken.as_str()));
    known.map_or(spoken, |(name, _)| (*name).into())
}

/// Well-known sites that people open by name, for when no app has it.
fn site(name: &str) -> Option<(&'static str, &'static str)> {
    let sites = [
        ("YouTube", "https://www.youtube.com/"),
        ("Gmail", "https://mail.google.com/"),
        ("Google", "https://www.google.com/"),
        ("Google Maps", "https://www.google.com/maps"),
        ("Facebook", "https://www.facebook.com/"),
        ("Instagram", "https://www.instagram.com/"),
        ("WhatsApp", "https://web.whatsapp.com/"),
        ("Netflix", "https://www.netflix.com/"),
        ("Amazon", "https://www.amazon.com/"),
        ("LinkedIn", "https://www.linkedin.com/"),
        ("GitHub", "https://github.com/"),
        ("Spotify", "https://open.spotify.com/"),
        ("ChatGPT", "https://chatgpt.com/"),
        ("Claude", "https://claude.ai/"),
    ];
    let name = full_name(name);
    sites.into_iter().find(|(site, _)| site.to_lowercase() == name)
}

/// What to open. An app's own name comes first, then a site's, then a part of a name,
/// so "Google Maps" isn't Windows' Maps, and "YouTube" isn't YouTube Music.
pub enum Target {
    App(usize),
    Site(&'static str, &'static str),
    Several(Vec<usize>),
    None,
}

pub fn target(wanted: &str, names: &[String]) -> Target {
    let wanted = full_name(wanted);
    if let Some(index) = names.iter().position(|name| words(name) == words(&wanted)) {
        return Target::App(index);
    }
    if let Some((name, address)) = site(&wanted) {
        return Target::Site(name, address);
    }
    match pick(&wanted, names) {
        Match::One(index) => Target::App(index),
        Match::Several(found) => Target::Several(found),
        Match::None => closest(&wanted, names).map_or(Target::None, Target::App),
    }
}

/// The name that a spoken or misspelled one most likely means, if only one does.
fn closest(wanted: &str, names: &[String]) -> Option<usize> {
    let wanted = full_name(wanted);
    let wanted = wanted.as_str();
    match pick(wanted, names) {
        Match::One(index) => return Some(index),
        Match::Several(_) => return None, // The person has to choose.
        Match::None => {}
    }
    let only = |fits: &dyn Fn(&str) -> bool| {
        let removes = |name: &str| words(name).iter().any(|word| word == "uninstall");
        let mut found = names.iter().enumerate().filter(|(_, name)| !removes(name) && fits(name));
        found.next().filter(|_| found.next().is_none()).map(|(index, _)| index)
    };
    // "note pad" is "Notepad".
    let joined = words(wanted).concat();
    if let Some(index) = only(&|name| app_words(name).concat() == joined) {
        return Some(index);
    }
    let spoken = spoken_words(wanted);
    if spoken.iter().all(|word| word.is_ascii()) {
        let wanted: String = spoken.iter().map(|word| simple(word)).collect();
        if wanted.len() < 3 {
            return None; // Too little to tell names apart.
        }
        let whole = |name: &str| app_words(name).iter().map(|w| simple(w)).collect::<String>();
        return only(&|name| whole(name) == wanted)
            .or_else(|| only(&|name| alike(&whole(name), &wanted)));
    }
    let wanted: String = spoken.iter().map(|word| sound(word)).collect();
    if wanted.chars().count() < 3 {
        return None;
    }
    let whole = |name: &str| app_words(name).iter().map(|word| sound(word)).collect::<String>();
    only(&|name| whole(name) == wanted)
        .or_else(|| only(&|name| words(name).iter().any(|word| sound(word) == wanted)))
}

/// Words in any script. Vowel signs aren't letters, so [`words`] would split on them.
fn spoken_words(text: &str) -> Vec<String> {
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(Into::into).collect();
    let maker = ["google", "microsoft", "गूगल", "माइक्रोसॉफ्ट", "గూగుల్", "మైక్రోసాఫ్ట్"];
    let rest = usize::from(words.len() > 1 && maker.contains(&words[0].as_str()));
    words[rest..].to_vec()
}

/// An app's own name wins. Otherwise every word asked for must appear in the name.
fn pick(wanted: &str, names: &[String]) -> Match {
    let wanted = words(wanted);
    if wanted.is_empty() {
        return Match::None;
    }
    let own = |name: &String| words(name) == wanted;
    let without_maker = |name: &String| app_words(name) == wanted;
    if let Some(index) = names.iter().position(own).or_else(|| names.iter().position(without_maker))
    {
        return Match::One(index);
    }
    let matching: Vec<_> = names
        .iter()
        .enumerate()
        .filter(|(_, name)| {
            let name = words(name);
            wanted.iter().all(|word| name.contains(word))
                && !name.iter().any(|word| word == "uninstall")
        })
        .map(|(index, _)| index)
        .collect();
    match matching.as_slice() {
        [] => Match::None,
        [index] => Match::One(*index),
        _ => Match::Several(matching),
    }
}

/// The words of an app's name without its maker, so "chrome" is "Google Chrome".
fn app_words(name: &str) -> Vec<String> {
    let mut words = words(name);
    let maker = ["google", "microsoft", "mozilla", "windows"];
    if words.len() > 1 && maker.contains(&words[0].as_str()) {
        words.remove(0);
    }
    words
}

/// Whether a window belongs to the app asked for, by its program or its title.
///
/// Titles put the app last, as in "notes.txt - Notepad". That last part, or a title
/// with no parts, must be the app's whole name. So "Visual Studio Code" is not
/// "Visual Studio", and a document that mentions an app is not a match.
pub fn owns_window(wanted: &str, title: &str, program: &str) -> bool {
    // Apps whose windows and programs go by another name.
    let program_of = [("outlook (classic)", "outlook"), ("terminal", "windowsterminal")];
    if program_of.iter().any(|(app, file)| wanted.eq_ignore_ascii_case(app) && program == *file) {
        return true;
    }
    let folders = ["downloads", "documents", "desktop", "pictures", "music", "videos"];
    if program == "explorer" && folders.contains(&wanted.to_lowercase().as_str()) {
        return title.split(" - ").next().is_some_and(|name| name.eq_ignore_ascii_case(wanted));
    }
    let wanted = app_words(wanted);
    if wanted.is_empty() {
        return false;
    }
    let title = title.strip_prefix("Administrator: ").unwrap_or(title);
    let title = title.replace(['–', '—', '|'], "-");
    let app = title.rsplit_once(" - ").map_or(title.as_str(), |(_, app)| app);
    // Such as "Visual Studio Code [Administrator]" or "Reader (64-bit)".
    let app = app.split(['[', '(']).next().unwrap_or(app);
    words(program).concat() == wanted.concat() || app_words(app) == wanted
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn apps() -> Vec<String> {
        [
            "Google Chrome", "Word", "WordPad", "Visual Studio Code", "Visual Studio 2022",
            "Notepad++",
        ]
        .map(Into::into)
        .into()
    }

    #[test]
    fn picks_an_app_or_says_why_not() {
        for (wanted, expected) in [
            ("chrome", Match::One(0)),
            ("GOOGLE CHROME", Match::One(0)),
            ("word", Match::One(1)),
            ("visual studio", Match::Several(vec![3, 4])),
            ("visual studio code", Match::One(3)),
            ("notepad", Match::None),
            ("notepad++", Match::One(5)),
            ("...", Match::None),
        ] {
            assert_eq!(pick(wanted, &apps()), expected, "{wanted}");
        }
    }

    #[test]
    fn a_name_is_known_by_its_sound() {
        let find = |wanted| closest(wanted, &apps()).map(|index| apps()[index].clone());
        for (wanted, expected) in [
            ("क्रोम", Some("Google Chrome")),
            ("गूगल क्रोम", Some("Google Chrome")),
            ("క్రోమ్", Some("Google Chrome")),
            ("krome", Some("Google Chrome")),
            ("नोटपैड", None), // Only Notepad++ is installed, and its name has more to it.
            ("वर्डपैड", Some("WordPad")),
            ("word pad", Some("WordPad")),
            ("visual studio", None),
            ("curtain", None),
            ("the", None),
            ("ab", None),
        ] {
            assert_eq!(find(wanted).as_deref(), expected, "{wanted}");
        }
    }

    #[test]
    fn a_word_that_only_resembles_an_app_is_not_it() {
        let names: Vec<String> = [
            "Google Chrome", "Paint", "Microsoft Teams", "Word", "Clock", "Excel", "Spotify",
            "Solitaire & Casual Games", "Uninstall Brave", "Notepad",
        ]
        .map(Into::into)
        .into();
        let find = |wanted| closest(wanted, &names).map(|index| names[index].as_str());
        for wanted in [
            "point", "crime", "karma", "cream", "times", "thames", "weird", "click", "axle",
            "bravo", "ब्रेव",
        ] {
            assert_eq!(find(wanted), None, "{wanted}");
        }
        for (wanted, expected) in [
            ("एक्सेल", "Excel"),
            ("ఎక్సెల్", "Excel"),
            ("exel", "Excel"),
            ("krome", "Google Chrome"),
            ("spotfy", "Spotify"),
            ("noteped", "Notepad"),
            ("note pad", "Notepad"),
        ] {
            assert_eq!(find(wanted), Some(expected), "{wanted}");
        }
    }

    #[test]
    fn a_site_opens_only_by_its_name() {
        let find = |name| site(name).map(|(name, _)| name);
        assert_eq!(find("YouTube"), Some("YouTube"));
        assert_eq!(find("यूट्यूब"), Some("YouTube"));
        assert_eq!(find("వాట్సాప్"), Some("WhatsApp"));
        assert_eq!(find("tube"), None);
        let names = ["Maps", "YouTube Music", "Google Chrome", "Google Docs", "ChatGPT"];
        let names = names.map(String::from);
        for wanted in ["google", "Google Maps", "youtube", "claude"] {
            assert!(matches!(target(wanted, &names), Target::Site(..)), "{wanted}");
        }
        assert!(matches!(target("ChatGPT", &names), Target::App(4)));
        assert!(matches!(target("chrome", &names), Target::App(2)));
        assert_eq!(closest("ज़ूम", &["Zoom Workplace".into(), "Word".into()]), Some(0));
    }

    #[test]
    fn a_title_that_mentions_an_app_is_not_that_app() {
        assert!(owns_window("notepad", "notes.txt - Notepad", "Notepad"));
        assert!(owns_window("google chrome", "News – Google Chrome", "chrome"));
        assert!(owns_window("chrome", "News - Google Chrome", "chrome"));
        assert!(!owns_window("notepad", "Notepad tips - Google Chrome", "chrome"));
        assert!(!owns_window("chrome", "Chrome rollout checklist", "slack"));
        assert!(!owns_window("chrome", "Migration - Chrome rollout", "slack"));
        assert!(!owns_window("visual studio", "main.rs - Visual Studio Code", "code"));
        assert!(owns_window("visual studio code", "main.rs - Visual Studio Code", "code"));
        assert!(owns_window(
            "visual studio code", "a - Visual Studio Code [Administrator]", "code"
        ));
        assert!(owns_window("teams", "Chat | Microsoft Teams", "ms-teams"));
        assert!(owns_window("powershell", "Administrator: Windows PowerShell", "windowsterminal"));
        assert!(owns_window("calculator", "Calculator", "ApplicationFrameHost"));
        assert!(owns_window("Outlook (classic)", "Inbox - Mohit - Outlook", "outlook"));
        assert!(!owns_window("Outlook (classic)", "Mail - Mohit - Outlook", "olk"));
        assert!(owns_window("Terminal", "C:\\Users", "windowsterminal"));
        assert!(owns_window("Downloads", "Downloads - File Explorer", "explorer"));
        assert!(!owns_window("Downloads", "Work - File Explorer", "explorer"));
        assert!(!owns_window("", "Anything", "any"));
    }

    proptest! {
        #[test]
        fn never_panics(wanted in "\\PC{0,30}", title in "\\PC{0,60}") {
            let _ = owns_window(&wanted, &title, &title);
            let _ = closest(&wanted, &[title]);
        }
    }
}
