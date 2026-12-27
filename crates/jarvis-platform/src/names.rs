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

/// Whether a window belongs to the app asked for, by its program or its title.
///
/// Titles put the app last, as in "notes.txt - Notepad". A title without that form
/// counts only if it is exactly the name, or for a Store app, whose program is
/// always the same frame host. So a document that mentions an app is not a match.
pub fn owns_window(wanted: &str, title: &str, program: &str) -> bool {
    let wanted = words(wanted);
    if wanted.is_empty() {
        return false;
    }
    if words(program).concat() == wanted.concat() || words(title) == wanted {
        return true;
    }
    let title = title.replace(['–', '—'], "-");
    let app = match title.rsplit_once(" - ") {
        Some((_, app)) => app,
        None if program.eq_ignore_ascii_case("ApplicationFrameHost") => &title,
        None => return false,
    };
    let app = words(app);
    wanted.iter().all(|word| app.contains(word))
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
