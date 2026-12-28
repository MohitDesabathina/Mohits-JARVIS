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
    const SECRETS: [&str; 18] = [
        "password", "passcode", "passwort", "passphrase", "pin", "cvv", "cvc", "otp", "ssn",
        "security code", "card number", "verification code", "one-time code", "social security",
        "aadhaar", "account number", "पासवर्ड", "పాస్‌వర్డ్",
    ];
    let name = plain(name).replace(['-', '_', '(', ')', '/', ','], " ");
    let name = format!(" {} ", name.split_whitespace().collect::<Vec<_>>().join(" "));
    SECRETS.iter().any(|secret| name.contains(&format!(" {} ", secret.replace('-', " "))))
}

/// Programs that JARVIS never operates: they hold secrets, guard the computer, or would run
/// whatever is typed.
pub fn is_off_limits(program: &str) -> bool {
    const PROGRAMS: [&str; 20] = [
        "windowsterminal", "openconsole", "conhost", "cmd", "powershell", "pwsh", "powershell_ise",
        "bash", "wsl", "mintty", "regedit", "1password", "bitwarden", "keepass", "keepassxc",
        "lastpass", "dashlane", "credentialuibroker", "consent", "securityhealthhost",
    ];
    program.is_empty() || PROGRAMS.contains(&program)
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
    fn terminals_and_unknown_programs_are_off_limits() {
        assert!(is_off_limits("cmd") && is_off_limits("windowsterminal") && is_off_limits(""));
        assert!(!is_off_limits("notepad"));
    }
}
