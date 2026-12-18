use crate::sources::{
    model::{QueryContext, Variant},
    validate,
};
use std::sync::OnceLock;
use std::{borrow::Cow, collections::HashSet};

static ST_CHARACTERS: OnceLock<Box<[(char, char)]>> = OnceLock::new();
static TS_CHARACTERS: OnceLock<Box<[(char, char)]>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dictionary {
    St,
    Ts,
}

pub fn convert(text: &str, dictionary: Dictionary) -> Cow<'_, str> {
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let table = match dictionary {
        Dictionary::St => ST_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/STCharacters.txt"))
        }),
        Dictionary::Ts => TS_CHARACTERS.get_or_init(|| {
            parse_table(include_str!("../../../resources/opencc/TSCharacters.txt"))
        }),
    };
    Cow::Owned(
        text.chars()
            .map(|c| {
                table
                    .binary_search_by_key(&c, |p| p.0)
                    .map_or(c, |i| table[i].1)
            })
            .collect(),
    )
}

fn parse_table(content: &str) -> Box<[(char, char)]> {
    let mut table: Vec<_> = content
        .lines()
        .rev()
        .filter_map(|line| {
            let (key, targets) = line.split_once('\t')?;
            let mut chars = key.chars();
            let c = chars.next()?;
            if c == '#' || chars.next().is_some() {
                return None;
            }
            Some((c, targets.split_whitespace().next()?.chars().next()?))
        })
        .collect();
    table.sort_by_key(|p| p.0);
    table.dedup_by_key(|p| p.0);
    table.into_boxed_slice()
}

pub fn query_terms(name: &str, aliases: &[String]) -> Vec<String> {
    let mut names = std::iter::once(name)
        .chain(aliases.iter().map(String::as_str))
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(|n| n.chars().take(256).collect::<String>());
    let Some(first) = names.next() else {
        return Vec::new();
    };
    let latin = names
        .clone()
        .find(|n| n.bytes().any(|b| b.is_ascii_alphabetic()));
    let variants = [Dictionary::St, Dictionary::Ts]
        .into_iter()
        .filter_map(|d| match convert(&first, d) {
            Cow::Borrowed(_) => None,
            Cow::Owned(s) => Some(s),
        });
    let mut seen = HashSet::new();
    std::iter::once(first.clone())
        .chain(latin)
        .chain(variants)
        .chain(names)
        .filter(|s| seen.insert(validate::discovery_normal(s)))
        .take(3)
        .collect()
}

pub fn game_title(title: &str) -> String {
    let trimmed = title.trim();
    let suffix = if let Some(rest) = trimmed
        .strip_suffix("丁")
        .and_then(|s| s.strip_suffix(['补', '補']))
    {
        rest.strip_suffix("官方工口")
            .or_else(|| strip_wuma(rest))
            .unwrap_or(rest)
    } else if let Some(rest) = trimmed
        .strip_suffix("丁包")
        .and_then(|s| s.strip_suffix(['补', '補']))
        .and_then(strip_wuma)
    {
        rest
    } else if let Some(rest) = trimmed
        .get(..trimmed.len().saturating_sub(5))
        .filter(|s| trimmed[s.len()..].eq_ignore_ascii_case("patch") && !s.ends_with(is_word_char))
    {
        rest
    } else {
        return trimmed.into();
    };
    let head = suffix.trim_end();
    head.strip_suffix(['-', '–', '—', '：', ':'])
        .unwrap_or(head)
        .trim_end()
        .into()
}

fn strip_wuma(head: &str) -> Option<&str> {
    let rest = head
        .strip_suffix(['码', '碼'])?
        .strip_suffix(['无', '無'])?;
    Some(rest.strip_suffix("中文").unwrap_or(rest))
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
    base_from_clean(&game_title(title))
}
pub(super) fn base_from_clean(title: &str) -> String {
    let chars: Vec<char> = title.chars().collect();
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
    } else if path.ends_with(".7z") {
        "7z"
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
    let mut end = start;
    for group in 1..=5 {
        if !chars.get(end).is_some_and(char::is_ascii_digit) {
            return None;
        }
        while chars.get(end).is_some_and(char::is_ascii_digit) {
            end += 1;
        }
        if group == 5
            || chars.get(end) != Some(&'.')
            || !chars.get(end + 1).is_some_and(char::is_ascii_digit)
        {
            break;
        }
        end += 1;
    }
    Some((chars[start..end].iter().collect(), end))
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
    text.match_indices("中文")
        .any(|(i, _)| !text[..i].ends_with("繁體") && !text[..i].ends_with("繁体"))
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
    haystack
        .as_bytes()
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

pub(super) fn word_bounded_ci(text: &str, keyword: &str) -> bool {
    text.to_ascii_lowercase()
        .match_indices(keyword)
        .any(|(i, _)| {
            !text[..i].ends_with(is_word_char)
                && !text[i + keyword.len()..].starts_with(is_word_char)
        })
}

fn cn_patch(text: &str, letters: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.match_indices(letters).any(|(i, _)| {
        let after = &lower[i + letters.len()..];
        let after = after.strip_prefix([' ', '-']).unwrap_or(after);
        !lower[..i].ends_with(is_word_char)
            && after
                .strip_prefix("patch")
                .is_some_and(|s| !s.starts_with(is_word_char))
    })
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
