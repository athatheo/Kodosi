//! Each voice reads a date, a version, a price or a path wrongly in its own way, and all voices
//! read plain words right.

const ONES: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const NTH: [&str; 20] = [
    "zeroth",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];
const SCALES: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const LONGEST_AMOUNT: usize = 15;

const JOINED_UNITS: [(&str, &str, &str); 27] = [
    ("ms", "millisecond", "milliseconds"),
    ("s", "second", "seconds"),
    ("sec", "second", "seconds"),
    ("secs", "second", "seconds"),
    ("m", "minute", "minutes"),
    ("min", "minute", "minutes"),
    ("mins", "minute", "minutes"),
    ("h", "hour", "hours"),
    ("hr", "hour", "hours"),
    ("hrs", "hour", "hours"),
    ("d", "day", "days"),
    ("KB", "kilobyte", "kilobytes"),
    ("kB", "kilobyte", "kilobytes"),
    ("MB", "megabyte", "megabytes"),
    ("GB", "gigabyte", "gigabytes"),
    ("TB", "terabyte", "terabytes"),
    ("Hz", "hertz", "hertz"),
    ("kHz", "kilohertz", "kilohertz"),
    ("MHz", "megahertz", "megahertz"),
    ("GHz", "gigahertz", "gigahertz"),
    ("px", "pixel", "pixels"),
    ("fps", "frame per second", "frames per second"),
    ("x", "times", "times"),
    ("k", "thousand", "thousand"),
    ("K", "thousand", "thousand"),
    ("M", "million", "million"),
    ("B", "billion", "billion"),
];
const APART_UNITS: [&str; 19] = [
    "ms", "s", "sec", "secs", "min", "mins", "h", "hr", "hrs", "KB", "kB", "MB", "GB", "TB", "Hz",
    "kHz", "MHz", "GHz", "px",
];

const ENDINGS: [(&str, &str); 14] = [
    ("json", "jason"),
    ("toml", "toml"),
    ("yaml", "yaml"),
    ("yml", "yaml"),
    ("lock", "lock"),
    ("env", "env"),
    ("swift", "swift"),
    ("gradle", "gradle"),
    ("log", "log"),
    ("zip", "zip"),
    ("txt", "text"),
    ("plist", "P list"),
    ("proto", "proto"),
    ("go", "go"),
];
const SPELLED_ENDINGS: [&str; 38] = [
    "rs", "md", "ts", "tsx", "js", "jsx", "mjs", "py", "kt", "kts", "c", "h", "cpp", "hpp", "cs",
    "rb", "sh", "zsh", "html", "css", "xml", "sql", "png", "jpg", "svg", "pdf", "docx", "xlsx",
    "pptx", "csv", "wav", "mp3", "mp4", "onnx", "gguf", "gz", "tar", "qml",
];

const TERMS: [(&str, &str); 82] = [
    ("ctrl", "control"),
    ("cmd", "command"),
    ("esc", "escape"),
    ("utc", "U T C"),
    ("ai", "A I"),
    ("api", "A P I"),
    ("apis", "A P I's"),
    ("aws", "A W S"),
    ("cd", "C D"),
    ("ci", "C I"),
    ("cli", "C L I"),
    ("cpu", "C P U"),
    ("css", "C S S"),
    ("db", "D B"),
    ("dns", "D N S"),
    ("e2e", "end to end"),
    ("ffi", "F F I"),
    ("gpu", "G P U"),
    ("html", "H T M L"),
    ("http", "H T T P"),
    ("https", "H T T P S"),
    ("id", "I D"),
    ("ide", "I D E"),
    ("ids", "I D's"),
    ("ios", "I O S"),
    ("ip", "I P"),
    ("ipados", "I pad O S"),
    ("js", "J S"),
    ("json", "jason"),
    ("jwt", "J W T"),
    ("llm", "L L M"),
    ("llms", "L L M's"),
    ("macos", "mac O S"),
    ("mcp", "M C P"),
    ("ml", "M L"),
    ("npm", "N P M"),
    ("oauth", "O auth"),
    ("ok", "okay"),
    ("os", "O S"),
    ("pdf", "P D F"),
    ("pr", "P R"),
    ("prs", "P R's"),
    ("pty", "P T Y"),
    ("qa", "Q A"),
    ("sdk", "S D K"),
    ("sql", "sequel"),
    ("ssh", "S S H"),
    ("ssl", "S S L"),
    ("stt", "S T T"),
    ("tcp", "T C P"),
    ("tls", "T L S"),
    ("ts", "T S"),
    ("tts", "T T S"),
    ("udp", "U D P"),
    ("ui", "U I"),
    ("url", "U R L"),
    ("urls", "U R L's"),
    ("usb", "U S B"),
    ("utf", "U T F"),
    ("ux", "U X"),
    ("vm", "V M"),
    ("vms", "V M's"),
    ("vpn", "V P N"),
    ("wip", "W I P"),
    ("e.g.", "for example"),
    ("e.g", "for example"),
    ("i.e.", "that is"),
    ("i.e", "that is"),
    ("etc.", "et cetera"),
    ("etc", "et cetera"),
    ("vs.", "versus"),
    ("vs", "versus"),
    ("w/", "with"),
    ("w/o", "without"),
    ("a.m.", "A M"),
    ("p.m.", "P M"),
    ("am", "A M"),
    ("pm", "P M"),
    ("approx.", "approximately"),
    ("no.", "number"),
    ("24/7", "twenty-four seven"),
    ("wifi", "wifi"),
];
const STRESSED: [&str; 44] = [
    "A", "ADD", "ALL", "AN", "AND", "ANY", "AS", "AT", "BUG", "BY", "DO", "DONE", "END", "FAIL",
    "FIX", "FOR", "GET", "GO", "HEAD", "I", "IF", "IN", "IS", "IT", "MAIN", "MUST", "NEW", "NO",
    "NONE", "NOT", "NOTE", "NULL", "OF", "OFF", "ON", "ONLY", "OR", "OUT", "PASS", "RUN", "STOP",
    "THE", "TODO", "TRUE",
];
const VOWELLESS: [&str; 16] = [
    "hmm", "mm", "mhm", "shh", "psst", "nth", "brr", "tsk", "pfft", "grr", "mr", "mrs", "ms", "dr",
    "jr", "sr",
];
const BEFORE_A_YEAR: [&str; 9] = [
    "in", "since", "of", "by", "during", "until", "from", "year", "early",
];
const SPELLED: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];

#[derive(Debug, Clone, Copy)]
pub(super) struct Piece<'a> {
    pub(super) text: &'a str,
    pub(super) code: bool,
}

pub(super) fn say(pieces: &[Piece<'_>]) -> String {
    let mut said = Said::default();
    for piece in pieces {
        let tokens: Vec<&str> = piece.text.split_whitespace().collect();
        let mut at = 0;
        while at < tokens.len() {
            at += said.token(&tokens[at..], piece.code);
        }
    }
    let ended = pieces
        .last()
        .and_then(|piece| piece.text.trim_end().chars().next_back())
        .filter(|sign| matches!(sign, '.' | '!' | '?'));
    let mut said = said.finish();
    if let Some(ended) = ended
        && !said.is_empty()
        && !said.ends_with(ends)
    {
        said.push(ended);
    }
    said
}

fn tens(number: u64) -> String {
    let (ten, one) = (number / 10, number % 10);
    match (ten, one) {
        (0 | 1, _) => digit_word(number, &ONES).to_owned(),
        (_, 0) => digit_word(ten, &TENS).to_owned(),
        _ => format!("{}-{}", digit_word(ten, &TENS), digit_word(one, &ONES)),
    }
}

fn digit_word<'a>(number: u64, words: &[&'a str]) -> &'a str {
    usize::try_from(number)
        .ok()
        .and_then(|number| words.get(number))
        .copied()
        .unwrap_or_default()
}

fn hundreds(number: u64) -> String {
    let (hundred, rest) = (number / 100, number % 100);
    match (hundred, rest) {
        (0, _) => tens(rest),
        (_, 0) => format!("{} hundred", digit_word(hundred, &ONES)),
        _ => format!("{} hundred {}", digit_word(hundred, &ONES), tens(rest)),
    }
}

fn cardinal(mut number: u64) -> String {
    if number == 0 {
        return "zero".to_owned();
    }
    let mut parts = Vec::new();
    for (scale, name) in SCALES {
        if number >= scale {
            parts.push(format!("{} {name}", hundreds(number / scale % 1000)));
            number %= scale;
        }
    }
    if number > 0 {
        parts.push(hundreds(number));
    }
    parts.join(" ")
}

fn ordinal(number: u64) -> String {
    let (before, last) = (number - number % 100, number % 100);
    let last = match (last / 10, last % 10) {
        (0 | 1, _) => digit_word(last, &NTH).to_owned(),
        (ten, 0) => format!("{}ieth", digit_word(ten, &TENS).trim_end_matches('y')),
        (ten, one) => format!("{}-{}", digit_word(ten, &TENS), digit_word(one, &NTH)),
    };
    match (before, number % 100) {
        (0, _) => last,
        (_, 0) => format!("{}th", cardinal(before)),
        _ => format!("{} {last}", cardinal(before)),
    }
}

fn each_sign(signs: &str) -> String {
    spell(signs)
}

fn each_digit(digits: &str) -> String {
    digits
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|digit| ONES[usize::from(digit - b'0')])
        .collect::<Vec<_>>()
        .join(" ")
}

fn amount(digits: &str) -> String {
    match digits.parse::<u64>() {
        Ok(number) if digits.len() <= LONGEST_AMOUNT => cardinal(number),
        _ => each_digit(digits),
    }
}

fn label(digits: &str) -> String {
    let pair = |pair: &str| match pair.parse::<u64>() {
        Ok(0) => "hundred".to_owned(),
        Ok(number) if number < 10 => format!("oh {}", tens(number)),
        Ok(number) => tens(number),
        Err(_) => String::new(),
    };
    match (digits.len(), digits.parse::<u64>()) {
        (1 | 2, Ok(number)) => tens(number),
        (3, Ok(_)) => format!("{} {}", each_digit(&digits[..1]), pair(&digits[1..])),
        (4, Ok(number)) if number % 1000 == 0 => cardinal(number),
        (4, Ok(_)) if !digits.starts_with('0') => {
            format!("{} {}", amount(&digits[..2]), pair(&digits[2..]))
        }
        _ => each_digit(digits),
    }
}

fn year(number: u64) -> String {
    let (century, rest) = (number / 100, number % 100);
    match (number, rest) {
        (2000..=2009, 0) => "two thousand".to_owned(),
        (2000..=2009, _) => format!("two thousand {}", tens(rest)),
        (_, 0) => format!("{} hundred", tens(century)),
        (_, 1..=9) => format!("{} oh {}", tens(century), tens(rest)),
        _ => format!("{} {}", tens(century), tens(rest)),
    }
}

fn spell(letters: &str) -> String {
    letters
        .chars()
        .map(|sign| match sign {
            'a'..='z' | 'A'..='Z' => {
                SPELLED[usize::from(sign.to_ascii_uppercase() as u8 - b'A')].to_owned()
            }
            '0'..='9' => ONES[usize::from(sign as u8 - b'0')].to_owned(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

struct Number {
    whole: String,
    fraction: Option<String>,
}

impl Number {
    fn read(text: &str) -> Option<Self> {
        let (whole, fraction) = match text.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (text, None),
        };
        if fraction.is_some_and(|fraction| !all_digits(fraction)) {
            return None;
        }
        let whole = if whole.contains(',') {
            let mut groups = whole.split(',');
            let first = groups.next()?;
            let rest: Vec<&str> = groups.collect();
            let grouped = all_digits(first)
                && first.len() <= 3
                && rest
                    .iter()
                    .all(|group| group.len() == 3 && all_digits(group));
            if !grouped {
                return None;
            }
            whole.replace(',', "")
        } else if whole.is_empty() && fraction.is_some() {
            "0".to_owned()
        } else {
            whole.to_owned()
        };
        all_digits(&whole).then(|| Self {
            whole,
            fraction: fraction.map(str::to_owned),
        })
    }

    fn is_one(&self) -> bool {
        self.fraction.is_none() && self.whole.trim_start_matches('0') == "1"
    }

    fn said(&self) -> String {
        self.fraction.as_ref().map_or_else(
            || amount(&self.whole),
            |fraction| format!("{} point {}", amount(&self.whole), each_digit(fraction)),
        )
    }
}

fn month(name: &str) -> Option<&'static str> {
    let name = name.trim_end_matches('.');
    if !name.starts_with(|sign: char| sign.is_ascii_uppercase()) || name.len() < 3 {
        return None;
    }
    MONTHS.iter().copied().find(|month| {
        *month == name
            || (name.len() <= 4 && month.starts_with(name))
            || name == "Sept" && *month == "September"
    })
}

fn day(text: &str) -> Option<u64> {
    let digits = text.trim_end_matches(|sign: char| sign.is_ascii_alphabetic());
    let ending = &text[digits.len()..];
    if !matches!(ending, "" | "st" | "nd" | "rd" | "th") || digits.len() > 2 {
        return None;
    }
    digits.parse().ok().filter(|day| (1..=31).contains(day))
}

fn calendar_year(text: &str) -> Option<u64> {
    (text.len() == 4)
        .then(|| text.parse().ok())
        .flatten()
        .filter(|year| (1900..=2099).contains(year))
}

fn date(text: &str) -> Option<String> {
    let mut parts = text.splitn(3, '-');
    let (year_part, month_part, day_part) = (parts.next()?, parts.next()?, parts.next()?);
    if month_part.len() != 2 || day_part.len() != 2 {
        return None;
    }
    let month = MONTHS.get(month_part.parse::<usize>().ok()?.checked_sub(1)?)?;
    let day = day(day_part)?;
    Some(format!(
        "{month} {}, {}",
        ordinal(day),
        year(calendar_year(year_part)?)
    ))
}

fn clock(text: &str, half: Option<&str>) -> Option<String> {
    let lower = text.to_ascii_lowercase();
    let (digits, joined) = ["am", "pm"]
        .iter()
        .find_map(|half| lower.strip_suffix(half).map(|digits| (digits, Some(*half))))
        .unwrap_or((lower.as_str(), None));
    let mut parts = digits.split(':');
    let (hour_part, minute_part) = (parts.next()?, parts.next()?);
    let seconds = parts.next();
    if parts.next().is_some()
        || hour_part.is_empty()
        || hour_part.len() > 2
        || minute_part.len() != 2
        || seconds.is_some_and(|seconds| seconds.len() != 2 || !all_digits(seconds))
    {
        return None;
    }
    let (hour, minute) = (
        hour_part.parse::<u64>().ok()?,
        minute_part.parse::<u64>().ok()?,
    );
    if hour > 23 || minute > 59 {
        return None;
    }
    let half = joined.or(half).map(|half| {
        if half.to_ascii_lowercase().starts_with('p') {
            "P M"
        } else {
            "A M"
        }
    });
    let half = half.or(match hour {
        0 => Some("A M"),
        13..=23 => Some("P M"),
        _ => None,
    });
    let hour = match hour {
        0 => 12,
        13..=23 => hour - 12,
        _ => hour,
    };
    let mut said = match (minute, half) {
        (0, Some(_)) => tens(hour),
        (0, None) => format!("{} o'clock", tens(hour)),
        (1..=9, _) => format!("{} oh {}", tens(hour), tens(minute)),
        _ => format!("{} {}", tens(hour), tens(minute)),
    };
    if let Some(seconds) = seconds
        .and_then(|seconds| seconds.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
    {
        let unit = if seconds == 1 { "second" } else { "seconds" };
        said = format!("{said} and {} {unit}", tens(seconds));
    }
    if let Some(half) = half {
        said = format!("{said} {half}");
    }
    Some(said)
}

fn money(text: &str) -> Option<String> {
    let mut signs = text.chars();
    let (one, many, part) = match signs.next()? {
        '$' => ("dollar", "dollars", "cents"),
        '\u{20ac}' => ("euro", "euros", "cents"),
        '\u{a3}' => ("pound", "pounds", "pence"),
        _ => return None,
    };
    let rest = signs.as_str();
    let digits = rest.trim_end_matches(|sign: char| sign.is_ascii_alphabetic());
    let scale = match &rest[digits.len()..] {
        "" => None,
        "k" | "K" => Some("thousand"),
        "M" => Some("million"),
        "B" => Some("billion"),
        _ => return None,
    };
    let number = Number::read(digits)?;
    if let Some(scale) = scale {
        return Some(format!("{} {scale} {many}", number.said()));
    }
    let whole = number.whole.parse::<u64>().ok()?;
    let name = if whole == 1 { one } else { many };
    let cents = match number.fraction.as_deref() {
        None => return Some(format!("{} {name}", amount(&number.whole))),
        Some(cents) if cents.len() == 2 => cents.parse::<u64>().ok()?,
        Some(_) => return Some(format!("{} {many}", number.said())),
    };
    Some(match (whole, cents) {
        (0, 0) => format!("zero {many}"),
        (0, 1) if part == "cents" => "one cent".to_owned(),
        (0, _) => format!("{} {part}", tens(cents)),
        (_, 0) => format!("{} {name}", amount(&number.whole)),
        _ => format!("{} {name} {}", amount(&number.whole), tens(cents)),
    })
}

fn measure(text: &str) -> Option<String> {
    let mut rest = text;
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let digits = rest
            .find(|sign: char| !sign.is_ascii_digit() && !matches!(sign, '.' | ','))
            .unwrap_or(rest.len());
        let number = Number::read(&rest[..digits])?;
        rest = &rest[digits..];
        let letters = rest
            .find(|sign: char| sign.is_ascii_digit())
            .unwrap_or(rest.len());
        let (_, one, many) = JOINED_UNITS
            .iter()
            .find(|(unit, _, _)| *unit == &rest[..letters])?;
        parts.push(format!(
            "{} {}",
            number.said(),
            if number.is_one() { one } else { many }
        ));
        rest = &rest[letters..];
    }
    (!parts.is_empty()).then(|| parts.join(" "))
}

fn version(text: &str) -> Option<String> {
    let numbers = text.strip_prefix(['v', 'V']);
    let parts: Vec<&str> = numbers.unwrap_or(text).split('.').collect();
    if !parts.iter().all(|part| all_digits(part)) || (numbers.is_none() && parts.len() < 3) {
        return None;
    }
    let said = parts
        .iter()
        .map(|part| {
            if part.len() <= 2 {
                amount(part)
            } else {
                each_digit(part)
            }
        })
        .collect::<Vec<_>>()
        .join(" point ");
    Some(match numbers {
        Some(_) => format!("version {said}"),
        None => said,
    })
}

fn name_parts(name: &str) -> Vec<String> {
    let signs: Vec<char> = name.chars().collect();
    let mut parts = Vec::new();
    let mut part = String::new();
    for (at, sign) in signs.iter().copied().enumerate() {
        if !sign.is_alphanumeric() {
            if !part.is_empty() {
                parts.push(std::mem::take(&mut part));
            }
            continue;
        }
        let before = at.checked_sub(1).and_then(|at| signs.get(at)).copied();
        let after = signs.get(at + 1).copied();
        let starts = before.is_some_and(|before| {
            (before.is_lowercase() && sign.is_uppercase())
                || (before.is_alphabetic() && sign.is_ascii_digit())
                || (before.is_ascii_digit() && sign.is_alphabetic())
                || (before.is_uppercase()
                    && sign.is_uppercase()
                    && after.is_some_and(char::is_lowercase))
        });
        if starts && !part.is_empty() {
            parts.push(std::mem::take(&mut part));
        }
        part.push(sign);
    }
    if !part.is_empty() {
        parts.push(part);
    }
    parts
}

fn is_many(word: &str) -> Option<&str> {
    word.strip_suffix('s')
        .filter(|one| one.len() >= 2 && one.chars().all(|sign| sign.is_ascii_uppercase()))
}

fn is_commit(text: &str) -> bool {
    (7..=40).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && text.bytes().any(|byte| byte.is_ascii_digit())
        && text.bytes().any(|byte| byte.is_ascii_alphabetic())
}

fn site(lower: &str) -> Option<&str> {
    let address = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .or_else(|| lower.starts_with("www.").then_some(lower))?;
    let site = address.split(['/', ':', '?', '#']).next()?;
    Some(site.strip_prefix("www.").unwrap_or(site))
}

fn list_mark(token: &str) -> Option<String> {
    let inner = token
        .trim_end_matches([',', '.', ':'])
        .strip_suffix(')')?
        .trim_start_matches('(');
    match inner.len() {
        1 if inner.chars().all(|sign| sign.is_ascii_alphabetic()) => Some(spell(inner)),
        1 | 2 if all_digits(inner) => Some(amount(inner)),
        _ => None,
    }
}

fn has_vowel(word: &str) -> bool {
    word.chars()
        .any(|sign| matches!(sign.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y'))
}

fn word(word: &str) -> String {
    if all_digits(word) {
        return if word.len() <= 2 {
            amount(word)
        } else {
            label(word)
        };
    }
    let lower = word.to_lowercase();
    if let Some((_, said)) = TERMS.iter().find(|(term, _)| *term == lower) {
        return (*said).to_owned();
    }
    let letters = word.chars().all(|sign| sign.is_ascii_alphabetic());
    if let Some(one) = is_many(word) {
        return format!("{}'s", self::word(one));
    }
    let capitals = letters && word.chars().all(|sign| sign.is_ascii_uppercase());
    if capitals && word.len() >= 2 {
        return if word.len() >= 5 || STRESSED.contains(&word) {
            lower
        } else {
            spell(word)
        };
    }
    if letters && (2..=5).contains(&word.len()) && !has_vowel(word) && !VOWELLESS.contains(&&*lower)
    {
        return spell(word);
    }
    word.to_owned()
}

fn name(name: &str) -> String {
    if is_many(name).is_some() {
        return word(name);
    }
    name_parts(name)
        .iter()
        .map(|part| word(part))
        .collect::<Vec<_>>()
        .join(" ")
}

fn file(text: &str) -> Option<String> {
    let (text, line) = match text.split_once(':') {
        Some((text, line)) => (text, Some(line.split(':').next().unwrap_or_default())),
        None => (text, None),
    };
    if line.is_some_and(|line| !all_digits(line)) {
        return None;
    }
    let (stem, ending) = text.rsplit_once('.')?;
    let lower = ending.to_ascii_lowercase();
    let ending = ENDINGS
        .iter()
        .find(|(known, _)| *known == lower)
        .map(|(_, said)| (*said).to_owned())
        .or_else(|| SPELLED_ENDINGS.contains(&&*lower).then(|| spell(&lower)))?;
    let fits = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '_' | '-' | '.');
    if !stem.chars().all(fits) || (stem.is_empty() && lower != "env") {
        return None;
    }
    let stem = stem
        .split('.')
        .map(|part| {
            if part.chars().any(|sign| sign.is_ascii_lowercase()) {
                name(part)
            } else {
                name(&part.to_lowercase())
            }
        })
        .collect::<Vec<_>>()
        .join(" dot ");
    let mut said = format!("{stem} dot {ending}").trim().to_owned();
    if let Some(line) = line {
        said = format!("{said}, line {}", label(line));
    }
    Some(said)
}

fn path(text: &str) -> Option<String> {
    if !text.contains('/') || text.contains("://") {
        return None;
    }
    let trimmed = text.trim_end_matches('/');
    let last = trimmed.rsplit('/').next()?;
    let rooted = ["/", "./", "../", "~/"]
        .iter()
        .any(|start| text.starts_with(start));
    let deep = trimmed.matches('/').count() >= 2;
    if let Some(file) = file(last) {
        return Some(file);
    }
    let names = trimmed.split('/').all(|part| {
        part.chars()
            .all(|sign| sign.is_alphanumeric() || matches!(sign, '_' | '-' | '.' | '~'))
    });
    (names && (rooted || deep) && has_letter(last)).then(|| name(last))
}

fn has_letter(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

fn pointed_letters(text: &str) -> Option<String> {
    let letters: Vec<&str> = text.trim_end_matches('.').split('.').collect();
    let single =
        |letter: &&str| letter.len() == 1 && letter.chars().all(|sign| sign.is_ascii_alphabetic());
    (letters.len() >= 2 && letters.iter().all(single)).then(|| spell(&letters.concat()))
}

const fn wraps(sign: char) -> bool {
    matches!(
        sign,
        '(' | ')'
            | '['
            | ']'
            | '{'
            | '}'
            | '"'
            | '\''
            | '`'
            | '*'
            | '_'
            | '~'
            | '<'
            | '>'
            | '|'
            | '\u{201c}'
            | '\u{201d}'
            | '\u{2018}'
            | '\u{2019}'
            | '\u{ab}'
            | '\u{bb}'
    )
}

const fn ends(sign: char) -> bool {
    matches!(sign, '.' | ',' | '!' | '?' | ';' | ':' | '\u{2026}')
}

#[derive(Default)]
struct Said {
    words: Vec<String>,
    asides: usize,
}

impl Said {
    fn finish(self) -> String {
        let mut text = String::new();
        for word in self.words {
            let mark_only = word.chars().all(ends);
            if mark_only {
                if text.ends_with(ends) || text.is_empty() {
                    continue;
                }
            } else if !text.is_empty() {
                text.push(' ');
            }
            text.push_str(&word);
        }
        text
    }

    fn last_word(&self) -> Option<&str> {
        self.words
            .iter()
            .rev()
            .find(|word| !word.chars().all(ends))
            .map(String::as_str)
    }

    fn follows_a_mark(&self) -> bool {
        self.words.last().is_none_or(|word| word.ends_with(ends))
    }

    fn push(&mut self, said: impl Into<String>) {
        let said = said.into();
        if !said.is_empty() {
            self.words.push(said);
        }
    }

    fn token(&mut self, tokens: &[&str], code: bool) -> usize {
        let Some(token) = tokens.first() else {
            return 0;
        };
        if let Some(mark) = list_mark(token) {
            if !self.follows_a_mark() {
                self.push(",");
            }
            self.push(mark);
            self.push(",");
            return 1;
        }
        let opened = token.trim_start_matches(|sign: char| wraps(sign) && sign != '~');
        let aside = token.len() > opened.len() && token.starts_with(['(', '[']);
        let called = opened.trim_end_matches(wraps).trim_end_matches("()");
        let mut bare = called.trim_end_matches(|sign: char| ends(sign) || wraps(sign));
        let known = |text: &str| {
            let lower = text.to_lowercase();
            TERMS.iter().any(|(term, _)| *term == lower)
        };
        let pointed = called.trim_end_matches(|sign: char| {
            wraps(sign) || matches!(sign, ',' | '!' | '?' | ';' | ':')
        });
        if pointed.len() > bare.len() && (known(pointed) || pointed_letters(pointed).is_some()) {
            bare = pointed;
        }
        let mark = called[bare.len()..]
            .chars()
            .find(|sign| ends(*sign))
            .or_else(|| opened[called.len()..].chars().find(|sign| ends(*sign)))
            .map(|sign| if sign == '\u{2026}' { '.' } else { sign });
        if aside {
            self.asides += 1;
            if !self.follows_a_mark() {
                self.push(",");
            }
        }
        let rest = opened[bare.len()..].trim_start_matches("()");
        let aside_ends = self.asides > 0 && rest.contains([')', ']']);
        let said = self.core(bare, tokens.get(1..).unwrap_or_default(), code);
        if aside_ends {
            self.asides -= 1;
        }
        if let Some(mark) = mark {
            self.push(mark.to_string());
        } else if aside_ends {
            self.push(",");
        }
        said
    }

    fn core(&mut self, bare: &str, next: &[&str], code: bool) -> usize {
        if bare.is_empty() {
            return 1;
        }
        let peek = |at: usize| {
            next.get(at)
                .map(|token| token.trim_matches(|sign: char| wraps(sign) || ends(sign)))
        };
        let lower = bare.to_lowercase();
        if let Some(site) = site(&lower) {
            self.push(written(site, false));
            return 1;
        }
        if let Some((_, said)) = TERMS.iter().find(|(term, _)| *term == lower) {
            let pronoun =
                bare == "am" || bare == "AM" && !self.last_word().is_some_and(ends_a_time);
            self.push(if pronoun { bare } else { said });
            return 1;
        }
        if let Some((day_part, time)) = bare.split_once('T')
            && let Some(date) = date(day_part)
        {
            let time = time.get(..5).and_then(|time| clock(time, None));
            self.push(time.map_or_else(|| date.clone(), |time| format!("{date}, at {time}")));
            return 1;
        }
        if let Some(date) = date(bare) {
            self.dated(date, next.first().copied());
            return 1;
        }
        if let Some(month) = month(bare)
            && let Some(day) = peek(0).and_then(day)
        {
            return 2 + self.month_day(month, day, peek(1), next.get(2).copied());
        }
        if let Some(day) = day(bare)
            && let Some(month) = peek(0).and_then(month)
        {
            return 2 + self.month_day(month, day, peek(1), next.get(2).copied());
        }
        let half = peek(0)
            .filter(|half| matches!(&*half.to_ascii_lowercase(), "am" | "pm" | "a.m" | "p.m"));
        if let Some(time) = clock(bare, half) {
            self.push(time);
            let mark = half.and_then(|_| next.first()).and_then(|token| {
                token
                    .chars()
                    .next_back()
                    .filter(|sign| ends(*sign) && !token.to_ascii_lowercase().ends_with(".m."))
            });
            if let Some(mark) = mark {
                self.push(mark.to_string());
            }
            return 1 + usize::from(half.is_some());
        }
        if let Some(money) = money(bare) {
            self.push(money);
            return 1;
        }
        if let Some(percent) = bare.strip_suffix('%') {
            let range = percent
                .split_once(['-', '\u{2013}'])
                .and_then(|(from, to)| Some((Number::read(from)?, Number::read(to)?)));
            if let Some((from, to)) = range {
                self.push(format!("{} to {} percent", from.said(), to.said()));
                return 1;
            }
            if let Some(percent) = Number::read(percent) {
                self.push(format!("{} percent", percent.said()));
                return 1;
            }
        }
        if let Some(digits) = bare.strip_prefix('#').filter(|digits| all_digits(digits)) {
            if self.follows_a_mark() {
                self.push("number");
            }
            self.push(label(digits));
            return 1;
        }
        if let Some(nth) = ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|ending| bare.strip_suffix(ending))
            .filter(|digits| all_digits(digits) && digits.len() <= LONGEST_AMOUNT)
            .and_then(|digits| digits.parse().ok())
        {
            self.push(ordinal(nth));
            return 1;
        }
        if let Some(year) = calendar_year(bare).filter(|_| {
            self.last_word()
                .is_some_and(|word| BEFORE_A_YEAR.contains(&&*word.to_lowercase()))
        }) {
            self.push(year_words(year));
            return 1;
        }
        if let Some(version) = version(bare) {
            self.push(version);
            return 1;
        }
        if let Some(signed) = bare
            .strip_prefix(['-', '\u{2212}'])
            .and_then(Number::read)
            .filter(|_| self.follows_a_mark() || !self.last_word().is_some_and(all_digits))
        {
            self.push(format!("minus {}", signed.said()));
            return 1;
        }
        if let Some(more) = bare
            .strip_prefix('+')
            .filter(|more| more.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("plus");
            return self.core(more, next, code);
        }
        if let Some(about) = bare
            .strip_prefix('~')
            .filter(|about| about.starts_with(|sign: char| sign.is_ascii_digit()))
        {
            self.push("about");
            return self.core(about, next, code);
        }
        if let Some(number) = Number::read(bare) {
            let unit = peek(0).and_then(|unit| {
                APART_UNITS
                    .contains(&unit)
                    .then(|| JOINED_UNITS.iter().find(|(known, _, _)| *known == unit))
                    .flatten()
            });
            self.push(number.said());
            if let Some((_, one, many)) = unit {
                self.push(if number.is_one() { *one } else { *many });
                let mark = next
                    .first()
                    .and_then(|token| token.chars().rev().find(|sign| ends(*sign)));
                if let Some(mark) = mark {
                    self.push(mark.to_string());
                }
                return 2;
            }
            return 1;
        }
        if let Some(measure) = measure(bare) {
            self.push(measure);
            return 1;
        }
        if let Some((from, to)) = bare
            .split_once(['-', '\u{2013}'])
            .and_then(|(from, to)| Some((Number::read(from)?, Number::read(to)?)))
        {
            self.push(format!("{} to {}", from.said(), to.said()));
            return 1;
        }
        if let Some((part, whole)) = bare
            .split_once('/')
            .and_then(|(part, whole)| Some((Number::read(part)?, Number::read(whole)?)))
        {
            self.push(format!("{} of {}", part.said(), whole.said()));
            return 1;
        }
        if let Some((width, height)) = bare
            .split_once(['x', '\u{d7}'])
            .filter(|(width, height)| all_digits(width) && all_digits(height))
        {
            self.push(format!("{} by {}", label(width), label(height)));
            return 1;
        }
        if let Some(said) = sign(bare) {
            self.push(said);
            return 1;
        }
        let place = bare.split_once('#').map_or(bare, |(place, _)| place);
        if let Some(path) = path(place) {
            self.push(path);
            return 1;
        }
        if let Some(file) = file(place) {
            self.push(file);
            return 1;
        }
        if is_commit(bare) {
            self.push(each_sign(&bare[..4]));
            return 1;
        }
        if let Some(letters) = pointed_letters(bare) {
            self.push(letters);
            return 1;
        }
        self.push(written(bare, code));
        1
    }

    fn dated(&mut self, date: String, next: Option<&str>) {
        self.push(date);
        if next.is_some() {
            self.push(",");
        }
    }

    fn month_day(
        &mut self,
        month: &str,
        day: u64,
        year_token: Option<&str>,
        after: Option<&str>,
    ) -> usize {
        let said = format!("{month} {}", ordinal(day));
        if let Some(year) = year_token.and_then(calendar_year) {
            self.dated(format!("{said}, {}", year_words(year)), after);
            1
        } else {
            self.push(said);
            0
        }
    }
}

fn year_words(number: u64) -> String {
    year(number)
}

fn ends_a_time(word: &str) -> bool {
    word.chars()
        .last()
        .is_some_and(|sign| sign.is_ascii_digit())
        || word.ends_with("o'clock")
        || ONES
            .iter()
            .chain(&TENS)
            .any(|number| !number.is_empty() && word.ends_with(number))
}

fn sign(text: &str) -> Option<&'static str> {
    Some(match text {
        "&" => "and",
        "+" => "plus",
        "=" | "==" => "equals",
        "!=" => "is not",
        "->" | "=>" | "\u{2192}" => "to",
        "<-" | "\u{2190}" => "from",
        ">=" | "\u{2265}" => "at least",
        "<=" | "\u{2264}" => "at most",
        ">" => "more than",
        "<" => "less than",
        "~" | "\u{2248}" => "about",
        "\u{d7}" => "times",
        "@" => "at",
        "%" => "percent",
        "#" => "number",
        "\u{2014}" | "\u{2013}" | "-" | "--" | "/" => ",",
        _ => return None,
    })
}

fn written(text: &str, code: bool) -> String {
    let text = text.trim_start_matches("--");
    let text = text.strip_prefix('@').unwrap_or(text);
    if let Some(owner) = text
        .strip_suffix("'s")
        .or_else(|| text.strip_suffix("\u{2019}s"))
        .filter(|owner| !owner.is_empty())
    {
        return format!("{}'s", written(owner, code));
    }
    if let Some(flag) = text
        .strip_prefix('-')
        .filter(|flag| flag.len() == 1 && has_letter(flag))
    {
        return format!("dash {flag}");
    }
    let joins = |sign: char| matches!(sign, '_' | '=' | '&' | '\\' | '#' | '$' | '%' | '^');
    let named = code
        || text.contains(joins)
        || text.contains("::")
        || text.chars().any(|sign| sign.is_ascii_digit())
        || text.chars().skip(1).any(char::is_uppercase) && text.chars().any(char::is_lowercase);
    let mut parts = Vec::new();
    for (at, part) in text.split('.').enumerate() {
        if at > 0 && !part.is_empty() {
            parts.push("dot".to_owned());
        }
        for part in part.split_inclusive(['/', '@', '+']) {
            let link = part
                .chars()
                .next_back()
                .filter(|sign| matches!(sign, '/' | '@' | '+'));
            let part = part.trim_end_matches(['/', '@', '+']);
            if !part.is_empty() {
                parts.push(if named || !part.contains('-') {
                    if named { name(part) } else { word(part) }
                } else {
                    part.split('-').map(word).collect::<Vec<_>>().join("-")
                });
            }
            match link {
                Some('/') => parts.push("slash".to_owned()),
                Some('@') => parts.push("at".to_owned()),
                Some('+') => parts.push("plus".to_owned()),
                _ => {}
            }
        }
    }
    parts
        .join(" ")
        .chars()
        .filter(|sign| sign.is_alphanumeric() || matches!(sign, ' ' | '\'' | '-'))
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> String {
        say(&[Piece { text, code: false }])
    }

    #[test]
    fn dates_times_versions_prices_and_paths_are_written_as_a_person_says_them() {
        for (written, heard) in [
            (
                "The build finished on 2026-12-02 at 14:30.",
                "The build finished on December second, twenty twenty-six, at two thirty P M.",
            ),
            (
                "Pull request #618 changed 1,927 lines in version 2.1.333.",
                "Pull request six eighteen changed one thousand nine hundred twenty-seven lines in version two point one point three three three.",
            ),
            (
                "It took 3.6 seconds, cost $0.40, and used 57% less memory.",
                "It took three point six seconds, cost forty cents, and used fifty-seven percent less memory.",
            ),
            (
                "Open runtime/src/dosi/engine.rs and docs/SECURITY.md.",
                "Open engine dot R S and security dot M D.",
            ),
            (
                "Meet on Dec 2nd, 2026 at 9:05 AM.",
                "Meet on December second, twenty twenty-six, at nine oh five A M.",
            ),
            (
                "Kodosi runs on iOS 27.2 with the kodosi CLI and E2E encryption.",
                "Kodosi runs on I O S twenty-seven point two with the kodosi C L I and end to end encryption.",
            ),
        ] {
            assert_eq!(said(written), heard);
        }
    }

    #[test]
    fn numbers_read_by_what_they_are() {
        for (written, heard) in [
            (
                "It has 0 errors and 1,000,000 lines.",
                "It has zero errors and one million lines.",
            ),
            (
                "The 3rd run of 21 failed on the 22nd.",
                "The third run of twenty-one failed on the twenty-second.",
            ),
            (
                "3/5 tests passed in 250ms.",
                "three of five tests passed in two hundred fifty milliseconds.",
            ),
            (
                "It took 1m20s and 64.5 MB.",
                "It took one minute twenty seconds and sixty-four point five megabytes.",
            ),
            (
                "That is 2x faster, in ~40 ms.",
                "That is two times faster, in about forty milliseconds.",
            ),
            (
                "It costs $12, $1.50 or $3.5M.",
                "It costs twelve dollars, one dollar fifty or three point five million dollars.",
            ),
            (
                "Since 2019 it used 2026 lines.",
                "Since twenty nineteen it used two thousand twenty-six lines.",
            ),
            (
                "Wait 5 min, 3-5 times, at 1920x1080.",
                "Wait five minutes, three to five times, at nineteen twenty by ten eighty.",
            ),
            (
                "The id is 5470123456789012345.",
                "The I D is five four seven zero one two three four five six seven eight nine zero one two three four five.",
            ),
            (
                "It is -5 now, v2 of 12k.",
                "It is minus five now, version two of twelve thousand.",
            ),
        ] {
            assert_eq!(said(written), heard);
        }
    }

    #[test]
    fn times_say_the_half_of_the_day_only_when_they_know_it() {
        for (written, heard) in [
            ("at 09:05", "at nine oh five"),
            ("at 9:00", "at nine o'clock"),
            ("at 00:15", "at twelve fifteen A M"),
            ("at 12:30pm.", "at twelve thirty P M."),
            (
                "It runs at 6:45 p.m. today.",
                "It runs at six forty-five P M today.",
            ),
            (
                "2026-12-02T14:30:00Z",
                "December second, twenty twenty-six, at two thirty P M",
            ),
        ] {
            assert_eq!(said(written), heard);
        }
    }

    #[test]
    fn names_of_code_read_as_words() {
        for (written, heard) in [
            (
                "Run rust-lint with --no-default-features.",
                "Run rust-lint with no-default-features.",
            ),
            (
                "It calls runs_on_other_computers() in DosiLive.",
                "It calls runs on other computers in Dosi Live.",
            ),
            (
                "See live.rs:120 and package.json.",
                "See live dot R S, line one twenty and package dot jason.",
            ),
            (
                "The api session uses utf8 and h264.",
                "The A P I session uses U T F eight and h two sixty-four.",
            ),
            (
                "Ask the PR's author, e.g. Maria (the owner), etc.",
                "Ask the P R's author, for example Maria, the owner, et cetera.",
            ),
            (
                "WARNING: it is NOT done & I am sure.",
                "warning: it is not done and I am sure.",
            ),
            (
                "Read https://www.example.com/a.b now.",
                "Read example dot com now.",
            ),
            (
                "The src folder has session.details.",
                "The S R C folder has session dot details.",
            ),
        ] {
            assert_eq!(said(written), heard);
        }
        assert_eq!(
            say(&[
                Piece {
                    text: "Run",
                    code: false
                },
                Piece {
                    text: "kodosi session read api-server",
                    code: true
                },
                Piece {
                    text: "now.",
                    code: false
                },
            ]),
            "Run kodosi session read A P I server now."
        );
    }
}
