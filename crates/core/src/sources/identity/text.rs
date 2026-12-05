use crate::sources::{
    model::{QueryContext, Variant},
    validate,
};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

// ---- script conversion (OpenCC) ------------------------------------------

static ST_CHARACTERS: OnceLock<HashMap<char, char>> = OnceLock::new();
static TS_CHARACTERS: OnceLock<HashMap<char, char>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dictionary {
    /// Simplified -> Traditional (`STCharacters.txt`).
    St,
    /// Traditional -> Simplified (`TSCharacters.txt`).
    Ts,
}

/// Port of `discovery.py::_convert`: each character's first listed conversion.
pub fn convert(text: &str, dictionary: Dictionary) -> String {
    let table = match dictionary {
        Dictionary::St => ST_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/STCharacters.txt"))
        }),
        Dictionary::Ts => TS_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/TSCharacters.txt"))
        }),
    };
    text.chars()
        .map(|character| *table.get(&character).unwrap_or(&character))
        .collect()
}

fn parse_table(content: &str) -> HashMap<char, char> {
    let mut table = HashMap::new();
    for line in content.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, targets)) = line.split_once('\t') else {
            continue;
        };
        // Only single-character keys are reachable through per-character lookup.
        if key.chars().count() != 1 {
            continue;
        }
        let key = key.chars().next().expect("single char key");
        // Python uses `targets.split()[0]` (the first whitespace-delimited token).
        let target = targets
            .split_whitespace()
            .next()
            .and_then(|target| target.chars().next());
        if let Some(target) = target {
            table.insert(key, target);
        }
    }
    table
}

/// Port of `discovery.py::query_terms`: at most three terms (name, a Latin
/// alias, then script conversions), deduped by [`validate::discovery_normal`].
pub fn query_terms(name: &str, aliases: &[String]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    names.push(name.to_string());
    names.extend(aliases.iter().cloned());
    let names: Vec<String> = names
        .into_iter()
        .filter(|name| !name.trim().is_empty())
        .map(|name| name.trim().chars().take(256).collect::<String>())
        .collect();

    let mut terms: Vec<String> = Vec::new();
    let Some(first) = names.first().cloned() else {
        return terms;
    };
    add_term(&mut terms, first.clone());
    for name in &names[1..] {
        if contains_ascii_alpha(name) {
            add_term(&mut terms, name.clone());
            break;
        }
    }
    add_term(&mut terms, convert(&first, Dictionary::St));
    add_term(&mut terms, convert(&first, Dictionary::Ts));
    for name in &names[1..] {
        add_term(&mut terms, name.clone());
    }
    terms
}

fn add_term(terms: &mut Vec<String>, candidate: String) {
    if candidate.is_empty() {
        return;
    }
    let key = validate::discovery_normal(&candidate);
    if terms
        .iter()
        .any(|term| validate::discovery_normal(term) == key)
    {
        return;
    }
    if terms.len() < 3 {
        terms.push(candidate);
    }
}

// ---- title / variant -----------------------------------------------------

/// Port of `discovery.py::game_title`: strip one established descriptive suffix.
pub fn game_title(title: &str) -> String {
    let chars: Vec<char> = title.chars().collect();
    for start in 0..=chars.len() {
        let head = skip_ws(&chars, start);
        // The optional separator is tried before the bare alternative (greedy).
        if let Some(separator) = chars.get(head) {
            if matches!(*separator, '-' | '–' | '—' | '：' | ':') {
                let after = skip_ws(&chars, head + 1);
                if let Some(end) = match_title_suffix(&chars, after) {
                    if skip_ws(&chars, end) == chars.len() {
                        return chars[..start].iter().collect::<String>().trim().to_string();
                    }
                }
            }
        }
        if let Some(end) = match_title_suffix(&chars, head) {
            if skip_ws(&chars, end) == chars.len() {
                return chars[..start].iter().collect::<String>().trim().to_string();
            }
        }
    }
    title.trim().to_string()
}

fn match_title_suffix(chars: &[char], index: usize) -> Option<usize> {
    // 官方工口[补補]丁
    if seq_equals(chars, index, "官方工口") {
        if let Some(bu) = chars.get(index + 4) {
            if matches!(*bu, '补' | '補') && chars.get(index + 5) == Some(&'丁') {
                return Some(index + 6);
            }
        }
    }
    // 中文[无無][码碼][补補]丁(包)?
    if seq_equals(chars, index, "中文") {
        if let Some(end) = match_wuma_suffix(chars, index + 2) {
            return Some(end);
        }
    }
    // [无無][码碼][补補]丁(包)?
    if let Some(end) = match_wuma_suffix(chars, index) {
        return Some(end);
    }
    // [补補]丁
    if let Some(bu) = chars.get(index) {
        if matches!(*bu, '补' | '補') && chars.get(index + 1) == Some(&'丁') {
            return Some(index + 2);
        }
    }
    // \bpatch
    if seq_equals_ci(chars, index, "patch") && (index == 0 || !is_word_char(chars[index - 1])) {
        return Some(index + 5);
    }
    None
}

fn match_wuma_suffix(chars: &[char], index: usize) -> Option<usize> {
    match chars.get(index) {
        Some(c) if matches!(*c, '无' | '無') => {}
        _ => return None,
    }
    match chars.get(index + 1) {
        Some(c) if matches!(*c, '码' | '碼') => {}
        _ => return None,
    }
    match chars.get(index + 2) {
        Some(c) if matches!(*c, '补' | '補') => {}
        _ => return None,
    }
    if chars.get(index + 3) != Some(&'丁') {
        return None;
    }
    if chars.get(index + 4) == Some(&'包') {
        Some(index + 5)
    } else {
        Some(index + 4)
    }
}

/// Port of `discovery.py::_variant`.
pub fn variant(title: &str) -> Variant {
    if demo_title(title) {
        return Variant::Demo;
    }
    if dlc_title(title) {
        return Variant::Dlc;
    }
    Variant::Base
}

fn demo_title(title: &str) -> bool {
    if title.contains("体验版") || title.contains("体驗版") {
        return true;
    }
    word_bounded_ci(title, "demo")
}

fn dlc_title(title: &str) -> bool {
    if title.contains('+') {
        return true;
    }
    ["dlc", "expansion", "append", "plus"]
        .iter()
        .any(|keyword| word_bounded_ci(title, keyword))
}

/// Port of `discovery.py::_base_title`: replace `+`, dashes and DLC keywords
/// with spaces, then trim.
pub fn base_title(title: &str) -> String {
    let cleaned = game_title(title);
    let chars: Vec<char> = cleaned.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        let character = chars[index];
        if matches!(character, '+' | '-' | '–' | '—') {
            out.push(' ');
            index += 1;
            continue;
        }
        let mut consumed = None;
        for keyword in ["expansion", "dlc", "plus", "append"] {
            if seq_equals_ci(&chars, index, keyword)
                && (index == 0 || !is_word_char(chars[index - 1]))
                && (index + keyword.len() == chars.len()
                    || !is_word_char(chars[index + keyword.len()]))
            {
                consumed = Some(keyword.len());
                break;
            }
        }
        if let Some(len) = consumed {
            out.push(' ');
            index += len;
            continue;
        }
        out.push(character);
        index += 1;
    }
    out.trim().to_string()
}

/// Port of `discovery.py::_title_relevant`. `QueryContext` has no `aliases`
/// field, so only `name` + `name_hints` participate.
pub fn title_relevant(title: &str, query: &QueryContext) -> bool {
    let mut target: HashSet<String> = HashSet::new();
    for name in std::iter::once(&query.name).chain(query.name_hints.iter()) {
        if !name.is_empty() {
            target.insert(validate::discovery_normal(name));
        }
    }
    target.contains(&validate::discovery_normal(&game_title(title)))
        || target.contains(&validate::discovery_normal(&base_title(title)))
}

/// Port of `discovery.py::_aliases`, taking text blocks instead of DOM nodes.
pub fn aliases(title: &str, blocks: &[String]) -> Vec<String> {
    let mut names: Vec<String> = vec![game_title(title)];
    for block in blocks {
        if block.chars().count() >= 1000 {
            continue;
        }
        if let Some(rest) = strip_alias_prefix(block) {
            for part in rest.split(['·', '・']) {
                names.push(part.trim().to_string());
            }
            break;
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for name in names {
        if !name.is_empty() && name.chars().count() <= 256 && seen.insert(name.clone()) {
            out.push(name);
        }
    }
    out
}

fn strip_alias_prefix(block: &str) -> Option<&str> {
    for prefix in ["又称", "又稱"] {
        if let Some(rest) = block.strip_prefix(prefix) {
            let rest = rest.strip_prefix(['：', ':'])?;
            return Some(rest.trim_start());
        }
    }
    None
}

/// Port of `discovery.py::_steam_ids`, taking link hrefs (and iframe srcs).
pub fn steam_ids(links: &[String]) -> Vec<u32> {
    let mut ids = Vec::new();
    for link in links {
        let Ok(parsed) = url::Url::parse(link) else {
            continue;
        };
        if parsed.scheme() != "https" || parsed.host_str() != Some("store.steampowered.com") {
            continue;
        }
        let path = parsed.path().trim_start_matches('/');
        let tail = if let Some(tail) = path.strip_prefix("app/") {
            tail
        } else if let Some(tail) = path.strip_prefix("widget/") {
            tail
        } else {
            continue;
        };
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            continue;
        }
        let after = &tail[digits.len()..];
        if !after.is_empty() && !after.starts_with('/') {
            continue;
        }
        if let Ok(id) = digits.parse::<u32>() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

/// Port of `discovery.py::_format`.
pub fn format(url: &str) -> String {
    let parsed = url::Url::parse(url);
    let path = parsed
        .as_ref()
        .map(url::Url::path)
        .unwrap_or_else(|_| url.split(['?', '#']).next().unwrap_or_default());
    let path = path.to_ascii_lowercase();
    if path.ends_with(".exe") {
        "exe".to_string()
    } else if path.ends_with(".zip") {
        "zip".to_string()
    } else {
        "web".to_string()
    }
}

/// Port of `discovery.py::_versions` (share passwords are stripped first).
pub fn versions(text: &str) -> Vec<String> {
    let cleaned = strip_passwords(text);
    let chars: Vec<char> = cleaned.chars().collect();
    let mut result: Vec<String> = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        // Python's negative lookbehind is `(?<![A-Za-z0-9])` (no underscore).
        if index > 0 && chars[index - 1].is_ascii_alphanumeric() {
            index += 1;
            continue;
        }
        if let Some((token, end)) = match_version(&chars, index) {
            if !result.contains(&token) {
                result.push(token);
            }
            index = end;
            continue;
        }
        index += 1;
    }
    result
}

fn match_version(chars: &[char], index: usize) -> Option<(String, usize)> {
    let mut cursor = None;
    if seq_equals_ci(chars, index, "ver") {
        let mut after = index + 3;
        if chars.get(after) == Some(&'.') {
            after += 1;
        }
        cursor = Some(skip_ws(chars, after));
    } else if matches!(chars.get(index), Some(c) if *c == 'v' || *c == 'V') {
        cursor = Some(skip_ws(chars, index + 1));
    }
    let start = cursor?;
    let (token, end) = parse_version_number(chars, start)?;
    Some((token, end))
}

fn parse_version_number(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut index = start;
    let mut token = String::new();
    let mut groups = 0;
    loop {
        let digits_start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            token.push(chars[index]);
            index += 1;
        }
        if index == digits_start {
            return None;
        }
        groups += 1;
        if groups >= 5 {
            break;
        }
        if chars.get(index) == Some(&'.')
            && matches!(chars.get(index + 1), Some(next) if next.is_ascii_digit())
        {
            token.push('.');
            index += 1;
        } else {
            break;
        }
    }
    Some((token, index))
}

fn strip_passwords(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if let Some(end) = password_end(&chars, index) {
            index = end;
            continue;
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn password_end(chars: &[char], index: usize) -> Option<usize> {
    let marker_len = if seq_equals(chars, index, "提取") {
        2
    } else if chars.get(index) == Some(&'密') {
        1
    } else {
        return None;
    };
    let mut cursor = index + marker_len;
    if !matches!(chars.get(cursor), Some(c) if *c == '码' || *c == '碼') {
        return None;
    }
    cursor += 1;
    if matches!(chars.get(cursor), Some(c) if *c == '：' || *c == ':') {
        cursor += 1;
    }
    cursor = skip_ws(chars, cursor);
    let value_start = cursor;
    while cursor < chars.len() && (chars[cursor].is_ascii_alphanumeric() || chars[cursor] == '.') {
        cursor += 1;
    }
    if cursor > value_start {
        Some(cursor)
    } else {
        None
    }
}

/// Port of `discovery.py::_date`.
pub fn date(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index + 4 <= chars.len() {
        if chars[index] == '2'
            && chars[index + 1] == '0'
            && chars[index + 2].is_ascii_digit()
            && chars[index + 3].is_ascii_digit()
            && (index == 0 || !is_word_char(chars[index - 1]))
        {
            if let Some(value) = parse_date_at(&chars, index) {
                return Some(value);
            }
        }
        index += 1;
    }
    None
}

fn parse_date_at(chars: &[char], index: usize) -> Option<String> {
    let year: u32 = chars[index..index + 4]
        .iter()
        .collect::<String>()
        .parse()
        .ok()?;
    if !matches!(chars.get(index + 4), Some(c) if matches!(*c, '.' | '/' | '-')) {
        return None;
    }
    let (month, after_month) = digits_at(chars, index + 5)?;
    if !matches!(chars.get(after_month), Some(c) if matches!(*c, '.' | '/' | '-')) {
        return None;
    }
    let (day, after_day) = digits_at(chars, after_month + 1)?;
    if after_day < chars.len() && is_word_char(chars[after_day]) {
        return None;
    }
    if !valid_date(year, month, day) {
        return None;
    }
    Some(format!("{:04}-{:02}-{:02}", year, month, day))
}

fn digits_at(chars: &[char], start: usize) -> Option<(u32, usize)> {
    let mut index = start;
    let mut value = 0_u32;
    while index < chars.len() && chars[index].is_ascii_digit() && index - start < 2 {
        value = value * 10 + (chars[index] as u32 - '0' as u32);
        index += 1;
    }
    if index == start {
        None
    } else {
        Some((value, index))
    }
}

fn valid_date(year: u32, month: u32, day: u32) -> bool {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return false;
    }
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    day <= days
}

/// Port of `discovery.py::_language`: fixed order, case-insensitive.
pub fn language(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    if find_ci(text, "/CN/").is_some()
        || cn_patch(text, "cn")
        || chinese_without_traditional_lookbehind(text)
    {
        result.push("zh-CN".to_string());
    }
    if find_ci(text, "/EN/").is_some() || cn_patch(text, "en") || find_ci(text, "english").is_some()
    {
        result.push("en".to_string());
    }
    if text.contains("繁體中文") || text.contains("繁体中文") || word_bounded_ci(text, "tcn")
    {
        result.push("zh-TW".to_string());
    }
    if find_ci(text, "/JP/").is_some() || find_ci(text, "japanese").is_some() {
        result.push("ja".to_string());
    }
    result
}

fn chinese_without_traditional_lookbehind(text: &str) -> bool {
    let mut search = 0;
    while let Some(position) = text[search..].find("中文") {
        let absolute = search + position;
        let before = &text[..absolute];
        if !(before.ends_with("繁體") || before.ends_with("繁体")) {
            return true;
        }
        search = absolute + "中文".len();
    }
    false
}

// ---- small string primitives ---------------------------------------------

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_ws(chars: &[char], mut index: usize) -> usize {
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    index
}

fn seq_equals(chars: &[char], index: usize, pattern: &str) -> bool {
    pattern
        .chars()
        .enumerate()
        .all(|(offset, expected)| chars.get(index + offset) == Some(&expected))
}

fn seq_equals_ci(chars: &[char], index: usize, pattern: &str) -> bool {
    pattern.chars().enumerate().all(|(offset, expected)| {
        chars
            .get(index + offset)
            .is_some_and(|actual| actual.eq_ignore_ascii_case(&expected))
    })
}

fn contains_ascii_alpha(text: &str) -> bool {
    text.bytes().any(|b| b.is_ascii_alphabetic())
}

pub(super) fn find_ci(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_ascii() {
        haystack
            .to_ascii_lowercase()
            .find(&needle.to_ascii_lowercase())
    } else {
        haystack.find(needle)
    }
}

pub(super) fn word_bounded_ci(text: &str, keyword: &str) -> bool {
    let mut search = 0;
    while let Some(position) = find_ci(&text[search..], keyword) {
        let absolute = search + position;
        let before = text[..absolute].chars().next_back();
        let after = text[absolute + keyword.len()..].chars().next();
        if before.is_none_or(|c| !is_word_char(c)) && after.is_none_or(|c| !is_word_char(c)) {
            return true;
        }
        search = absolute + keyword.len();
    }
    false
}

fn cn_patch(text: &str, letters: &str) -> bool {
    let mut search = 0;
    while let Some(position) = find_ci(&text[search..], letters) {
        let absolute = search + position;
        let before_ok = !text[..absolute]
            .chars()
            .next_back()
            .is_some_and(is_word_char);
        if before_ok {
            let after = &text[absolute + letters.len()..];
            let after = after
                .strip_prefix(' ')
                .or_else(|| after.strip_prefix('-'))
                .unwrap_or(after);
            if let Some(rest) = strip_prefix_ci(after, "patch") {
                if !rest.chars().next().is_some_and(is_word_char) {
                    return true;
                }
            }
        }
        search = absolute + letters.len();
    }
    false
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let candidate = text.get(..prefix.len())?;
    if candidate.eq_ignore_ascii_case(prefix) {
        Some(&text[prefix.len()..])
    } else {
        None
    }
}

pub(super) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                out.push((high << 4) | low);
                index += 3;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
