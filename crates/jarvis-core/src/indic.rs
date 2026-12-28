//! Hindi and Telugu requests, in their own scripts or in English letters.
//!
//! Both languages put the verb last, so most patterns match the end of a request:
//! what comes before the verb is what to open, search for or remember.

use jiff::{ToSpan as _, Zoned, civil::Time};

use crate::intent::{Action, Assistant, Intent, Volume, WHEN, names_a_day, remind};

const OPEN: &[&str] = &[
    "खोलो", "खोल दो", "खोल", "खोलना", "खोलिए", "खोल दीजिए", "ओपन करो", "ओपन कर दो", "चालू करो",
    "चला दो", "kholo", "khol do", "kholna", "kholiye", "open karo", "open kar do", "chalu karo",
    "తెరువు", "తెరవండి", "తెరువండి", "తెరిచి పెట్టు", "ఓపెన్ చెయ్యి", "ఓపెన్ చేయి", "ఓపెన్ చేయండి", "ఓపెన్ చెయ్", "teruvu",
    "teravandi", "open cheyyi", "open cheyi", "open chey", "open cheyandi",
];
const CLOSE: &[&str] = &[
    "बंद करो", "बंद कर दो", "बंद करना", "बंद कीजिए", "बंद कर", "बन्द करो", "क्लोज करो", "क्लोज कर दो",
    "band karo", "band kar do", "bandh karo", "close karo", "close kar do", "మూసెయ్యి", "మూసేయి",
    "మూసివేయి", "మూసేయండి", "మూయి", "క్లోజ్ చెయ్యి", "క్లోజ్ చేయి", "క్లోజ్ చేయండి", "museyyi", "museyi", "moosey",
    "close cheyyi", "close cheyi", "close chey", "close cheyandi",
];
/// "Is open" and "can be seen", after the app's name.
const IS_OPEN: &[&str] = &[
    "खुला है", "खुली है", "खुले हैं", "खुला हुआ है", "चल रहा है", "चल रही है", "चालू है", "ओपन है", "दिख रहा है",
    "दिख रही है", "दिखता है", "khula hai", "khuli hai", "khule hain", "chal raha hai",
    "chal rahi hai", "chalu hai", "open hai", "dikh raha hai", "dikh rahi hai", "dikhta hai",
    "ఓపెన్ ఉందా", "ఓపెన్ లో ఉందా", "ఓపెన్‌లో ఉందా", "ఓపెన్ అయి ఉందా", "ఓపెన్ అయ్యి ఉందా", "ఓపెన్ చేసి ఉందా", "ఓపెన్‌గా ఉందా",
    "తెరిచి ఉందా", "నడుస్తోందా", "నడుస్తుందా", "కనిపిస్తోందా", "కనిపిస్తుందా", "కనపడుతోందా", "open unda",
    "open lo unda", "open ayi unda", "open ayyi unda", "open chesi unda", "terichi unda",
    "nadustonda", "nadustunda", "run avutonda", "kanipistonda", "kanipistunda", "kanapadutonda",
];
const WHAT_IS_OPEN: &[&str] = &[
    "क्या खुला है", "क्या क्या खुला है", "क्या-क्या खुला है", "कौन से ऐप खुले हैं", "कौन कौन से ऐप खुले हैं",
    "कौन सी विंडो खुली है", "kya khula hai", "kya kya khula hai", "kaun se app khule hain",
    "kaun kaun se app khule hain", "kaun si app khuli hai", "kaun kaun si app khuli hai",
    "ఏం ఓపెన్ ఉంది", "ఏమి ఓపెన్ ఉంది", "ఏం ఓపెన్ లో ఉంది", "ఏమేం ఓపెన్ ఉన్నాయి", "ఏ యాప్స్ ఓపెన్ లో ఉన్నాయి",
    "ఏ యాప్స్ ఓపెన్ ఉన్నాయి", "ఏ యాప్స్ ఓపెన్ అయి ఉన్నాయి", "ఏ యాప్స్ నడుస్తున్నాయి", "em open undi", "em open lo undi",
    "emem open unnayi", "e apps open lo unnayi", "e apps open unnayi", "ye apps open lo unnayi",
];
/// Only after "on the screen".
const WHAT_IS_THERE: &[&str] = &[
    "क्या है", "क्या क्या है", "क्या दिख रहा है", "क्या दिखता है", "kya hai", "kya kya hai",
    "kya dikh raha hai", "kya dikhta hai", "ఏముంది", "ఏం ఉంది", "ఏమి ఉంది", "ఏమేం ఉన్నాయి", "ఏం ఉన్నాయి",
    "ఏం కనిపిస్తోంది", "emundi", "em undi", "emi undi", "em unnayi", "emem unnayi", "em kanipistondi",
];
const ON_SCREEN: &[&str] = &[
    "स्क्रीन पर", "स्क्रीन पे", "screen par", "screen pe", "screen pr", "స్క్రీన్ మీద", "స్క్రీన్ పై", "స్క్రీన్‌పై",
    "స్క్రీన్ లో", "screen meeda", "screen mida", "screen pai", "screen lo",
];
/// "See my screen", after "my".
const SEE_SCREEN: &[&str] = &[
    "स्क्रीन देखो", "स्क्रीन देखिए", "स्क्रीन देख सकते हो", "स्क्रीन देख सकते हैं", "स्क्रीन देख पा रहे हो",
    "स्क्रीन दिख रही है", "स्क्रीन दिख रहा है", "स्क्रीन दिखती है", "screen dekho", "screen dekh sakte ho",
    "screen dekh sakte hain", "screen dekh pa rahe ho", "screen dikh rahi hai",
    "screen dikh raha hai", "screen dikhti hai", "స్క్రీన్ చూడు", "స్క్రీన్ చూడగలవా", "స్క్రీన్ చూడగలరా",
    "స్క్రీన్ కనిపిస్తోందా", "స్క్రీన్ కనిపిస్తుందా", "స్క్రీన్ చూస్తున్నావా", "screen chudu", "screen choodu",
    "screen chudagalava", "screen choodagalava", "screen chudagalara", "screen kanipistonda",
    "screen kanipistunda", "screen chustunnava",
];
const TYPE: &[&str] = &[
    "टाइप करो", "टाइप कर दो", "टाइप करना", "टाइप कर सकते हो", "टाइप करना शुरू करो", "लिखो", "लिख दो",
    "लिखना शुरू करो", "लिख सकते हो", "type karo", "type kar do", "type kar sakte ho",
    "type karna shuru karo", "likho", "likh do", "likhna shuru karo", "likh sakte ho", "టైప్ చెయ్యి",
    "టైప్ చేయి", "టైప్ చేయండి", "టైప్ చేయగలవా", "టైప్ చెయ్యగలవా", "టైప్ చేయడం మొదలుపెట్టు", "రాయి", "రాయగలవా", "type cheyyi",
    "type cheyi", "type chey", "type cheyagalava", "type cheyyagalava",
    "type cheyadam start cheyyi", "type cheyyadam start cheyyi", "rayi", "raayi",
];
const READ: &[&str] = &[
    "पढ़ो", "पढ़ दो", "पढ़िए", "पढ़ सकते हो", "पढ़ सकते हैं", "padho", "padh do", "padh sakte ho", "చదువు",
    "చదవండి", "చదవగలవా", "chaduvu", "chadavandi", "chadavagalava",
];
const PRESS: &[&str] = &[
    "दबाओ", "दबा दो", "दबाइए", "क्लिक करो", "क्लिक कर दो", "क्लिक कीजिए", "प्रेस करो", "dabao",
    "daba do", "click karo", "click kar do", "press karo", "press kar do", "నొక్కు", "నొక్కండి",
    "క్లిక్ చెయ్యి", "క్లిక్ చేయి", "క్లిక్ చేయండి", "ప్రెస్ చెయ్యి", "nokku", "nokkandi", "click cheyyi", "click cheyi",
    "click chey", "press cheyyi", "press cheyi",
];
const SCROLL: &[&str] = &[
    "स्क्रॉल करो", "स्क्रॉल कर दो", "स्क्रोल करो", "scroll karo", "scroll kar do", "స్క్రోల్ చెయ్యి", "స్క్రోల్ చేయి",
    "స్క్రోల్ చేయండి", "scroll cheyyi", "scroll cheyi", "scroll chey",
];
const DOWNWARDS: &[&str] =
    &["नीचे", "neeche", "niche", "కిందికి", "కిందకి", "కిందకు", "kindiki", "kindaki", "down"];
const UPWARDS: &[&str] = &["ऊपर", "upar", "oopar", "పైకి", "paiki", "up"];
/// "On", after the thing to press.
const ON: &[&str] = &["पर", "par", "pe", "మీద", "పై", "meeda", "pai"];
const BUTTON: &[&str] = &["बटन", "బటన్", "button"];
/// How speech recognition writes the names that most programs show in English. Any other name
/// has to be the one on the screen.
const NAMES: &[(&str, &[&str])] = &[
    ("Save", &["सेव", "సేవ్"]),
    ("OK", &["ओके", "ఓకే", "ఓకె"]),
    ("Cancel", &["कैंसल", "कैंसिल", "క్యాన్సల్", "క్యాన్సిల్"]),
    ("Next", &["नेक्स्ट", "నెక్స్ట్"]),
    ("Back", &["बैक", "బ్యాక్"]),
    ("File", &["फाइल", "फ़ाइल", "ఫైల్"]),
    ("Edit", &["एडिट", "ఎడిట్"]),
    ("Settings", &["सेटिंग्स", "सेटिंग", "సెట్టింగ్స్"]),
];
/// "In", between an app and what to type there.
const INSIDE: &[&str] = &["में", "मे", "पर", "mein", "me", "main", "par", "pe", "లో", "lo"];
/// Whom a request is for, which a question about facts doesn't name.
const YOU_AND_ME: &[&str] = &[
    "तुम", "आप", "तू", "मेरा", "मेरी", "मेरे", "मुझे", "tum", "aap", "mera", "meri", "mere", "mujhe",
    "నువ్వు", "మీరు", "నా", "నాకు", "nuvvu", "meeru", "naa", "na", "naku", "naaku",
];
const GO_TO: &[&str] = &[
    "पर जाओ", "पर वापस जाओ", "को सामने लाओ", "par jao", "pe jao", "par wapas jao", "ko saamne lao",
    "కి వెళ్ళు", "కి వెళ్లు", "కి వెళ్ళండి", "ki vellu", "ki velu", "ki vellandi",
];
const UP: &[&str] = &[
    "बढ़ाओ", "बढ़ा दो", "बढ़ाना", "तेज करो", "तेज कर दो", "badhao", "badha do", "tez karo", "పెంచు",
    "పెంచండి", "పెంచవా", "penchu", "penchandi", "penchava",
];
const DOWN: &[&str] = &[
    "कम करो", "कम कर दो", "घटाओ", "घटा दो", "धीमी करो", "kam karo", "kam kar do", "ghatao",
    "తగ్గించు", "తగ్గించండి", "తగ్గించవా", "తగ్గించెయ్", "tagginchu", "tagginchandi", "tagginchava",
    "taggincheyi",
];
const SET: &[&str] = &[
    "करो", "कर दो", "पर करो", "पर रखो", "karo", "kar do", "par karo", "చెయ్యి", "చేయి", "చేయండి", "పెట్టు",
    "cheyyi", "cheyi", "chey", "pettu",
];
const LOUDNESS: &[&str] = &[
    "आवाज", "आवाज़", "वॉल्यूम", "वोल्यूम", "साउंड", "awaaz", "awaz", "aawaz", "avaaz", "volume", "sound",
    "సౌండ్", "వాల్యూమ్", "వాల్యూం", "శబ్దం",
];
const SEARCH: &[&str] = &[
    "ढूंढो", "ढूंढ दो", "ढूंढना", "खोजो", "सर्च करो", "सर्च कर दो", "dhundo", "dhoondo", "khojo",
    "search karo", "search kar do", "వెతుకు", "వెతకండి", "వెతుకండి", "సెర్చ్ చెయ్యి", "సెర్చ్ చేయి", "vetuku",
    "vethuku", "search cheyyi", "search cheyi", "search chey",
];
const REMIND: &[&str] = &[
    "याद दिलाना", "याद दिलाओ", "याद दिला देना", "याद दिला दो", "याद दिलाइए", "yaad dilana",
    "yaad dilao", "yaad dila dena", "yaad dila do", "yad dilana", "గుర్తు చెయ్యి", "గుర్తు చేయి",
    "గుర్తుచెయ్యి", "గుర్తుచేయి", "గుర్తు చేయండి", "gurthu cheyyi", "gurthu cheyi", "gurthu chey",
    "gurtu cheyyi",
];
const REMEMBER_FIRST: &[&str] = &[
    "याद रखना कि ", "याद रखो कि ", "याद रखना ", "याद रखो ", "yaad rakhna ki ", "yaad rakho ki ",
    "yaad rakhna ", "yaad rakho ",
];
const REMEMBER_LAST: &[&str] = &[
    "याद रखना", "याद रखो", "yaad rakhna", "yaad rakho", "అని గుర్తుపెట్టుకో", "అని గుర్తు పెట్టుకో",
    "గుర్తుపెట్టుకో", "గుర్తు పెట్టుకో", "గుర్తుంచుకో", "ani gurthu pettuko", "gurthu pettuko",
];
const RECALL: &[&str] = &[
    "तुम्हें क्या याद है", "क्या याद है", "tumhe kya yaad hai", "kya yaad hai", "నీకు ఏం గుర్తుంది",
    "నీకు ఏమి గుర్తుంది", "neeku em gurthundi",
];
const TIME: &[&str] = &[
    "कितने बजे हैं", "कितने बजे है", "कितने बजे", "कितना बजा है", "टाइम क्या है", "टाइम क्या हुआ",
    "टाइम क्या हुआ है", "समय क्या है", "समय क्या हुआ है", "kitne baje hain", "kitne baje hai",
    "time kya hua", "time kya hua hai", "time kya hai", "samay kya hai", "టైమ్ ఎంత", "టైం ఎంత",
    "టైమ్ ఎంతయింది", "టైం ఎంతయింది", "టైమ్ ఎంత అయింది", "టైం ఎంత అయింది", "సమయం ఎంత", "time entha", "time enta",
    "time entha ayindi", "time entayindi", "samayam entha",
];
const DATE: &[&str] = &[
    "आज कौन सा दिन है", "आज तारीख क्या है", "आज क्या तारीख है", "aaj kaun sa din hai",
    "aaj tareekh kya hai", "ఈరోజు ఏ రోజు", "ఈ రోజు ఏ రోజు", "ఈరోజు తేదీ ఎంత", "ఈరోజు తేదీ ఏంటి",
    "eeroju e roju",
];
const STOP: &[&str] = &[
    "रुको", "रुक जाओ", "बस", "बस करो", "बंद करो", "band karo", "ruko", "ruk jao", "bas", "bas karo",
    "ఆపు", "ఆపండి", "ఆగు", "చాలు", "aapu", "aagu", "chaalu",
];
const YES: &[&str] = &[
    "हां", "हां जी", "जी हां", "जी", "ठीक है", "कर दो", "haan", "han", "haan ji", "ji haan",
    "theek hai", "kar do", "అవును", "సరే", "చెయ్యి", "avunu", "sare", "cheyyi",
];
const NO: &[&str] = &[
    "नहीं", "नही", "जी नहीं", "नहीं नहीं", "ji nahi", "ji nahin", "nahi nahi", "मत करो", "रहने दो",
    "nahi", "nahin", "mat karo", "rehne do", "వద్దు", "లేదు", "కాదు", "vaddu", "oddu", "ledu",
    "kaadu",
];
/// Words that turn a request into its opposite.
const NOT: &[&str] =
    &["मत", "नहीं", "नही", "ना", "न", "mat", "nahi", "nahin", "na", "వద్దు", "vaddu", "oddu"];
const MUTE: &[&str] = &[
    "म्यूट करो", "म्यूट कर दो", "mute karo", "mute kar do", "మ్యూట్ చెయ్యి", "మ్యూట్ చేయి", "mute cheyyi",
    "mute cheyi", "mute chey",
];
const QUESTION: &[&str] = &[
    "क्या", "कौन", "कब", "कहां", "क्यों", "कैसे", "कितना", "कितने", "कितनी", "कौनसा", "kya", "kaun",
    "kab", "kahan", "kyon", "kyun", "kaise", "kitna", "kitne", "ఏమిటి", "ఏంటి", "ఎవరు", "ఎప్పుడు",
    "ఎక్కడ", "ఎందుకు", "ఎలా", "ఎంత", "ఎన్ని", "enti", "evaru", "eppudu", "ekkada", "enduku", "ela",
    "entha",
];
/// Small words after the object, or before the request, that carry no meaning here.
const PARTICLES: &[&str] = &["को", "ko", "ని", "ను", "ni", "nu"];
const ABOUT: &[&str] = &[
    "के बारे में", "ke baare mein", "ke bare mein", "ke baare me", "గురించి", "gurinchi", "गूगल पर",
    "google par", "google pe", "గూగుల్ లో", "గూగుల్‌లో", "google lo", "इंटरनेट पर",
];
const ASK: &[&str] = &[
    "पूछो", "पूछ लो", "पूछना", "से पूछो", "poocho", "poochho", "pucho", "puchho", "అడుగు", "అడగండి",
    "adugu", "adagandi",
];
const CHATGPT: &[&str] =
    &["chatgpt", "chat gpt", "चैट जीपीटी", "चैटजीपीटी", "चैट जी पी टी", "చాట్ జీపీటీ", "చాట్‌జీపీటీ", "చాట్ జిపిటి"];
const CLAUDE: &[&str] = &["claude", "क्लॉड", "क्लाउड", "क्लोड", "క్లాడ్", "క్లౌడ్"];

/// Spellings that mean the same thing become one: dots under letters, the two
/// nasal signs, joiners, case and closing punctuation.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            '\u{0958}'..='\u{095F}' => out.push(match c {
                '\u{0958}' => 'क',
                '\u{0959}' => 'ख',
                '\u{095A}' => 'ग',
                '\u{095B}' => 'ज',
                '\u{095C}' => 'ड',
                '\u{095D}' => 'ढ',
                '\u{095E}' => 'फ',
                _ => 'य',
            }),
            '\u{093C}' | '\u{200C}' | '\u{200D}' => {}
            '\u{0901}' => out.push('\u{0902}'),
            '।' | '?' | '!' | ',' | '"' => out.push(' '),
            _ => out.push(c),
        }
    }
    let words: Vec<_> = out.split_whitespace().map(|word| word.trim_end_matches('.')).collect();
    words.join(" ")
}

fn is(text: &str, list: &[&str]) -> bool {
    list.iter().any(|phrase| plain(phrase) == text)
}

/// What comes before the longest phrase of `list` that ends `text`.
fn before<'a>(text: &'a str, list: &[&str]) -> Option<&'a str> {
    let ends = |phrase: &&str| {
        let rest = text.strip_suffix(plain(phrase).as_str())?;
        (rest.ends_with(' ') && !rest.trim().is_empty()).then(|| rest.trim())
    };
    list.iter().filter_map(ends).min_by_key(|rest| rest.len())
}

/// "क्या क्रोम खुला है", "chrome open lo unda", "screen par kya hai".
fn look(text: &str) -> Option<Option<String>> {
    let you = ["क्या तुम ", "क्या आप ", "क्या ", "kya tum ", "kya aap ", "kya ", "నువ్వు ", "nuvvu "];
    let whole = text;
    let text = you.iter().find_map(|word| text.strip_prefix(word)).unwrap_or(text);
    let mine = ["मेरी ", "मेरा ", "meri ", "mera ", "నా ", "naa ", "na "];
    let text = mine.iter().find_map(|word| text.strip_prefix(word)).unwrap_or(text);
    if is(text, SEE_SCREEN) || before(text, &["क्या", "kya"]).is_some_and(|t| is(t, SEE_SCREEN))
    {
        return Some(None);
    }
    let text = whole;
    let mine = ["मेरी ", "मेरे ", "meri ", "mere ", "నా ", "naa "];
    let text = mine.iter().find_map(|word| text.strip_prefix(word)).unwrap_or(text);
    let place = ON_SCREEN.iter().find_map(|place| {
        text.strip_prefix(plain(place).as_str()).and_then(|rest| rest.strip_prefix(' '))
    });
    if place.is_some_and(|rest| is(rest, WHAT_IS_THERE)) || is(place.unwrap_or(text), WHAT_IS_OPEN)
    {
        return Some(None);
    }
    let kya = &["क्या", "kya"];
    let text = place.unwrap_or(text);
    let text = before(text, kya).unwrap_or(text);
    let text = text.strip_prefix("क्या ").or(text.strip_prefix("kya ")).unwrap_or(text);
    let name = before(text, IS_OPEN)?;
    // "Chrome screen par dikh raha hai"
    let first = ON_SCREEN.iter().find_map(|place| {
        name.strip_prefix(plain(place).as_str()).and_then(|rest| rest.strip_prefix(' '))
    });
    let name = object(first.or_else(|| before(name, ON_SCREEN)).unwrap_or(name));
    let asks = name.split(' ').any(|word| is(word, QUESTION));
    (name.split(' ').count() <= 3 && !asks).then(|| Some(name.into()))
}

fn object(text: &str) -> &str {
    let text = before(text, PARTICLES).unwrap_or(text);
    // Telugu joins the particle to the word.
    text.strip_suffix("ని").or(text.strip_suffix("ను")).filter(|t| t.len() > 6).unwrap_or(text)
}

fn number(word: &str) -> Option<i64> {
    const WORDS: &[(i64, &[&str])] = &[
        (1, &["एक", "ek", "ఒకటి", "ఒక", "oka", "okati", "one"]),
        (2, &["दो", "do", "రెండు", "rendu", "two"]),
        (3, &["तीन", "teen", "మూడు", "moodu", "three"]),
        (4, &["चार", "char", "chaar", "నాలుగు", "naalugu", "four"]),
        (5, &["पांच", "paanch", "panch", "ఐదు", "aidu", "five"]),
        (6, &["छह", "छः", "छे", "छै", "छ", "chhe", "che", "chah", "ఆరు", "aaru", "aru", "six"]),
        (7, &["सात", "saat", "ఏడు", "edu", "yedu", "seven"]),
        (8, &["आठ", "aath", "ఎనిమిది", "enimidi", "eight"]),
        (9, &["नौ", "nau", "తొమ్మిది", "tommidi", "nine"]),
        (10, &["दस", "das", "పది", "padi", "ten"]),
        (11, &["ग्यारह", "gyarah", "పదకొండు", "padakondu", "eleven"]),
        (12, &["बारह", "barah", "పన్నెండు", "pannendu", "twelve"]),
        (15, &["पंद्रह", "पन्द्रह", "pandrah", "పదిహేను", "padihenu", "fifteen"]),
        (20, &["बीस", "bees", "ఇరవై", "iravai", "twenty"]),
        (25, &["पच्चीस", "pachees"]),
        (30, &["तीस", "tees", "ముప్పై", "muppai", "thirty"]),
        (40, &["चालीस", "chalis", "chaalis", "నలభై", "nalabhai", "forty"]),
        (45, &["पैंतालीस", "paintalis"]),
        (50, &["पचास", "pachas", "pachaas", "యాభై", "yaabhai", "fifty"]),
        (60, &["साठ", "saath", "అరవై", "aravai", "sixty"]),
        (70, &["सत्तर", "sattar", "డెబ్బై", "debbai", "seventy"]),
        (80, &["अस्सी", "assi", "ఎనభై", "enabhai", "eighty"]),
        (90, &["नब्बे", "nabbe", "తొంభై", "tombhai", "ninety"]),
        (13, &["तेरह", "terah", "పదమూడు", "padamoodu", "thirteen"]),
        (14, &["चौदह", "chaudah", "పద్నాలుగు", "పధ్నాలుగు", "padnalugu", "fourteen"]),
        (16, &["सोलह", "solah", "పదహారు", "padaharu", "sixteen"]),
        (17, &["सत्रह", "satrah", "పదిహేడు", "padihedu", "seventeen"]),
        (18, &["अठारह", "अट्ठारह", "atharah", "పద్దెనిమిది", "paddenimidi", "eighteen"]),
        (19, &["उन्नीस", "unnis", "పంతొమ్మిది", "పందొమ్మిది", "pantommidi", "nineteen"]),
        (21, &["इक्कीस"]),
        (22, &["बाईस", "बाइस"]),
        (23, &["तेईस", "तेइस"]),
        (24, &["चौबीस", "chaubis"]),
        (26, &["छब्बीस"]),
        (27, &["सत्ताईस", "सत्ताइस"]),
        (28, &["अट्ठाईस", "अठाईस", "अट्ठाइस"]),
        (29, &["उनतीस"]),
        (35, &["पैंतीस", "paintis"]),
        (36, &["छत्तीस"]),
        (48, &["अड़तालीस"]),
        (55, &["पचपन", "pachpan"]),
        (72, &["बहत्तर"]),
        (100, &["सौ", "sau", "వంద", "vanda", "నూట", "nuta", "noota", "hundred"]),
    ];
    // Hindi and Telugu digits count too.
    let digits: Option<String> = word
        .chars()
        .map(|c| match c {
            '०'..='९' => char::from_digit(c as u32 - '०' as u32, 10),
            '౦'..='౯' => char::from_digit(c as u32 - '౦' as u32, 10),
            _ => c.is_ascii_digit().then_some(c),
        })
        .collect();
    if let Some(value) = digits.and_then(|digits| digits.parse().ok()) {
        return Some(value);
    }
    WORDS.iter().find(|(_, names)| is(word, names)).map(|(value, _)| *value)
}

/// Telugu joins "in" to its units: "10 నిమిషాల్లో" becomes "10 నిమిషాల లో".
fn split_endings(body: &str) -> String {
    let joined = [
        ("ఈ రోజు", "ఈరోజు"),
        ("ee roju", "eeroju"),
        ("నిమిషాల్లో", "నిమిషాల లో"),
        ("నిమిషాలలో", "నిమిషాల లో"),
        ("నిమిషంలో", "నిమిషాల లో"),
        ("nimishallo", "nimishala lo"),
        ("nimishalalo", "nimishala lo"),
        ("గంటల్లో", "గంటల లో"),
        ("గంటలలో", "గంటల లో"),
        ("గంటలో", "గంట లో"),
        ("gantallo", "gantala lo"),
        ("gantalalo", "gantala lo"),
        ("gantalo", "ganta lo"),
    ];
    joined.iter().fold(body.into(), |text: String, (from, to)| text.replace(from, to))
}

/// "ఇరవై ఐదు" becomes "25".
fn join_numbers(words: Vec<&str>) -> Vec<String> {
    let mut joined: Vec<String> = Vec::new();
    let mut tens: Option<i64> = None;
    for word in words {
        let spelled = number(word).filter(|_| !word.starts_with(char::is_numeric));
        if let (Some(tens), Some(ones @ 1..=9)) = (tens, spelled) {
            joined.pop();
            joined.push((tens + ones).to_string());
        } else {
            joined.push(word.into());
        }
        tens = spelled.filter(|value| (20..=90).contains(value) && value % 10 == 0);
    }
    joined
}

const MINUTES: &[&str] =
    &["मिनट", "minute", "minutes", "minat", "నిమిషాల", "నిమిషాలు", "నిమిషం", "nimishala", "nimishalu"];
const HOURS: &[&str] =
    &["घंटे", "घंटा", "घण्टे", "ghante", "ghanta", "గంటల", "గంట", "గంటలు", "gantala", "ganta"];
const CLOCK: &[&str] = &[
    "बजे", "baje", "గంటలకు", "గంటకు", "గంటలకి", "గంటకి", "gantalaku", "gantaku", "gantalaki",
    "gantaki",
];
const AFTER: &[&str] = &[
    "बाद", "में", "baad", "bad", "mein", "me", "తర్వాత", "తరువాత", "లో", "tarvata", "tarwata",
    "taruvata", "lo",
];
/// "Before nine" and "until nine" aren't "at nine".
const BEFORE: &[&str] =
    &["पहले", "pehle", "pahle", "तक", "tak", "ముందు", "mundu", "లోపు", "lopu", "వరకు", "varaku"];

/// Whether a word names a day, a date or a repeat, which can't be set yet.
fn is_another_day(word: &str) -> bool {
    let list = &[
        "परसों", "परसो", "पर्सों", "नरसों", "parson", "parso", "parsoon", "हर", "हरेक", "har", "रोज",
        "roj", "rozaana", "रोजाना", "हमेशा", "roz", "rozana", "rojana", "hamesha", "प्रतिदिन",
        "pratidin", "रोज़", "nela", "सवा", "sava", "पौने", "paune", "दिन", "दिनों", "din", "dino",
        "dinon", "तिथि", "tedi", "मई", "మే", "మేలో", "मर्नाडు", "మర్నాడు", "marnadu", "jumme", "jumma",
        "sombar", "शनिचर", "जुम्मे", "जुमे", "saal", "agle", "agla", "agli", "vacche", "vachche",
        "diwali", "holi", "होली", "tarik", "तारिक", "तारीक", // Quarter hours.
        "sawa", "savva", "sawwa", "सव्वा", "पौन", "paun", "pone", "పావు", "ముప్పావు", "pavu", "paavu",
        "muppavu",
    ];
    // With any ending, such as "in" or "to".
    let starts = [
        "ఎల్లుండి", "ellundi", "రోజు", "రోజూ", "roju", "rojoo", "ప్రతి", "prati", "నెల", "తేదీ", "తారీఖ",
        "వచ్చే", "సంవత్సర", "samvatsar", "ఏడాది", "दिवाली", "दीपावली", "दीवाली", "తర్వాతి", "తరువాతి",
        "तारीख", "tareek", "tarikh", "हफ्त", "haft", "सप्ताह", "महीन", "mahin", "साल", "अगले", "अगला",
        "अगली", "जनवरी", "फरवरी", "मार्च", "अप्रैल", "जून", "जुलाई", "अगस्त", "सितंबर", "सितम्बर", "अक्टूबर",
        "अक्तूबर", "नवंबर", "नवम्बर", "दिसंबर", "दिसम्बर", "జనవరి", "ఫిబ్రవరి", "మార్చి", "ఏప్రిల్", "జూన్", "జులై",
        "జూలై", "ఆగస్ట", "సెప్టెంబ", "అక్టోబ", "నవంబ", "డిసెంబ",
        // English days, as speech recognition writes them.
        "संडे", "सन्डे", "मंडे", "मन्डे", "ट्यूसडे", "ट्यूज़डे", "वेडनेसडे", "वेडनसडे", "वेन्सडे", "थर्सडे", "फ्राइडे",
        "फ्रायडे", "सैटरडे", "सेटरडे", "सटरडे", "डेली", "एवरीडे", "वीक", "नेक्स्ट", "టుమారో", "టుమారో", "సండే",
        "మండే", "ట్యూస్డే", "ట్యూజ్డే", "వెడ్నెస్డే", "వెన్స్డే", "థర్స్డే", "ఫ్రైడే", "సాటర్డే", "శాటర్డే", "డైలీ", "ఎవ్రీడే",
        "వీక్", "నెక్స్ట్",
    ];
    let weekday = |ends: &[&str], stems: &[&str]| {
        ends.iter().any(|end| word.strip_suffix(end).is_some_and(|stem| stems.contains(&stem)))
    };
    is(word, list)
        || starts.iter().any(|start| word.starts_with(plain(start).as_str()))
        || weekday(
            &["वार"],
            &[
                "सोम", "मंगल", "बुध", "गुरु", "गुरू", "बृहस्पति", "वीर", "शुक्र", "शनि", "रवि", "इत", "एत",
            ],
        )
        || weekday(
            &["vaar", "var", "waar", "war"],
            &[
                "som", "mangal", "budh", "guru", "brihaspati", "veer", "shukra", "shukr", "shani",
                "ravi", "it", "aet", "et",
            ],
        )
        // Telugu weekdays and "week" itself, with any ending.
        || !["పరివార", "parivar", "parivaar"].iter().any(|family| word.starts_with(family))
            && ["వారం", "వారము", "వారా", "varam", "vaaram", "varaniki", "vaaraniki"]
                .iter()
                .any(|end| word.contains(end))
}

fn volume(text: &str) -> Option<Volume> {
    if is(text, MUTE) {
        return Some(Volume::Mute);
    }
    let about = |rest: Option<&str>| rest.is_some_and(|rest| is(object(rest), LOUDNESS));
    if about(before(text, UP)) {
        return Some(Volume::Up);
    }
    if about(before(text, DOWN)) {
        return Some(Volume::Down);
    }
    if about(before(text, CLOSE)) {
        return Some(Volume::Mute); // "Volume band karo" is about the sound, not an app.
    }
    if about(before(text, &["चालू करो", "chalu karo", "ఆన్ చెయ్యి", "on karo", "on cheyyi"]))
    {
        return Some(Volume::Unmute);
    }
    let words: Vec<_> = before(text, SET)?.split(' ').collect();
    let (name, level) = words.split_first()?;
    let percent = ["%", "प्रतिशत", "परसेंट", "percent", "శాతం", "పర్సెంట్", "पर", "par", "को", "కి", "ki"];
    let level: Vec<_> = level.iter().filter(|word| !is(word, &percent)).collect();
    let [level] = level[..] else { return None };
    let level = number(level.trim_end_matches('%')).filter(|level| *level <= 100)?;
    is(name, LOUDNESS).then(|| Volume::Set(u8::try_from(level).unwrap_or(100)))
}

fn ask(text: &str) -> Option<Intent> {
    let named = |list: &[&str], assistant| {
        list.iter().find_map(|name| {
            let rest = text.strip_prefix(plain(name).as_str())?.trim_start();
            ["से ", "se ", "को ", "ko ", "ని ", "ni ", "లో ", "lo "]
                .iter()
                .find_map(|particle| rest.strip_prefix(particle))
                .map(|rest| (assistant, rest))
        })
    };
    let (assistant, rest) =
        named(CHATGPT, Assistant::ChatGpt).or_else(|| named(CLAUDE, Assistant::Claude))?;
    // "ChatGPT se X poochho" or "ChatGPT se poochho X".
    let first = ASK.iter().find_map(|verb| rest.strip_prefix(plain(verb).as_str()));
    let question = before(rest, ASK).or(first)?.trim();
    let question =
        question.strip_prefix("कि ").or(question.strip_prefix("ki ")).unwrap_or(question);
    (!question.is_empty())
        .then(|| Intent::Act(Action::Ask { assistant, question: question.into() }))
}

enum Part {
    Morning,
    Noon,
    Evening,
    Night,
}

/// The hour on a 24-hour clock, and whether it falls after midnight.
fn hour(part: &Part, hour: i64) -> Option<(i64, bool)> {
    match (part, hour) {
        (Part::Morning, 1..=11) => Some((hour, false)),
        (Part::Noon | Part::Evening, 12) => Some((12, false)),
        (Part::Noon, 1..=4) | (Part::Evening, 3..=8) | (Part::Night, 7..=11) => {
            Some((hour + 12, false))
        }
        (Part::Night, 12) => Some((0, true)),
        (Part::Night, 1..=4) => Some((hour, true)),
        _ => None,
    }
}

const OF: &[&str] = &["का", "के", "की", "ka", "ke", "ki"];

fn at_word(words: &[String], index: usize, list: &[&str]) -> bool {
    words.get(index).is_some_and(|word| is(word, list))
}

fn part_named(word: &str) -> Option<Part> {
    let parts = [
        (
            Part::Morning,
            &[
                "सुबह", "सवेरे", "subah", "ఉదయం", "పొద్దున", "పొద్దున్న", "పొద్దున్నే", "udayam", "podduna",
                "poddunne",
            ][..],
        ),
        (Part::Noon, &["दोपहर", "dopahar", "dopeher", "మధ్యాహ్నం", "madhyahnam"][..]),
        (Part::Evening, &["शाम", "shaam", "sham", "సాయంత్రం", "sayantram", "saayantram"][..]),
        (Part::Night, &["रात", "raat", "రాత్రి", "raatri", "ratri"][..]),
    ];
    parts.into_iter().find(|(_, names)| is(word, names)).map(|(part, _)| part)
}

/// Takes out "tomorrow" if it says when to remind. In "kal ki meeting" and "kal subah
/// ki flight" it says which one, and stays. Returns where it was.
fn take_tomorrow(words: &mut Vec<String>) -> Option<usize> {
    const TOMORROW: &[&str] = &[
        "कल", "कलको", "kal", "kalko", "రేపు", "రేపే", "రేపటి", "రేపటికి", "repu", "repe", "repati",
        "repatiki", "tomorrow", "टुमारो", "టుమారో",
    ];
    let is_part = |index: usize| words.get(index).is_some_and(|word| part_named(word).is_some());
    let is_time = |index: usize| {
        let is_time = |w: &String| number(w).is_some() || w.contains(':');
        words.get(index).is_some_and(is_time) && at_word(words, index + 1, CLOCK)
    };
    let liye = &["लिए", "liye"];
    let kosam = &["కోసం", "kosam"];
    let says_when = |index: usize| {
        if at_word(words, index + 1, OF) {
            return is_part(index + 2)
                || is_time(index + 2)
                || index == 0 && at_word(words, index + 2, liye);
        }
        if is_part(index + 1) && at_word(words, index + 2, OF) {
            return is_time(index + 3);
        }
        // "రేపటి" is "tomorrow's".
        !at_word(words, index, &["రేపటి", "repati"])
            || is_part(index + 1)
            || index == 0 && at_word(words, index + 1, kosam)
    };
    let found = (0..words.len()).find(|i| at_word(words, *i, TOMORROW) && says_when(*i));
    let index = found?;
    let of = usize::from(at_word(words, index + 1, OF));
    let liye = of & usize::from(at_word(words, index + 2, liye));
    let kosam = usize::from(at_word(words, index + 1, kosam));
    words.drain(index..=index + of + liye + kosam);
    Some(index)
}

/// "शाम 6 बजे माँ को फ़ोन करने की" or "10 minute baad paani peene ki".
fn reminder(body: &str, now: &Zoned) -> Option<Intent> {
    const AND: &[&str] = &["और", "aur", "మరియు", "ani", "and"];
    const LATER: &[&str] =
        &["बाद", "baad", "bad", "తర్వాత", "తరువాత", "tarvata", "tarwata", "taruvata"];
    let mut words = join_numbers(split_endings(body).split(' ').collect());
    // "10 minute ke baad" is "10 minute baad".
    let units = [MINUTES, HOURS].concat();
    let ke = (1..words.len()).find(|index| {
        at_word(&words, index - 1, &units)
            && at_word(&words, *index, OF)
            && at_word(&words, index + 1, LATER)
    });
    if let Some(ke) = ke {
        words.remove(ke);
    }
    // "25 ko" and "31న" are dates.
    let is_date = |index: usize| {
        let joined = ["న", "na"].iter().find_map(|end| words[index].strip_suffix(end));
        joined.is_some_and(|day| day.starts_with(char::is_numeric) && number(day).is_some())
            || number(&words[index]).is_some()
                && at_word(&words, index + 1, &["को", "ko", "న", "na"])
    };
    if (0..words.len()).any(is_date) {
        return None;
    }
    let mut take = |list: &[&str], needs_no_of: bool| {
        let found = (0..words.len()).find(|index| {
            at_word(&words, *index, list) && !(needs_no_of && at_word(&words, index + 1, OF))
        });
        found.map(|index| words.remove(index)).is_some()
    };
    take(&["मुझे", "मुझको", "mujhe", "naaku", "naku", "నాకు"], false);
    let today = take(&["आज", "aaj", "ఈరోజు", "eeroju", "today"], true);
    let tomorrow_at = take_tomorrow(&mut words);
    let tomorrow = tomorrow_at.is_some();
    let mut take = |list: &[&str]| {
        let found = (0..words.len()).find(|index| at_word(&words, *index, list));
        found.map(|index| words.remove(index)).is_some()
    };
    let half = take(&["साढ़े", "साढे", "साड़े", "sadhe", "saadhe", "sade", "saade", "sarhe", "saarhe"]);

    // The part of the day, unless it belongs to something, as in "raat ka khana".
    let part_of_day = |index: usize| {
        let part = part_named(words.get(index)?)?;
        let of = at_word(&words, index + 1, OF);
        let is_time = words.get(index + 2).is_some_and(|w| number(w).is_some() || w.contains(':'));
        (!of || is_time).then_some(part)
    };
    let mut parts = (0..words.len()).filter_map(|i| part_of_day(i).map(|part| (i, part)));
    let part = parts.next();
    if parts.next().is_some() {
        return None; // "Morning and night" would need two.
    }
    drop(parts);
    let part = part.map(|(index, part)| {
        words.remove(index);
        // "raat ko" and "raat ke 9 baje".
        if at_word(&words, index, &["को", "ko", "के", "ke"]) {
            words.remove(index);
        }
        part
    });

    // "May" and "sun" are also words in Hindi typed with English letters.
    let is_number = |index: Option<usize>| {
        index.and_then(|index| words.get(index)).is_some_and(|word| number(word).is_some())
    };
    let english: Vec<_> = (0..words.len())
        .filter(|index| {
            !["may", "sun", "mar", "sat"].contains(&words[*index].as_str())
                || is_number(index.checked_sub(1))
                || is_number(Some(index + 1))
        })
        .map(|index| words[index].as_str())
        .collect();
    // "Mangal ko" is on Tuesday. "Ravi ko" is to Ravi.
    let short = [
        "sat", "sun", "सोम", "मंगल", "बुध", "शुक्र", "शनि", "som", "mangal", "budh", "shukra", "shani",
    ];
    let short_day = (0..words.len())
        .any(|index| at_word(&words, index, &short) && at_word(&words, index + 1, &["को", "ko"]))
        || (0..words.len()).any(|index| {
            at_word(&words, index, &["may", "mar"]) && at_word(&words, index + 1, &["mein", "me"])
        });
    if short_day
        || words.iter().any(|word| is_another_day(word))
        || names_a_day(&english.join(" "))
        || (today && tomorrow)
    {
        return None;
    }

    let has = |index: usize, list: &[&str]| at_word(&words, index, list);
    let count_at = |index: usize| words.get(index).and_then(|word| number(word));
    // How many minutes, how many words say so, and the minutes past a clock's hour.
    let unit = |index: usize| {
        let word = words[index].as_str();
        let one = usize::from(number(word) == Some(1));
        if has(index + one, &["అరగంట", "araganta"]) && has(index + one + 1, AFTER) {
            return Some((30, 2 + one, None));
        }
        // "గంట తర్వాత". After any other word, that word may be a number not known here.
        if index == 0 && has(index, HOURS) && has(index + 1, AFTER) {
            return Some((60, 2, None));
        }
        let part_of_hours = [
            (30, &["आधे", "आधा", "aadhe", "aadha", "adhe", "అర"][..]),
            (90, &["डेढ़", "dedh"][..]),
            (150, &["ढाई", "dhai"][..]),
        ];
        if has(index + 1, HOURS) && has(index + 2, AFTER) {
            let part = part_of_hours.iter().find(|(_, names)| is(word, names));
            if let Some((minutes, _)) = part {
                return Some((*minutes, 3, None));
            }
        }
        if let Some((hour, minute)) = word.split_once(':') {
            let minute = minute.parse::<i8>().ok().filter(|minute| (0..60).contains(minute))?;
            return has(index + 1, CLOCK).then_some((number(hour)?, 2, Some(minute)));
        }
        let count = number(word)?;
        if has(index + 1, CLOCK) {
            return Some((count, 2, Some(0)));
        }
        if has(index + 1, MINUTES) && has(index + 2, AFTER) {
            return Some((count, 3, None));
        }
        // "6 bajkar 30 minute par" and "6 గంటల 30 నిమిషాలకు".
        let past = count_at(index + 2).and_then(|n| i8::try_from(n).ok()).filter(|n| *n < 60);
        if let Some(past) = past
            && has(index + 1, &["बजकर", "bajkar", "bajke", "గంటల", "gantala"])
        {
            if has(index + 3, &["నిమిషాలకు", "నిమిషాలకి", "nimishalaku", "nimishalaki"])
            {
                return Some((count, 4, Some(past)));
            }
            if has(index + 3, MINUTES) && has(index + 4, &["पर", "par", "pe", "में", "mein"])
            {
                return Some((count, 5, Some(past)));
            }
        }
        if !has(index + 1, HOURS) {
            return None;
        }
        if has(index + 2, AFTER) {
            return Some((count.checked_mul(60)?, 3, None));
        }
        let and = usize::from(has(index + 2, AND));
        let more = count_at(index + 2 + and)?;
        let whole = has(index + 3 + and, MINUTES) && has(index + 4 + and, AFTER);
        whole.then_some((count.checked_mul(60)?.checked_add(more)?, 5 + and, None))
    };
    let (index, (count, length, past)) =
        (0..words.len()).find_map(|index| unit(index).map(|found| (index, found)))?;
    let next = index + length;
    let is_before = has(next, BEFORE) || has(next, &["से", "se"]) && has(next + 1, BEFORE);
    // "5 10 minute baad" and "6 ya 7 baje" could be either.
    let or = [
        "फिर", "phir", "से", "se", "या", "ya", "లేదా", "leda", "నుంచి", "నుండి", "nunchi", "nundi",
        "or", "to",
    ];
    let joins = |index: usize| has(index, &or) || has(index, AND);
    let first = (0..index).rev().take_while(|before| joins(*before)).last().unwrap_or(index);
    let is_range = first > 0 && count_at(first - 1).is_some()
        || joins(next) && (count_at(next + 1).is_some() || joins(next + 1));
    // "khane ke 10 minute baad" is after the meal, not after now.
    let after_something = past.is_none()
        && index.checked_sub(1).is_some_and(|last| {
            // "chai peene ki 10 minute baad" is about the tea.
            has(last, OF) && !has(last, &["की", "ki"])
                || ["ిన", "ina", "ాక"].iter().any(|end| words[last].ends_with(end))
        });
    if is_before || is_range || after_something {
        return None;
    }
    let at = if let Some(past) = past {
        let (hour, late) = hour(&part?, count)?;
        let minute = if half { 30 } else { past };
        let time = Time::new(i8::try_from(hour).ok()?, minute, 0, 0).ok()?;
        let at = now.with().time(time).build().ok()?;
        // "Raat 12 baje" is the end of the day it names.
        let days = i64::from(tomorrow) + i64::from(late && (tomorrow || at <= *now));
        let at = at.checked_add(days.days()).ok()?;
        match at > *now {
            true => at,
            false if today => return None,
            false => at.checked_add(1.day()).ok()?,
        }
    } else {
        if tomorrow || part.is_some() || half || !(1..=10_000).contains(&count) {
            return None;
        }
        now.checked_add(count.minutes()).ok()?
    };
    words.drain(index..next);
    // A second time, which setting only the first would lose, or "after" something else.
    let more = [MINUTES, HOURS, CLOCK, LATER, &["అరగంట", "araganta", "बजकर", "bajkar"]].concat();
    if words.iter().any(|word| is(word, &more) || word.contains(':')) {
        return None;
    }
    let rest: Vec<_> = words.iter().map(String::as_str).collect();
    // Set at once only if the time came first and nothing else may say when. A word before
    // the time can name a day in more ways than anyone can list, such as "narso subah 9 baje".
    let starts = ["రేప", "పావు"];
    // These also mean "give", "with" and the like.
    let not_numbers = ["do", "दो", "ek", "एक", "ఒక", "oka", "one", "che", "saath", "char"];
    let may_say_when = |word: &&str| {
        word.contains(char::is_numeric)
            || !is(word, &not_numbers) && number(word).is_some()
            || is(word, BEFORE)
            || is(word, &["कल", "kal", "repu", "repati", "tomorrow", "pav", "paav"])
            || starts.iter().any(|start| word.starts_with(start))
    };
    let is_start = rest.first().is_some_and(|word| is(word, &or));
    // The time has passed today, so tomorrow is a guess. No list of words can tell that "dawa
    // narso" or "Sankranti ki phone" means another day.
    let is_guess = past.is_some() && !tomorrow && at.date() != now.date();
    let in_doubt = is_guess
        || index > 0
        || tomorrow_at.is_some_and(|at| at > 0)
        || is_start
        || rest.iter().any(may_say_when);
    let what = rest.join(" ");
    let endings =
        ["के लिए", "की", "को", "कि", "ki", "ke liye", "ko", "అని", "ani", "కోసం", "కి", "kosam"];
    let what = before(&what, &endings).unwrap_or(&what).trim();
    let text = if what.is_empty() { "Reminder" } else { what };
    Some(remind(text, at, in_doubt))
}

/// "Search mat karo": a verb with a "not" just before it.
pub fn is_refusal(text: &str) -> bool {
    let text = plain(text);
    let verbs = [OPEN, CLOSE, SET, &["karna", "करना", "karo", "do", "दो"]].concat();
    before(&text, &verbs)
        .is_some_and(|rest| rest.split(' ').next_back().is_some_and(|word| is(word, NOT)))
}

/// `None` means the request isn't one of these, not that it is wrong.
pub fn parse(text: &str, now: &Zoned) -> Option<Intent> {
    let text = &plain(text);
    if is(text, STOP) {
        return Some(Intent::Stop);
    }
    if is(text, YES) {
        return Some(Intent::Yes);
    }
    if is(text, NO) {
        return Some(Intent::No);
    }
    if is(text, TIME) {
        return Some(Intent::Say(now.strftime("It's %-I:%M %p.").to_string()));
    }
    if is(text, DATE) {
        return Some(Intent::Say(now.strftime("It's %A, %B %-d, %Y.").to_string()));
    }
    if is(text, RECALL) {
        return Some(Intent::Recall(String::new()));
    }
    let is_not = |word: &str| is(word, NOT);
    let denied = |rest: &str| rest.rsplit(' ').next().is_some_and(is_not);
    if [REMIND, ASK, SEARCH, PRESS, SCROLL, TYPE]
        .iter()
        .any(|verbs| before(text, verbs).is_some_and(denied))
        || [OPEN, CLOSE, UP, DOWN]
            .iter()
            .any(|verbs| before(text, verbs).is_some_and(|rest| rest.split(' ').any(is_not)))
    {
        return Some(Intent::No);
    }
    if let Some(body) = before(text, REMIND) {
        return Some(reminder(body, now).unwrap_or_else(|| Intent::Say(WHEN.into())));
    }
    let first = REMEMBER_FIRST.iter().find_map(|start| {
        text.strip_prefix(&format!("{} ", plain(start))).filter(|rest| !rest.is_empty())
    });
    if let Some(fact) = first.or_else(|| before(text, REMEMBER_LAST)) {
        // "Yaad rakhna shaam 6 baje dawa leni hai" may ask for a reminder.
        return Some(match reminder(fact, now) {
            Some(Intent::Remind { text, at }) => remind(&text, at, true),
            Some(doubtful) => doubtful,
            None => Intent::Remember(fact.into()),
        });
    }
    if let Some(intent) = ask(text) {
        return Some(intent);
    }
    if let Some(change) = volume(text) {
        return Some(Intent::Act(Action::Volume(change)));
    }
    if let Some(query) = before(text, SEARCH) {
        let query = before(query, ABOUT).unwrap_or(query);
        return Some(Intent::Act(Action::Search(query.into())));
    }
    if let Some(app) = look(text) {
        return Some(Intent::Look { app, question: text.clone() });
    }
    if let Some(intent) = type_or_read(text) {
        return Some(intent);
    }
    let app = |rest: &str| {
        let name = object(rest);
        (name.split(' ').count() <= 4).then(|| name.to_string())
    };
    if let Some(name) = before(text, GO_TO).and_then(app) {
        return Some(Intent::Act(Action::Show(name)));
    }
    if let Some(name) = before(text, CLOSE).and_then(app) {
        return Some(Intent::Act(Action::Close(name)));
    }
    if let Some(name) = before(text, OPEN).and_then(app) {
        return Some(Intent::Act(Action::Open(name)));
    }
    let is_question = text.split(' ').count() > 1 && text.split(' ').any(|word| is(word, QUESTION));
    // "Kya tum meri madad kar sakte ho" is no question for a web search.
    let is_for_jarvis = text.split(' ').any(|word| is(word, YOU_AND_ME));
    (is_question && !is_for_jarvis).then(|| Intent::Act(Action::Search(text.clone())))
}

/// "Notepad mein type karo", "నోట్‌ప్యాడ్‌లో హలో టైప్ చెయ్యి", "Citrix padho".
fn type_or_read(text: &str) -> Option<Intent> {
    let you = ["क्या तुम ", "क्या आप ", "क्या ", "kya tum ", "kya aap ", "kya ", "నువ్వు ", "nuvvu "];
    let text = you.iter().find_map(|word| text.strip_prefix(word)).unwrap_or(text);
    if let Some(rest) = before(text, SCROLL) {
        let (rest, down) = match (before(rest, DOWNWARDS), before(rest, UPWARDS)) {
            (Some(rest), _) => (rest, true),
            (_, rest) => (rest?, false),
        };
        let app = before(rest, INSIDE).unwrap_or_else(|| object(rest));
        let app = app.strip_suffix(plain("లో").as_str()).unwrap_or(app).to_string();
        let is_name = app.split(' ').count() <= 3;
        return is_name.then_some(Intent::Act(Action::Scroll { app, down }));
    }
    if let Some(rest) = before(text, PRESS) {
        let thing = |what: &str| {
            let what = before(what, ON).unwrap_or_else(|| object(what));
            let what = before(what, BUTTON).unwrap_or(what);
            let known = NAMES.iter().find(|(_, heard)| is(what, heard));
            known.map_or(what, |(name, _)| name).to_string()
        };
        return Some(match inside(rest) {
            Some((app, what)) if !what.is_empty() => {
                Intent::Act(Action::Press { control: thing(&what), app })
            }
            _ => Intent::Say(format!(
                "In which app? Say it with the name, such as \"Notepad mein {} dabao\" or \
                 \"Notepad lo {0} nokku\".",
                thing(rest)
            )),
        });
    }
    if let Some(rest) = before(text, READ) {
        let app = before(rest, INSIDE).unwrap_or_else(|| object(rest));
        let is_name = app.split(' ').count() <= 3;
        return is_name.then(|| Intent::Read { app: app.into(), question: text.into() });
    }
    let rest = before(text, TYPE)?;
    let (app, what) = inside(rest)?;
    if what.is_empty() || is(&what, &["कुछ", "kuch", "ఏదైనా", "edaina"]) {
        return Some(Intent::TypeWhat { app });
    }
    Some(Intent::Act(Action::Enter { text: what, field: String::new(), app }))
}

/// An app and the rest. The app is one to three words, and then comes "in", often as an
/// ending in Telugu.
fn inside(text: &str) -> Option<(String, String)> {
    let words: Vec<_> = text.split(' ').collect();
    (0..words.len().min(4)).find_map(|index| {
        if index > 0 && is(words[index], INSIDE) {
            return Some((words[..index].join(" "), words[index + 1..].join(" ")));
        }
        let name =
            words[index].strip_suffix(plain("లో").as_str()).filter(|name| !name.is_empty())?;
        let app = [&words[..index], &[name]].concat().join(" ");
        Some((app, words[index + 1..].join(" ")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn now() -> Zoned {
        "2026-12-27T17:30:00[America/New_York]".parse().expect("a valid time")
    }
    fn act(action: Action) -> Option<Intent> {
        Some(Intent::Act(action))
    }

    #[test]
    fn pressing_and_scrolling() {
        let press = |control: &str, app: &str| {
            act(Action::Press { control: control.into(), app: app.into() })
        };
        let scroll = |app: &str, down| act(Action::Scroll { app: app.into(), down });
        for (text, expected) in [
            ("Notepad mein save button dabao", press("save", "notepad")),
            ("notepad me save pe click karo", press("save", "notepad")),
            ("नोटपैड में सेव बटन दबाओ", press("Save", "नोटपैड")),
            ("नोटपैड में फ़ाइल पर क्लिक करो", press("File", "नोटपैड")),
            ("Notepad lo save nokku", press("save", "notepad")),
            ("నోట్\u{200c}ప్యాడ్\u{200c}లో సేవ్ బటన్ నొక్కండి", press("Save", "నోట్ప్యాడ్")),
            ("క్రోమ్\u{200c}లో సెట్టింగ్స్ మీద క్లిక్ చెయ్యి", press("Settings", "క్రోమ్")),
            ("Chrome neeche scroll karo", scroll("chrome", true)),
            ("chrome ko upar scroll karo", scroll("chrome", false)),
            ("क्रोम में नीचे स्क्रॉल करो", scroll("क्रोम", true)),
            ("క్రోమ్\u{200c}లో కిందికి స్క్రోల్ చెయ్యి", scroll("క్రోమ్", true)),
            ("chrome paiki scroll cheyyi", scroll("chrome", false)),
        ] {
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
        for text in ["notepad mein save mat dabao", "notepad lo save nokkaku"] {
            let presses = matches!(parse(text, &now()), Some(Intent::Act(_)));
            assert!(!presses, "{text}");
        }
        for text in ["save button dabao", "సేవ్ నొక్కు", "save pe click karo"] {
            let asks = matches!(parse(text, &now()), Some(Intent::Say(ask)) if ask.contains("In which app"));
            assert!(asks, "{text}");
        }
    }

    #[test]
    fn commands_in_both_languages_and_scripts() {
        let open = |name: &str| act(Action::Open(name.into()));
        let close = |name: &str| act(Action::Close(name.into()));
        let search = |text: &str| act(Action::Search(text.into()));
        let volume = |change| act(Action::Volume(change));
        for (text, expected) in [
            ("क्रोम खोलो।", open("क्रोम")),
            ("Chrome kholo", open("chrome")),
            ("Chrome ko open karo", open("chrome")),
            ("క్రోమ్ తెరువు", open("క్రోమ్")),
            ("Chrome open cheyyi", open("chrome")),
            ("नोट पैड बंद करो", close("नोट पैड")),
            ("Notepad band karo", close("notepad")),
            ("నోట్\u{200c}ప్యాడ్ మూసెయ్యి", close("నోట్ప్యాడ్")),
            ("Notepad close cheyyi", close("notepad")),
            ("आवाज़ बढ़ाओ", volume(Volume::Up)),
            ("awaaz kam karo", volume(Volume::Down)),
            ("సౌండ్ పెంచు", volume(Volume::Up)),
            ("sound tagginchu", volume(Volume::Down)),
            ("volume band karo", volume(Volume::Mute)),
            ("वॉल्यूम चालीस प्रतिशत करो", volume(Volume::Set(40))),
            ("volume 40 karo", volume(Volume::Set(40))),
            ("क्रिकेट स्कोर ढूँढो", search("क्रिकेट स्कोर")),
            ("cricket score search karo", search("cricket score")),
            ("క్రికెట్ స్కోర్ వెతుకు", search("క్రికెట్ స్కోర్")),
            ("भारत का प्रधानमंत्री कौन है?", search("भारत का प्रधानमंत्री कौन है")),
            ("रुको", Some(Intent::Stop)),
            ("band karo", Some(Intent::Stop)),
            ("mute karo", volume(Volume::Mute)),
            ("ఆపు", Some(Intent::Stop)),
            ("हाँ", Some(Intent::Yes)),
            ("avunu", Some(Intent::Yes)),
            ("नहीं", Some(Intent::No)),
            ("వద్దు", Some(Intent::No)),
            ("कितने बजे हैं?", Some(Intent::Say("It's 5:30 PM.".into()))),
            ("టైమ్ ఎంత", Some(Intent::Say("It's 5:30 PM.".into()))),
            ("याद रखना कि मुझे Java पसंद है", Some(Intent::Remember("मुझे java पसंद है".into()))),
            ("నాకు Java ఇష్టం అని గుర్తుపెట్టుకో", Some(Intent::Remember("నాకు java ఇష్టం".into()))),
            (
                "ChatGPT से जावा के बारे में पूछो",
                act(Action::Ask {
                    assistant: Assistant::ChatGpt, question: "जावा के बारे में".into()
                }),
            ),
            (
                "Claude ni java gurinchi adugu",
                act(Action::Ask { assistant: Assistant::Claude, question: "java gurinchi".into() }),
            ),
            ("open Chrome", None),
            ("what is a band", None),
        ] {
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
    }

    #[test]
    fn questions_about_the_screen() {
        for (text, app) in [
            ("क्या नोटपैड खुला है?", Some("नोटपैड")),
            ("क्रोम चल रहा है क्या", Some("क्रोम")),
            ("Chrome khula hai kya", Some("chrome")),
            ("kya screen par Notepad dikh raha hai", Some("notepad")),
            ("నోట్‌ప్యాడ్ తెరిచి ఉందా", Some("నోట్ప్యాడ్")),
            ("క్రోమ్ ఓపెన్ అయి ఉందా?", Some("క్రోమ్")),
            ("Chrome open lo unda", Some("chrome")),
            ("notepad kanipistonda", Some("notepad")),
            ("स्क्रीन पर क्या-क्या खुला है", None),
            ("मेरी स्क्रीन पर क्या है", None),
            ("screen par kya dikh raha hai", None),
            ("kaun kaun si app khuli hai", None),
            ("స్క్రీన్ మీద ఏముంది", None),
            ("screen meeda em unnayi", None),
            ("ఏ యాప్స్ ఓపెన్ అయి ఉన్నాయి", None),
        ] {
            let Some(Intent::Look { app: found, .. }) = parse(text, &now()) else {
                panic!("{text}: {:?}", parse(text, &now()));
            };
            assert_eq!(found.as_deref(), app, "{text}");
        }
        assert_eq!(parse("Chrome par jao", &now()), act(Action::Show("chrome".into())));
        assert_eq!(parse("క్రోమ్ కి వెళ్ళు", &now()), act(Action::Show("క్రోమ్".into())));
        for text in ["kya chal raha hai", "यह क्या है", "బయట ఏముంది"]
        {
            assert!(!matches!(parse(text, &now()), Some(Intent::Look { .. })), "{text}");
        }
    }

    #[test]
    fn reminders_in_both_languages() {
        for (text, what, at) in [
            ("शाम छह बजे माँ को फ़ोन करने की याद दिलाना", "मां को फोन करने", "2026-12-27T18:00"),
            ("mujhe 10 minute baad paani peene ki yaad dilana", "paani peene", "2026-12-27T17:40"),
            ("कल सुबह 9 बजे दवा लेने की याद दिलाना", "दवा लेने", "2026-12-28T09:00"),
            ("साढ़े आठ बजे रात को खाना याद दिलाना", "खाना", "2026-12-27T20:30"),
            ("సాయంత్రం 6 గంటలకు అమ్మకు ఫోన్ గుర్తు చెయ్యి", "అమ్మకు ఫోన్", "2026-12-27T18:00"),
            ("10 nimishala tarvata neellu gurthu cheyyi", "neellu", "2026-12-27T17:40"),
            ("రేపు ఉదయం 7 గంటలకు వాకింగ్ గుర్తు చెయ్యి", "వాకింగ్", "2026-12-28T07:00"),
            ("ఇరవై ఐదు నిమిషాల తర్వాత మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T17:55"),
            ("muppai aidu nimishala tarvata mandu gurthu cheyyi", "mandu", "2026-12-27T18:05"),
            ("do ghante 30 minute baad dawa yaad dilana", "dawa", "2026-12-27T20:00"),
            ("ek ghante aur 15 minute mein dawa yaad dilana", "dawa", "2026-12-27T18:45"),
            ("రెండు గంటల 30 నిమిషాల తర్వాత మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T20:00"),
            ("आधे घंटे बाद दवा याद दिलाना", "दवा", "2026-12-27T18:00"),
            ("डेढ़ घंटे बाद दवा याद दिलाना", "दवा", "2026-12-27T19:00"),
            ("అరగంట తర్వాత మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:00"),
            ("shaam 6:45 baje dawa yaad dilana", "dawa", "2026-12-27T18:45"),
            ("ఈ రోజు సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:00"),
            ("चौबीस घंटे बाद दवा याद दिलाना", "दवा", "2026-12-28T17:30"),
            ("పదమూడు గంటల తర్వాత మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T06:30"),
            ("घंटे बाद दवा याद दिलाना", "दवा", "2026-12-27T18:30"),
            ("कल की शाम 6 बजे दवा याद दिलाना", "दवा", "2026-12-28T18:00"),
            ("kal ke shaam 6 baje dawa yaad dilana", "dawa", "2026-12-28T18:00"),
            ("कल के लिए शाम 6 बजे दवा याद दिलाना", "दवा", "2026-12-28T18:00"),
            ("kal subah ke 9 baje dawa yaad dilana", "dawa", "2026-12-28T09:00"),
            ("సాయంత్రం 6 గంటలకి మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:00"),
            ("రేపు పొద్దున్నే 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T06:00"),
            ("10 నిమిషాల్లో మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T17:40"),
            ("పది నిమిషాలలో మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T17:40"),
            ("గంటలో మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:30"),
            ("ఒక అరగంట తర్వాత మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:00"),
            ("సాయంత్రం 6 గంటల 30 నిమిషాలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-27T18:30"),
            ("shaam 6 bajkar 30 minute par dawa yaad dilana", "dawa", "2026-12-27T18:30"),
            ("shaam sade 6 baje dawa yaad dilana", "dawa", "2026-12-27T18:30"),
            ("शाम साड़े 6 बजे दवा याद दिलाना", "दवा", "2026-12-27T18:30"),
            ("रात के 9 बजे दवा याद दिलाना", "दवा", "2026-12-27T21:00"),
            ("రేపటి సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T18:00"),
            ("रात 9 बजे सुबह का अलार्म लगाने की याद दिलाना", "सुबह का अलार्म लगाने", "2026-12-27T21:00"),
            (
                "10 minute baad raat ka khana banane ki yaad dilana", "raat ka khana banane",
                "2026-12-27T17:40",
            ),
            (
                "10 minute baad may ko call karne ki yaad dilana", "may ko call karne",
                "2026-12-27T17:40",
            ),
            ("సాయంత్రం 6 గంటలకు పరివారం ఫోన్ గుర్తు చెయ్యి", "పరివారం ఫోన్", "2026-12-27T18:00"),
            ("రేపటి కోసం సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T18:00"),
            ("రేపటికి సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T18:00"),
            ("రేపే సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి", "మందు", "2026-12-28T18:00"),
            ("repatiki sayantram 6 gantalaku mandu gurthu cheyyi", "mandu", "2026-12-28T18:00"),
            ("कलको शाम 6 बजे दवा याद दिलाना", "दवा", "2026-12-28T18:00"),
            ("10 minute ke baad dawa yaad dilana", "dawa", "2026-12-27T17:40"),
            ("एक घंटे के बाद दवा याद दिलाना", "दवा", "2026-12-27T18:30"),
        ] {
            let at = format!("{at}:00[America/New_York]").parse().expect("a time");
            let expected = Some(Intent::Remind { text: what.into(), at });
            assert_eq!(parse(text, &now()), expected, "{text}");
        }
    }

    #[test]
    fn a_doubtful_reminder_asks_first() {
        for (text, what, at) in [
            ("रवि को शाम 6 बजे फ़ोन करने की याद दिलाना", "रवि को फोन करने", "2026-12-27T18:00"),
            ("shaam 6 baje 2 roti lene ki yaad dilana", "2 roti lene", "2026-12-27T18:00"),
            ("सुबह 9 बजे दवा याद दिलाओ", "दवा", "2026-12-28T09:00"),
            ("रात 12 बजे दवा याद दिलाना", "दवा", "2026-12-28T00:00"),
            ("subah 9 baje narso dawa yaad dilana", "narso dawa", "2026-12-28T09:00"),
            ("subah 9 baje budh dawa yaad dilana", "budh dawa", "2026-12-28T09:00"),
            ("सुबह 9 बजे मंगल दवा याद दिलाना", "मंगल दवा", "2026-12-28T09:00"),
            ("ఉదయం 9 గంటలకు తిన్నాక మందు గుర్తు చెయ్యి", "తిన్నాక మందు", "2026-12-28T09:00"),
            ("ఉదయం 9 గంటలకు పుట్టినరోజు ఫోన్ గుర్తు చెయ్యి", "పుట్టినరోజు ఫోన్", "2026-12-28T09:00"),
            ("shaam 6 baje kal meeting hai yaad dilana", "meeting hai", "2026-12-28T18:00"),
            ("शाम 6 बजे कल मीटिंग है याद दिलाना", "मीटिंग है", "2026-12-28T18:00"),
            ("సాయంత్రం 6 గంటలకు రేపు మీటింగ్ ఉంది గుర్తు చెయ్యి", "మీటింగ్ ఉంది", "2026-12-28T18:00"),
            ("shaam 6 baje kal wali meeting yaad dilana", "wali meeting", "2026-12-28T18:00"),
            ("25 నాడు ఉదయం 9 గంటలకు అద్దె గుర్తు చెయ్యి", "25 నాడు అద్దె", "2026-12-28T09:00"),
            ("25 tariku subah 9 baje kiraya yaad dilana", "25 tariku kiraya", "2026-12-28T09:00"),
            ("mangal subah 9 baje dawa yaad dilana", "mangal dawa", "2026-12-28T09:00"),
            ("narso subah 9 baje dawa yaad dilana", "narso dawa", "2026-12-28T09:00"),
            ("kal se subah 6 baje dawa yaad dilana", "se dawa", "2026-12-28T06:00"),
            ("dinner 10 minute baad dawa yaad dilana", "dinner dawa", "2026-12-27T17:40"),
            ("uske 10 minute baad dawa yaad dilana", "uske dawa", "2026-12-27T17:40"),
            (
                "tinnaka 10 nimishala tarvata mandu gurthu cheyyi", "tinnaka mandu",
                "2026-12-27T17:40",
            ),
            ("chai peene ki 10 minute baad yaad dilana", "chai peene", "2026-12-27T17:40"),
            (
                "సాయంత్రం 6 గంటలకు పావుగంట ముందు మందు గుర్తు చెయ్యి",
                "పావుగంట ముందు మందు",
                "2026-12-27T18:00",
            ),
            ("రాత్రి 9 గంటలకు రేపటి మీటింగ్ గుర్తు చెయ్యి", "రేపటి మీటింగ్", "2026-12-27T21:00"),
            (
                "shaam 6 baje kal subah ki flight yaad dilana", "kal subah ki flight",
                "2026-12-27T18:00",
            ),
            ("शाम 6 बजे कल की मीटिंग याद दिलाना", "कल की मीटिंग", "2026-12-27T18:00"),
            (
                "shaam 6 baje kal ke liye kapde nikalne ki yaad dilana",
                "kal ke liye kapde nikalne", "2026-12-27T18:00",
            ),
            (
                "raat 9 baje kal ki 5 roti banane ki yaad dilana", "kal ki 5 roti banane",
                "2026-12-27T21:00",
            ),
            ("yaad rakhna shaam 6 baje dawa leni hai", "dawa leni hai", "2026-12-27T18:00"),
            ("సాయంత్రం 6 గంటలకు మందు గుర్తుంచుకో", "మందు", "2026-12-27T18:00"),
        ] {
            let at: Zoned = format!("{at}:00[America/New_York]").parse().expect("a time");
            let at = at.timestamp().as_millisecond();
            assert_eq!(
                parse(text, &now()),
                act(Action::Remind { text: what.into(), at }),
                "{text}"
            );
        }
    }

    #[test]
    fn an_unclear_reminder_asks_when() {
        for text in [
            "25 ko subah 9 baje kiraya dene ki yaad dilana",
            "31 को सुबह 9 बजे किराया याद दिलाना",
            "पच्चीस को सुबह 9 बजे किराया याद दिलाना",
            "31న ఉదయం 9 గంటలకు అద్దె గుర్తు చెయ్యి",
            "1 tarik ko subah 9 baje kiraya yaad dilana",
            "khane ke 10 minute baad dawa yaad dilana",
            "खाने के आधे घंटे बाद दवा याद दिलाना",
            "meeting ke ek ghante baad call yaad dilana",
            "భోజనం చేసిన 10 నిమిషాల తర్వాత మందు గుర్తు చెయ్యి",
            "shaam sawa 6 baje dawa yaad dilana",
            "शाम सव्वा 6 बजे दवा याद दिलाना",
            "शाम पौन 6 बजे दवा याद दिलाना",
            "shaam pone 6 baje dawa yaad dilana",
            "సాయంత్రం పావు తక్కువ ఆరు గంటలకు మందు గుర్తు చెయ్యి",
            "6 बजे माँ को फ़ोन करने की याद दिलाना",
            "परसों शाम 6 बजे दवा याद दिलाना",
            "हर रोज़ सुबह 9 बजे दवा याद दिलाना",
            "आज शाम 5 बजे दवा याद दिलाना",
            "somvar shaam 6 baje dawa yaad dilana",
            "रात 6 बजे दवा याद दिलाना",
            "दवा याद दिलाना",
            "సోమవారం సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి",
            "raat 8 baje 30 minute baad dawa yaad dilana",
            "paanch das minute baad dawa yaad dilana",
            "friday ko subah 9 baje dawa yaad dilana",
            "इतवार को सुबह 9 बजे दवा याद दिलाना",
            "itvaar ko subah 9 baje dawa yaad dilana",
            "guruvaar ko subah 9 baje dawa yaad dilana",
            "somwar ko subah 9 baje dawa yaad dilana",
            "mangalavaram udayam 9 gantalaku mandu gurthu cheyyi",
            "5 जनवरी को सुबह 9 बजे दवा याद दिलाना",
            "5 january ko subah 9 baje dawa yaad dilana",
            "5 tareekh ko subah 9 baje dawa yaad dilana",
            "జనవరి 5 న ఉదయం 9 గంటలకు మందు గుర్తు చెయ్యి",
            "daily subah 9 baje dawa yaad dilana",
            "rozana subah 9 baje dawa yaad dilana",
            "ప్రతిరోజు ఉదయం 9 గంటలకు మందు గుర్తు చెయ్యి",
            "రోజు ఉదయం 9 గంటలకు మందు గుర్తు చెయ్యి",
            "pratiroju udayam 9 gantalaku mandu gurthu cheyyi",
            "परसो सुबह 9 बजे दवा याद दिलाना",
            "सुबह 9 बजे और रात 9 बजे दवा याद दिलाना",
            "subah 9 baje se pehle dawa yaad dilana",
            "इकहत्तर घंटे बाद दवा याद दिलाना",
            "2.5 ghante baad dawa yaad dilana",
            "రెండున్నర గంటల తర్వాత మందు గుర్తు చెయ్యి",
            "do-teen ghante baad dawa yaad dilana",
            "कुछ घंटे बाद दवा याद दिलाना",
            "కొన్ని గంటల తర్వాత మందు గుర్తు చెయ్యి",
            "sat ko shaam 6 baje dawa yaad dilana",
            "roj subah 9 baje dawa yaad dilana",
            "shaam 6 aur phir 7 baje dawa yaad dilana",
            "shaam 6 baje aur 8 baje dawa yaad dilana",
            "నూట ఇరవై నిమిషాల తర్వాత మందు గుర్తు చెయ్యి",
            "5 se 10 minute baad dawa yaad dilana",
            "संडे को शाम 6 बजे दवा याद दिलाना",
            "फ्राइडे शाम 6 बजे दवा याद दिलाना",
            "डेली सुबह 9 बजे दवा याद दिलाना",
            "नेक्स्ट वीक शाम 6 बजे दवा याद दिलाना",
            "సండే సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి",
            "ఎల్లుండికి సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి",
            "రెండు నెలల తర్వాత ఉదయం 9 గంటలకు మందు గుర్తు చెయ్యి",
            "శుక్రవారము సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి",
            "दो हफ़्तों बाद शाम 6 बजे दवा याद दिलाना",
            "तीन दिनों बाद शाम 6 बजे दवा याद दिलाना",
            "मंगल को शाम 6 बजे दवा याद दिलाना",
            "agle saal shaam 6 baje dawa yaad dilana",
            "వచ్చే ఏడాది సాయంత్రం 6 గంటలకు మందు గుర్తు చెయ్యి",
            "शाम 6 से 7 बजे दवा याद दिलाना",
            "shaam 6 ya 7 baje dawa yaad dilana",
            "సాయంత్రం 6 లేదా 7 గంటలకు మందు గుర్తు చెయ్యి",
            "सुबह और रात 9 बजे दवा याद दिलाना",
            "ఉదయం మరియు రాత్రి 9 గంటలకు మందు గుర్తు చెయ్యి",
            "सुबह शाम 8 बजे दवा याद दिलाना",
        ] {
            assert_eq!(parse(text, &now()), Some(Intent::Say(WHEN.into())), "{text}");
        }
    }

    #[test]
    fn a_negative_request_does_nothing() {
        for text in [
            "Chrome mat kholo", "क्रोम मत खोलो", "chrome nahi kholna", "క్రోమ్ వద్దు తెరువు",
            "क्रोम मत बंद करो", "awaaz mat badhao", "subah 9 baje dawa mat yaad dilana",
            "claude se mat pucho", "जी नहीं",
        ] {
            assert_eq!(parse(text, &now()), Some(Intent::No), "{text}");
        }
        let search = Intent::Act(Action::Search("wifi nahi chal raha".into()));
        assert_eq!(parse("wifi nahi chal raha search karo", &now()), Some(search));
    }

    proptest! {
        #[test]
        fn never_panics(
            head in "(शाम |कल |ek |10 )?",
            middle in "[कखगమసa-z0-9 ़्ं]{0,20}",
            tail in "( बजे| minute baad)?( याद दिलाना| kholo| volume 40 karo| అడుగు)?",
        ) {
            let _ = parse(&format!("{head}{middle}{tail}"), &now());
        }
    }
}
