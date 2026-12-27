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
pub enum Match {
    One(usize),
    /// Too many to choose from safely.
    Several(Vec<usize>),
    None,
}

/// An exact name wins. Otherwise every word asked for must appear in the name.
pub fn pick(wanted: &str, names: &[String]) -> Match {
    let wanted = words(wanted);
    if wanted.is_empty() {
        return Match::None;
    }
    if let Some(index) = names.iter().position(|name| words(name) == wanted) {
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
            "Google Chrome",
            "Word",
            "WordPad",
            "Visual Studio Code",
            "Visual Studio 2022",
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
            "visual studio code",
            "a - Visual Studio Code [Administrator]",
            "code"
        ));
        assert!(owns_window("teams", "Chat | Microsoft Teams", "ms-teams"));
        assert!(owns_window("powershell", "Administrator: Windows PowerShell", "windowsterminal"));
        assert!(owns_window("calculator", "Calculator", "ApplicationFrameHost"));
        assert!(!owns_window("", "Anything", "any"));
    }

    proptest! {
        #[test]
        fn never_panics(wanted in "\\PC{0,30}", title in "\\PC{0,60}") {
            let _ = owns_window(&wanted, &title, &title);
            let _ = pick(&wanted, &[title]);
        }
    }
}
