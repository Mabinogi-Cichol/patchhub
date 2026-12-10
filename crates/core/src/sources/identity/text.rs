use crate::sources::{
    model::{QueryContext, Variant},
    validate,
};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

static ST_CHARACTERS: OnceLock<HashMap<char, char>> = OnceLock::new();
static TS_CHARACTERS: OnceLock<HashMap<char, char>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dictionary {
    St,
    Ts,
}

pub fn convert(text: &str, dictionary: Dictionary) -> String {
    let table = match dictionary {
        Dictionary::St => ST_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/STCharacters.txt"))
        }),
        Dictionary::Ts => TS_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/TSCharacters.txt"))
        }),
    };
    text.chars().map(|c| *table.get(&c).unwrap_or(&c)).collect()
}

fn parse_table(content: &str) -> HashMap<char, char> {
    let mut table = HashMap::new();
    for line in content
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
    {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, targets)) = line.split_once('\t') else {
            continue;
        };
        let mut kc = key.chars();
        let (Some(k), None) = (kc.next(), kc.next()) else {
            continue;
        };
        if let Some(target) = targets
            .split_whitespace()
            .next()
            .and_then(|t| t.chars().next())
        {
            table.insert(k, target);
        }
    }
    table
}

pub fn query_terms(name: &str, aliases: &[String]) -> Vec<String> {
    let names: Vec<String> = std::iter::once(name)
        .chain(aliases.iter().map(String::as_str))
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(256).collect())
        .collect();
    let mut terms = Vec::new();
    let Some(first) = names.first().cloned() else {
        return terms;
    };
    add_term(&mut terms, first.clone());
    if let Some(latin) = names[1..]
        .iter()
        .find(|n| n.bytes().any(|b| b.is_ascii_alphabetic()))
    {
        add_term(&mut terms, latin.clone());
    }
    add_term(&mut terms, convert(&first, Dictionary::St));
    add_term(&mut terms, convert(&first, Dictionary::Ts));
    for n in &names[1..] {
        add_term(&mut terms, n.clone());
    }
    terms
}

fn add_term(terms: &mut Vec<String>, candidate: String) {
    if candidate.is_empty() || terms.len() >= 3 {
        return;
    }
    let key = validate::discovery_normal(&candidate);
    if !terms.iter().any(|t| validate::discovery_normal(t) == key) {
        terms.push(candidate);
    }
}

pub fn game_title(title: &str) -> String {
    let chars: Vec<char> = title.chars().collect();
    for start in 0..=chars.len() {
        let head = skip_ws(&chars, start);
        if chars
            .get(head)
            .is_some_and(|c| matches!(*c, '-' | '–' | '—' | '：' | ':'))
        {
            if let Some(end) = match_title_suffix(&chars, skip_ws(&chars, head + 1)) {
                if skip_ws(&chars, end) == chars.len() {
                    return chars[..start].iter().collect::<String>().trim().to_string();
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

fn match_title_suffix(chars: &[char], i: usize) -> Option<usize> {
    if seq_equals(chars, i, "官方工口")
        && matches!(chars.get(i + 4), Some('补' | '補'))
        && chars.get(i + 5) == Some(&'丁')
    {
        return Some(i + 6);
    }
    if seq_equals(chars, i, "中文") {
        if let Some(end) = match_wuma_suffix(chars, i + 2) {
            return Some(end);
        }
    }
    if let Some(end) = match_wuma_suffix(chars, i) {
        return Some(end);
    }
    if matches!(chars.get(i), Some('补' | '補')) && chars.get(i + 1) == Some(&'丁') {
        return Some(i + 2);
    }
    if seq_equals_ci(chars, i, "patch") && (i == 0 || !is_word_char(chars[i - 1])) {
        return Some(i + 5);
    }
    None
}

fn match_wuma_suffix(chars: &[char], i: usize) -> Option<usize> {
    if matches!(chars.get(i), Some('无' | '無'))
        && matches!(chars.get(i + 1), Some('码' | '碼'))
        && matches!(chars.get(i + 2), Some('补' | '補'))
        && chars.get(i + 3) == Some(&'丁')
    {
        Some(
            i + if chars.get(i + 4) == Some(&'包') {
                5
            } else {
                4
            },
        )
    } else {
        None
    }
}

pub fn variant(title: &str) -> Variant {
    if title.contains("体验版") || title.contains("体驗版") || word_bounded_ci(title, "demo")
    {
        Variant::Demo
    } else if title.contains('+')
        || ["dlc", "expansion", "append", "plus"]
            .iter()
            .any(|k| word_bounded_ci(title, k))
    {
        Variant::Dlc
    } else {
        Variant::Base
    }
}

pub fn base_title(title: &str) -> String {
    let chars: Vec<char> = game_title(title).chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        if matches!(chars[i], '+' | '-' | '–' | '—') {
            out.push(' ');
            i += 1;
            continue;
        }
        if let Some(len) = ["expansion", "dlc", "plus", "append"]
            .iter()
            .find_map(|kw| {
                (seq_equals_ci(&chars, i, kw)
                    && (i == 0 || !is_word_char(chars[i - 1]))
                    && (i + kw.len() == chars.len() || !is_word_char(chars[i + kw.len()])))
                .then_some(kw.len())
            })
        {
            out.push(' ');
            i += len;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out.trim().to_string()
}

pub fn title_relevant(title: &str, query: &QueryContext) -> bool {
    let target: HashSet<String> = std::iter::once(&query.name)
        .chain(&query.name_hints)
        .filter(|n| !n.is_empty())
        .map(|n| validate::discovery_normal(n))
        .collect();
    target.contains(&validate::discovery_normal(&game_title(title)))
        || target.contains(&validate::discovery_normal(&base_title(title)))
}

pub fn aliases(title: &str, blocks: &[String]) -> Vec<String> {
    let mut names = vec![game_title(title)];
    for block in blocks.iter().filter(|b| b.chars().count() < 1000) {
        if let Some(rest) = ["又称", "又稱"].iter().find_map(|p| {
            block
                .strip_prefix(p)?
                .strip_prefix(['：', ':'])
                .map(str::trim_start)
        }) {
            names.extend(rest.split(['·', '・']).map(|p| p.trim().to_string()));
            break;
        }
    }
    let mut seen = HashSet::new();
    names
        .into_iter()
        .filter(|n| !n.is_empty() && n.chars().count() <= 256 && seen.insert(n.clone()))
        .collect()
}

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
        let Some(tail) = path
            .strip_prefix("app/")
            .or_else(|| path.strip_prefix("widget/"))
        else {
            continue;
        };
        let digits: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
        let after = &tail[digits.len()..];
        if digits.is_empty() || (!after.is_empty() && !after.starts_with('/')) {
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

pub fn format(url: &str) -> String {
    let parsed = url::Url::parse(url);
    let path = parsed
        .as_ref()
        .map(url::Url::path)
        .unwrap_or_else(|_| url.split(['?', '#']).next().unwrap_or_default())
        .to_ascii_lowercase();
    if path.ends_with(".exe") {
        "exe"
    } else if path.ends_with(".zip") {
        "zip"
    } else {
        "web"
    }
    .to_string()
}

pub fn versions(text: &str) -> Vec<String> {
    let chars: Vec<char> = strip_passwords(text).chars().collect();
    let (mut result, mut i) = (Vec::new(), 0);
    while i < chars.len() {
        if i > 0 && chars[i - 1].is_ascii_alphanumeric() {
            i += 1;
            continue;
        }
        if let Some((tok, end)) = match_version(&chars, i) {
            if !result.contains(&tok) {
                result.push(tok);
            }
            i = end;
            continue;
        }
        i += 1;
    }
    result
}

fn match_version(chars: &[char], i: usize) -> Option<(String, usize)> {
    let start = if seq_equals_ci(chars, i, "ver") {
        let after = i + 3 + usize::from(chars.get(i + 3) == Some(&'.'));
        skip_ws(chars, after)
    } else if matches!(chars.get(i), Some('v' | 'V')) {
        skip_ws(chars, i + 1)
    } else {
        return None;
    };
    let (mut idx, mut tok, mut groups) = (start, String::new(), 0);
    loop {
        let ds = idx;
        while idx < chars.len() && chars[idx].is_ascii_digit() {
            tok.push(chars[idx]);
            idx += 1;
        }
        if idx == ds {
            return None;
        }
        groups += 1;
        if groups < 5
            && chars.get(idx) == Some(&'.')
            && chars.get(idx + 1).is_some_and(char::is_ascii_digit)
        {
            tok.push('.');
            idx += 1;
        } else {
            break;
        }
    }
    Some((tok, idx))
}

fn strip_passwords(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        if let Some(end) = password_end(&chars, i) {
            i = end;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn password_end(chars: &[char], i: usize) -> Option<usize> {
    let mlen = if seq_equals(chars, i, "提取") {
        2
    } else if chars.get(i) == Some(&'密') {
        1
    } else {
        return None;
    };
    let mut cur = i + mlen;
    if !matches!(chars.get(cur), Some('码' | '碼')) {
        return None;
    }
    cur += 1;
    if matches!(chars.get(cur), Some('：' | ':')) {
        cur += 1;
    }
    cur = skip_ws(chars, cur);
    let vs = cur;
    while cur < chars.len() && (chars[cur].is_ascii_alphanumeric() || chars[cur] == '.') {
        cur += 1;
    }
    (cur > vs).then_some(cur)
}

pub fn date(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len().saturating_sub(3) {
        if chars[i] == '2'
            && chars[i + 1] == '0'
            && chars[i + 2].is_ascii_digit()
            && chars[i + 3].is_ascii_digit()
            && (i == 0 || !is_word_char(chars[i - 1]))
        {
            if let Some(v) = parse_date_at(&chars, i) {
                return Some(v);
            }
        }
    }
    None
}

fn parse_date_at(chars: &[char], i: usize) -> Option<String> {
    let year: u32 = chars[i..i + 4].iter().collect::<String>().parse().ok()?;
    if !matches!(chars.get(i + 4), Some('.' | '/' | '-')) {
        return None;
    }
    let (month, am) = digits_at(chars, i + 5)?;
    if !matches!(chars.get(am), Some('.' | '/' | '-')) {
        return None;
    }
    let (day, ad) = digits_at(chars, am + 1)?;
    if ad < chars.len() && is_word_char(chars[ad]) {
        return None;
    }
    validate::valid_ymd(year, month, day).then(|| format!("{year:04}-{month:02}-{day:02}"))
}

fn digits_at(chars: &[char], start: usize) -> Option<(u32, usize)> {
    let (mut i, mut val) = (start, 0u32);
    while i < chars.len() && chars[i].is_ascii_digit() && i - start < 2 {
        val = val * 10 + (chars[i] as u32 - '0' as u32);
        i += 1;
    }
    (i > start).then_some((val, i))
}

pub fn language(text: &str) -> Vec<String> {
    let mut res = Vec::new();
    if find_ci(text, "/CN/").is_some() || cn_patch(text, "cn") || chinese_without_traditional(text)
    {
        res.push("zh-CN".into());
    }
    if find_ci(text, "/EN/").is_some() || cn_patch(text, "en") || find_ci(text, "english").is_some()
    {
        res.push("en".into());
    }
    if text.contains("繁體中文") || text.contains("繁体中文") || word_bounded_ci(text, "tcn")
    {
        res.push("zh-TW".into());
    }
    if find_ci(text, "/JP/").is_some() || find_ci(text, "japanese").is_some() {
        res.push("ja".into());
    }
    res
}

fn chinese_without_traditional(text: &str) -> bool {
    let mut search = 0;
    while let Some(pos) = text[search..].find("中文") {
        let abs = search + pos;
        if !(text[..abs].ends_with("繁體") || text[..abs].ends_with("繁体")) {
            return true;
        }
        search = abs + "中文".len();
    }
    false
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn skip_ws(chars: &[char], mut i: usize) -> usize {
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}
fn seq_equals(chars: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(o, e)| chars.get(i + o) == Some(&e))
}
fn seq_equals_ci(chars: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(o, e)| chars.get(i + o).is_some_and(|a| a.eq_ignore_ascii_case(&e)))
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
    while let Some(pos) = find_ci(&text[search..], keyword) {
        let abs = search + pos;
        if text[..abs]
            .chars()
            .next_back()
            .is_none_or(|c| !is_word_char(c))
            && text[abs + keyword.len()..]
                .chars()
                .next()
                .is_none_or(|c| !is_word_char(c))
        {
            return true;
        }
        search = abs + keyword.len();
    }
    false
}

fn cn_patch(text: &str, letters: &str) -> bool {
    let mut search = 0;
    while let Some(pos) = find_ci(&text[search..], letters) {
        let abs = search + pos;
        if !text[..abs].chars().next_back().is_some_and(is_word_char) {
            let after = &text[abs + letters.len()..];
            let after = after.strip_prefix([' ', '-']).unwrap_or(after);
            if after
                .get(..5)
                .is_some_and(|p| p.eq_ignore_ascii_case("patch"))
                && !after[5..].chars().next().is_some_and(is_word_char)
            {
                return true;
            }
        }
        search = abs + letters.len();
    }
    false
}

pub(super) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
