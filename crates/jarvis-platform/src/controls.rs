//! Which button, field or app a request may touch. Pure rules, so every system tests them.
#![cfg_attr(not(windows), allow(dead_code))]

use jarvis_core::engine::plain_title;

/// A name without what only marks it: "&Save As..." is "save as".
fn plain(name: &str) -> String {
    let name = name.replace('&', "").replace('\u{2026}', "...").to_lowercase();
    // Windows adds the shortcut after a tab, as in "Save\tCtrl+S".
    let name = name.split('\t').next().unwrap_or_default();
    let name = name.trim().trim_end_matches(['.', ':', '*', ' ']);
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The one control with exactly this name. The person approved a name, so "Save and send"
/// is no answer to "Save".
pub fn pick(wanted: &str, names: &[String]) -> Result<usize, String> {
    let wanted = plain(wanted);
    let same: Vec<_> = (0..names.len()).filter(|i| plain(&names[*i]) == wanted).collect();
    match same[..] {
        [index] => Ok(index),
        [] => {
            let words: Vec<_> = wanted.split(' ').collect();
            let mut near: Vec<_> = names
                .iter()
                .filter(|name| {
                    let name = plain(name);
                    words.iter().any(|word| name.split(' ').any(|each| each == *word))
                })
                .map(|name| format!("\"{}\"", plain_title(name)))
                .collect();
            near.dedup();
            near.truncate(6);
            Err(if near.is_empty() {
                format!("I can't find \"{wanted}\" there.")
            } else {
                format!("I can't find \"{wanted}\" there. There is {}.", near.join(", "))
            })
        }
        _ => Err(format!(
            "{} things there are called \"{wanted}\", so I left them alone.",
            same.len()
        )),
    }
}

/// Fields that hold secrets, even where the app forgot to mark them.
pub fn is_secret(name: &str) -> bool {
    const SECRETS: [&str; 26] = [
        "password", "passcode", "passwort", "passphrase", "pin", "cvv", "cvc", "otp", "ssn",
        "security code", "card number", "verification code", "one-time code", "social security",
        "aadhaar", "account number", "पासवर्ड", "పాస్‌వర్డ్", "పాస్వర్డ్", "पिन", "ओटीपी", "ఓటీపీ", "api key",
        "token", "secret", "cvv2",
    ];
    let name = plain(name).replace(['-', '_', '(', ')', '/', ','], " ");
    let name = format!(" {} ", name.split_whitespace().collect::<Vec<_>>().join(" "));
    SECRETS.iter().any(|secret| name.contains(&format!(" {} ", secret.replace('-', " "))))
}

/// Programs that JARVIS never operates: they hold secrets, guard the computer, or would run
/// whatever is typed.
pub fn is_off_limits(program: &str) -> bool {
    const PROGRAMS: [&str; 30] = [
        "windowsterminal", "openconsole", "conhost", "cmd", "powershell", "pwsh", "powershell_ise",
        "bash", "wsl", "mintty", "regedit", "1password", "bitwarden", "keepass", "keepassxc",
        "lastpass", "dashlane", "credentialuibroker", "consent", "securityhealthhost", "putty",
        "alacritty", "wezterm gui", "conemu64", "tabby", "proton pass", "protonpass", "enpass",
        "nordpass", "roboform",
    ];
    program.is_empty() || PROGRAMS.contains(&program.replace('-', " ").as_str())
}

/// More than this is a text of its own, not the value of a field.
const LONGEST_VALUE: usize = 200;

/// Whether a field that holds `text` may be filled in. Several lines or a long text are a
/// document, which is never written over.
pub fn may_write(text: &str, replaces: bool) -> Result<(), String> {
    if text.trim().is_empty() {
        Ok(())
    } else if !replaces {
        Err("That field already has text. To write over it, say \"replace the text in the City \
             field in Excel with Delhi\", with your own names."
            .into())
    } else if text.chars().count() > LONGEST_VALUE
        || text.trim().contains(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    {
        Err("That field holds several lines or a long text, and I don't write over those.".into())
    } else {
        Ok(())
    }
}

/// Whether what shows is different. `None` if one of the two looks failed.
pub fn has_changed<T: PartialEq>(before: Option<&T>, after: Option<&T>) -> Option<bool> {
    Some(before? != after?)
}

/// What a scroll did, from the position in percent before and after it.
pub fn scrolled(app: &str, before: Option<f64>, after: Option<f64>, down: bool) -> String {
    let (Some(before), Some(after)) = (before, after) else {
        return format!("I scrolled in {app}, but it doesn't say whether it moved.");
    };
    let moved = if down { after - before } else { before - after };
    let (way, end) = if down { ("down", "end") } else { ("up", "top") };
    if moved > 0.0 {
        format!("I scrolled {way} in {app}.")
    } else if if down { after > 99.0 } else { after < 1.0 } {
        format!("{app} is already at the {end}.")
    } else {
        format!("I tried to scroll {way} in {app}, but it didn't move.")
    }
}

/// Why JARVIS may not use a window that shows these web pages. A side panel counts too.
pub fn refused_pages(addresses: &[String], is_browser: bool) -> Option<&'static str> {
    if addresses.iter().any(|address| crate::retype::is_assistant_page(address)) {
        return Some("I don't use ChatGPT and Claude for you, only open them.");
    }
    let is_unknown = is_browser && addresses.is_empty() || addresses.iter().any(String::is_empty);
    is_unknown.then_some("That window doesn't say which page it shows, so I left it alone.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_name_counts() {
        let names = ["&Save", "Save and send", "Save As\u{2026}\tCtrl+S", "OK", "ok", "Delete"]
            .map(String::from);
        assert_eq!(pick("save", &names), Ok(0));
        assert_eq!(pick("Save as", &names), Ok(2));
        assert_eq!(pick("delete", &names), Ok(5));
        assert!(pick("ok", &names).is_err_and(|why| why.starts_with("2 things")));
        assert!(pick("send", &names).is_err_and(|why| why.contains("\"Save and send\"")));
        assert!(pick("cancel", &names).is_err_and(|why| !why.contains("There is")));
        assert!(pick("", &names).is_err());
    }

    #[test]
    fn secrets_are_known_by_name() {
        for name in ["Password", "Enter PIN:", "One-time code", "card number *", "CVV"] {
            assert!(is_secret(name), "{name}");
        }
        for name in ["Pinned notes", "Search", "Name", "Spinner"] {
            assert!(!is_secret(name), "{name}");
        }
    }

    #[test]
    fn only_one_line_is_written_over_and_only_when_asked() {
        assert!(may_write(" \r\n", false).is_ok() && may_write("Pune", true).is_ok());
        assert!(may_write("Pune", false).is_err_and(|why| why.contains("already has text")));
        assert!(may_write("one\rtwo", true).is_err() && may_write("one\ntwo", true).is_err());
        assert!(may_write("a\u{2028}b", true).is_err());
        assert!(may_write(&"word ".repeat(20_000), true).is_err(), "a note of one paragraph");
    }

    #[test]
    fn terminals_and_unknown_programs_are_off_limits() {
        assert!(is_off_limits("cmd") && is_off_limits("windowsterminal") && is_off_limits(""));
        assert!(!is_off_limits("notepad"));
    }

    #[test]
    fn it_only_claims_what_it_saw() {
        assert_eq!(has_changed(Some(&1), Some(&2)), Some(true));
        assert_eq!(has_changed(Some(&1), Some(&1)), Some(false));
        assert_eq!(has_changed(Some(&1), None), None);
        assert_eq!(has_changed(None, Some(&1)), None);
        for (before, after, down, expected) in [
            (Some(0.0), Some(20.0), true, "I scrolled down"),
            (Some(20.0), Some(0.0), false, "I scrolled up"),
            (Some(100.0), Some(100.0), true, "X is already at the end"),
            (Some(0.0), Some(0.0), false, "X is already at the top"),
            (Some(50.0), Some(50.0), true, "I tried"),
            (Some(50.0), Some(40.0), true, "I tried"),
            (Some(50.0), None, true, "I scrolled in X, but"),
        ] {
            let answer = scrolled("X", before, after, down);
            assert!(answer.starts_with(expected), "{answer}");
        }
    }

    #[test]
    fn an_assistant_in_any_part_of_the_window_is_refused() {
        let refused = |pages: &[&str], is_browser| {
            refused_pages(&pages.iter().map(ToString::to_string).collect::<Vec<_>>(), is_browser)
        };
        assert!(refused(&["https://example.com", "https://claude.ai/new"], true).is_some());
        assert!(refused(&["https://chatgpt.com/c/1"], false).is_some());
        assert!(refused(&["https://example.com", ""], true).is_some());
        assert!(refused(&[], true).is_some());
        assert!(refused(&["https://example.com"], true).is_none());
        assert!(refused(&[], false).is_none());
    }
}
