//! Bounded, independent parser for Steam's V28/V29 appinfo cache.
//! Only requested payloads are decoded; malformed containers fail atomically.

use std::collections::{HashMap, HashSet};
use std::io::{BufReader, Read, Seek, SeekFrom};

const V28: u32 = 0x0756_4428;
const V29: u32 = 0x0756_4429;
const V2A: u32 = 0x0756_442A;
const V2A_HEADER_BYTES: u64 = 44;
const V2A_ENTRY_BYTES: u64 = 80;
const V2A_PAYLOAD_PREFIX_BYTES: u64 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedName {
    pub name: String,
    pub language: Option<String>,
    pub dlc_appids: Vec<u32>,
}

#[derive(Clone, Copy)]
struct Limits {
    file: u64,
    payload: u64,
    keys: usize,
    key_bytes: usize,
    string: usize,
    depth: usize,
    nodes: usize,
}

const LIMITS: Limits = Limits {
    file: 256 * 1024 * 1024,
    payload: 16 * 1024 * 1024,
    keys: 65_536,
    key_bytes: 8 * 1024 * 1024,
    string: 1024 * 1024,
    depth: 64,
    nodes: 262_144,
};

pub(crate) fn parse_names<R: Read + Seek>(
    reader: &mut R,
    targets: &HashSet<u32>,
    language: Option<&str>,
) -> Result<HashMap<u32, ResolvedName>, String> {
    parse_with_limits(reader, targets, language, LIMITS)
}

fn io_error(error: std::io::Error) -> String {
    format!("appinfo I/O: {error}")
}

fn read_u32(reader: &mut impl Read) -> Result<u32, String> {
    let mut bytes = [0; 4];
    reader.read_exact(&mut bytes).map_err(io_error)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_key_table<R: Read>(
    reader: &mut R,
    count: usize,
    table_bytes: u64,
    limits: Limits,
) -> Result<Vec<String>, String> {
    if count > limits.keys || table_bytes > limits.key_bytes as u64 {
        return Err("appinfo key table exceeds limits".into());
    }
    if count == 0 {
        return if table_bytes == 0 {
            Ok(Vec::new())
        } else {
            Err("trailing appinfo key table bytes".into())
        };
    }
    if (count as u64) > table_bytes {
        return Err("appinfo key count out of bounds".into());
    }
    let mut buffered = BufReader::new(reader.by_ref().take(table_bytes));
    let mut keys = Vec::with_capacity(count);
    let mut total = 0usize;
    for _ in 0..count {
        let mut value = Vec::new();
        loop {
            let mut byte = [0];
            buffered.read_exact(&mut byte).map_err(io_error)?;
            total = total.checked_add(1).ok_or("appinfo key byte overflow")?;
            if total > limits.key_bytes {
                return Err("appinfo key table exceeds byte limit".into());
            }
            if byte[0] == 0 {
                break;
            }
            if value.len() >= limits.string {
                return Err("appinfo key exceeds string limit".into());
            }
            value.push(byte[0]);
        }
        keys.push(String::from_utf8(value).map_err(|_| "invalid UTF-8 key")?);
    }
    if total as u64 != table_bytes {
        return Err("trailing appinfo key table bytes".into());
    }
    Ok(keys)
}

fn read_name(
    reader: &mut impl Read,
    length: u64,
    keys: Option<&[String]>,
    language: Option<&str>,
    limits: Limits,
) -> Result<Option<ResolvedName>, String> {
    let size =
        usize::try_from(length).map_err(|_| "appinfo payload allocation overflow".to_owned())?;
    let mut payload = vec![0; size];
    reader.read_exact(&mut payload).map_err(io_error)?;
    Ok(decode_name(&payload, keys, language, limits).ok().flatten())
}

fn check_length(reader: &mut impl Seek, length: u64) -> Result<(), String> {
    if reader.seek(SeekFrom::End(0)).map_err(io_error)? != length {
        return Err("appinfo length changed while reading".into());
    }
    Ok(())
}

fn parse_v2a<R: Read + Seek>(
    reader: &mut R,
    length: u64,
    targets: &HashSet<u32>,
    language: Option<&str>,
    limits: Limits,
) -> Result<HashMap<u32, ResolvedName>, String> {
    if length < V2A_HEADER_BYTES {
        return Err("truncated appinfo header".into());
    }
    let bucket_index = read_u32(reader)?;
    let bucket_count = read_u32(reader)?;
    let app_count = read_u32(reader)?;
    let dir_bytes = u64::from(read_u32(reader)?);
    let key_count = usize::try_from(read_u32(reader)?)
        .map_err(|_| "appinfo key count out of bounds".to_owned())?;
    let key_bytes = u64::from(read_u32(reader)?);
    let data_bytes = u64::from(read_u32(reader)?);
    let _dir_keys_crc = read_u32(reader)?;
    let _header_crc = read_u32(reader)?;

    if bucket_count == 0 || bucket_index >= bucket_count {
        return Err("invalid appinfo bucket header".into());
    }
    let expected_dir = u64::from(app_count)
        .checked_mul(V2A_ENTRY_BYTES)
        .ok_or("appinfo directory size overflow")?;
    if dir_bytes != expected_dir {
        return Err("appinfo directory size mismatch".into());
    }
    if key_count > limits.keys || key_bytes > limits.key_bytes as u64 {
        return Err("appinfo key table exceeds limits".into());
    }
    let keys_start = V2A_HEADER_BYTES
        .checked_add(dir_bytes)
        .ok_or("appinfo offset overflow")?;
    let data_start = keys_start
        .checked_add(key_bytes)
        .ok_or("appinfo offset overflow")?;
    let total_end = data_start
        .checked_add(data_bytes)
        .ok_or("appinfo offset overflow")?;
    if total_end != length {
        return Err("appinfo file size mismatch".into());
    }

    let mut matched = Vec::new();
    {
        let mut dir_reader = BufReader::new(reader.by_ref().take(dir_bytes));
        for _ in 0..app_count {
            let mut entry = [0u8; V2A_ENTRY_BYTES as usize];
            dir_reader.read_exact(&mut entry).map_err(io_error)?;
            let appid = u32::from_le_bytes(entry[0..4].try_into().unwrap());
            let payload_offset = u64::from(u32::from_le_bytes(entry[4..8].try_into().unwrap()));
            let payload_size = u64::from(u32::from_le_bytes(entry[8..12].try_into().unwrap()));
            let payload_end = payload_offset
                .checked_add(payload_size)
                .ok_or("appinfo entry offset overflow")?;
            if payload_size < V2A_PAYLOAD_PREFIX_BYTES || payload_end > data_bytes {
                return Err("appinfo entry payload out of bounds".into());
            }
            if targets.contains(&appid) {
                matched.push((appid, payload_offset, payload_size));
            }
        }
    }

    if matched.is_empty() {
        check_length(reader, length)?;
        return Ok(HashMap::new());
    }

    reader.seek(SeekFrom::Start(keys_start)).map_err(io_error)?;
    let keys = read_key_table(reader, key_count, key_bytes, limits)?;
    let mut names = HashMap::new();
    for (appid, payload_offset, payload_size) in matched {
        // Duplicate entries must not retain an earlier partial/stale result.
        names.remove(&appid);
        let vdf_len = payload_size - V2A_PAYLOAD_PREFIX_BYTES;
        if vdf_len <= limits.payload {
            let vdf_offset = data_start
                .checked_add(payload_offset)
                .and_then(|pos| pos.checked_add(V2A_PAYLOAD_PREFIX_BYTES))
                .ok_or("appinfo payload offset overflow")?;
            reader.seek(SeekFrom::Start(vdf_offset)).map_err(io_error)?;
            if let Some(name) = read_name(reader, vdf_len, Some(&keys), language, limits)? {
                names.insert(appid, name);
            }
        }
    }
    check_length(reader, length)?;
    Ok(names)
}

fn parse_with_limits<R: Read + Seek>(
    reader: &mut R,
    targets: &HashSet<u32>,
    language: Option<&str>,
    limits: Limits,
) -> Result<HashMap<u32, ResolvedName>, String> {
    let length = reader.seek(SeekFrom::End(0)).map_err(io_error)?;
    if length > limits.file || length < 12 {
        return Err("appinfo file size out of bounds".into());
    }
    reader.seek(SeekFrom::Start(0)).map_err(io_error)?;
    let version = read_u32(reader)?;
    let _universe = read_u32(reader)?;
    if version == V2A {
        return parse_v2a(reader, length, targets, language, limits);
    }
    let (start, entries_end, keys) = match version {
        V28 => (8, length - 4, None),
        V29 => {
            let mut bytes = [0; 8];
            reader.read_exact(&mut bytes).map_err(io_error)?;
            // Offsets are signed on disk; negative values must never become seeks.
            let offset = i64::from_le_bytes(bytes);
            let offset = u64::try_from(offset)
                .map_err(|_| "negative appinfo key table offset".to_owned())?;
            if offset < 20 || offset > length.saturating_sub(4) {
                return Err("appinfo key table offset out of bounds".into());
            }
            let table_bytes = length - offset;
            if table_bytes - 4 > limits.key_bytes as u64 {
                return Err("appinfo key table exceeds byte limit".into());
            }
            reader.seek(SeekFrom::Start(offset)).map_err(io_error)?;
            let count = read_u32(reader)?;
            let count =
                usize::try_from(count).map_err(|_| "appinfo key count out of bounds".to_owned())?;
            let keys = read_key_table(reader, count, table_bytes - 4, limits)?;
            (16, offset - 4, Some(keys))
        }
        _ => return Err("unsupported appinfo version".into()),
    };

    let mut names = HashMap::new();
    let mut offset = start;
    loop {
        if offset > entries_end {
            return Err("missing appinfo terminator".into());
        }
        reader.seek(SeekFrom::Start(offset)).map_err(io_error)?;
        let appid = read_u32(reader)?;
        if appid == 0 {
            if offset != entries_end {
                return Err("early appinfo terminator".into());
            }
            break;
        }
        if entries_end - offset < 68 {
            return Err("truncated appinfo entry header".into());
        }
        let size = u64::from(read_u32(reader)?);
        let payload_length = size.checked_sub(60).ok_or("invalid appinfo entry size")?;
        let next = offset
            .checked_add(8)
            .and_then(|offset| offset.checked_add(size))
            .ok_or("appinfo entry offset overflow")?;
        if next > entries_end {
            return Err("appinfo entry crosses terminator".into());
        }
        if targets.contains(&appid) {
            // Duplicate entries must not retain an earlier partial/stale result.
            names.remove(&appid);
            if payload_length <= limits.payload {
                reader
                    .seek(SeekFrom::Start(
                        offset.checked_add(68).ok_or("offset overflow")?,
                    ))
                    .map_err(io_error)?;
                if let Some(name) =
                    read_name(reader, payload_length, keys.as_deref(), language, limits)?
                {
                    names.insert(appid, name);
                }
            }
        }
        offset = next;
    }
    // Detect in-place truncation/growth while using the same handle.
    check_length(reader, length)?;
    Ok(names)
}

#[derive(Debug)]
enum Value<'a> {
    Object(Vec<(&'a str, Value<'a>)>),
    Text(&'a str),
    Integer(u32),
    Scalar,
}

impl<'a> Value<'a> {
    fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(children) => children
                .iter()
                .rev()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    pub(crate) fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value.trim()).filter(|value| !value.is_empty()),
            _ => None,
        }
    }
}

struct Decoder<'a> {
    source: &'a [u8],
    keys: Option<&'a [String]>,
    pos: usize,
    nodes: usize,
    limits: Limits,
}

impl<'a> Decoder<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(length).ok_or("VDF offset overflow")?;
        let value = self
            .source
            .get(self.pos..end)
            .ok_or("truncated binary VDF")?;
        self.pos = end;
        Ok(value)
    }

    fn cstring(&mut self) -> Result<&'a str, String> {
        let remaining = self.source.get(self.pos..).ok_or("invalid VDF offset")?;
        let search_length = remaining.len().min(self.limits.string.saturating_add(1));
        let length = remaining[..search_length]
            .iter()
            .position(|byte| *byte == 0)
            .ok_or("unterminated or oversized VDF string")?;
        let value = self.take(length)?;
        self.take(1)?;
        std::str::from_utf8(value).map_err(|_| "invalid UTF-8 VDF string".into())
    }

    fn key(&mut self) -> Result<&'a str, String> {
        if let Some(keys) = self.keys {
            let index = i32::from_le_bytes(self.take(4)?.try_into().unwrap());
            let index = usize::try_from(index).map_err(|_| "negative VDF key index")?;
            keys.get(index)
                .map(String::as_str)
                .ok_or_else(|| "VDF key index out of bounds".into())
        } else {
            self.cstring()
        }
    }

    pub(crate) fn object(&mut self, depth: usize) -> Result<Value<'a>, String> {
        if depth > self.limits.depth {
            return Err("binary VDF nesting limit exceeded".into());
        }
        let mut children = Vec::new();
        loop {
            let tag = self.take(1)?[0];
            if tag == 8 {
                return Ok(Value::Object(children));
            }
            self.nodes = self.nodes.checked_add(1).ok_or("VDF node overflow")?;
            if self.nodes > self.limits.nodes {
                return Err("binary VDF node limit exceeded".into());
            }
            let key = self.key()?;
            let value = match tag {
                0 => self.object(depth.checked_add(1).ok_or("VDF depth overflow")?)?,
                1 => Value::Text(self.cstring()?),
                2 => Value::Integer(u32::from_le_bytes(self.take(4)?.try_into().unwrap())),
                3 | 4 | 6 => {
                    self.take(4)?;
                    Value::Scalar
                }
                // No verified appinfo wide-string layout: fail the whole entry.
                5 => return Err("unsupported binary VDF wide string".into()),
                7 | 10 => {
                    self.take(8)?;
                    Value::Scalar
                }
                _ => return Err("unknown binary VDF tag".into()),
            };
            children.push((key, value));
        }
    }
}

fn decode_name(
    source: &[u8],
    keys: Option<&[String]>,
    language: Option<&str>,
    limits: Limits,
) -> Result<Option<ResolvedName>, String> {
    let mut decoder = Decoder {
        source,
        keys,
        pos: 0,
        nodes: 0,
        limits,
    };
    let root = decoder.object(0)?;
    if decoder.pos != source.len() {
        return Err("trailing binary VDF bytes".into());
    }
    let Some(appinfo) = root.get("appinfo") else {
        return Ok(None);
    };
    let Some(common) = appinfo.get("common") else {
        return Ok(None);
    };
    let mut dlc_appids: Vec<u32> = match appinfo
        .get("extended")
        .and_then(|value| value.get("listofdlc"))
    {
        Some(Value::Integer(id)) if *id != 0 => vec![*id],
        Some(Value::Text(ids)) => ids
            .split(',')
            .filter_map(|id| id.trim().parse().ok())
            .filter(|&id| id != 0)
            .collect(),
        _ => Vec::new(),
    };
    dlc_appids.sort_unstable();
    dlc_appids.dedup();
    let localized = language
        .filter(|value| !value.is_empty())
        .and_then(|language| {
            let name = common
                .get("name_localized")
                .and_then(|value| value.get(language))
                .and_then(Value::text)
                .or_else(|| {
                    let value = common.get("localization")?.get(language)?;
                    value.text().or_else(|| value.get("name")?.text())
                })?;
            Some((name, Some(language.to_owned())))
        });
    let resolved = localized.or_else(|| Some((common.get("name")?.text()?, None)));
    Ok(resolved.map(|(name, language)| ResolvedName {
        name: name.into(),
        language,
        dlc_appids,
    }))
}
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    const APPID: u32 = 2_303_800;
    const V29_SAMPLE: &[u8] =
        include_bytes!("../tests/fixtures/localized-game-names/v29-real-name-subtree.vdf");
    const V28_SAMPLE: &[u8] =
        include_bytes!("../tests/fixtures/localized-game-names/v28-synthetic-name-subtree.vdf");

    fn named_payload(name: &str) -> Vec<u8> {
        payload(vec![text("name", name)])
    }
    fn entry(data: Vec<u8>) -> Vec<u8> {
        container(vec![(APPID, data)])
    }
    fn decoded(data: &[u8], lang: Option<&str>) -> ResolvedName {
        parse(data, lang).unwrap().remove(&APPID).unwrap()
    }
    fn assert_name(actual: ResolvedName, name: &str, language: Option<&str>, dlc: &[u32]) {
        assert_eq!(actual.name, name);
        assert_eq!(actual.language.as_deref(), language);
        assert_eq!(actual.dlc_appids, dlc);
    }
    fn replace_bytes(src: &[u8], offset: usize, bytes: &[u8]) -> Vec<u8> {
        let mut data = src.to_vec();
        data[offset..offset + bytes.len()].copy_from_slice(bytes);
        data
    }
    fn targets() -> HashSet<u32> {
        HashSet::from([APPID])
    }
    fn parse(src: &[u8], lang: Option<&str>) -> Result<HashMap<u32, ResolvedName>, String> {
        parse_names(&mut Cursor::new(src), &targets(), lang)
    }
    fn limited(limits: Limits) -> Result<HashMap<u32, ResolvedName>, String> {
        parse_with_limits(
            &mut Cursor::new(V29_SAMPLE),
            &targets(),
            Some("schinese"),
            limits,
        )
    }
    pub(crate) fn text(k: &str, v: &str) -> Vec<u8> {
        [&[1u8][..], k.as_bytes(), &[0], v.as_bytes(), &[0]].concat()
    }
    pub(crate) fn object(k: &str, children: Vec<Vec<u8>>) -> Vec<u8> {
        let mut b = [&[0u8][..], k.as_bytes(), &[0]].concat();
        b.extend(children.into_iter().flatten());
        b.push(8);
        b
    }
    pub(crate) fn payload(children: Vec<Vec<u8>>) -> Vec<u8> {
        let mut b = object("appinfo", vec![object("common", children)]);
        b.push(8);
        b
    }
    pub(crate) fn container(entries: Vec<(u32, Vec<u8>)>) -> Vec<u8> {
        let mut b = [V28.to_le_bytes(), 1u32.to_le_bytes()].concat();
        for (id, p) in entries {
            b.extend_from_slice(&id.to_le_bytes());
            b.extend_from_slice(&(60 + p.len() as u32).to_le_bytes());
            b.extend_from_slice(&[0; 60]);
            b.extend_from_slice(&p);
        }
        b.extend_from_slice(&0u32.to_le_bytes());
        b
    }
    pub(crate) fn v2a_container(
        bi: u32,
        bc: u32,
        keys: &[&str],
        entries: Vec<(u32, Vec<u8>)>,
    ) -> Vec<u8> {
        let (mut dir, mut data, mut kt) = (Vec::new(), Vec::new(), Vec::new());
        for (id, p) in &entries {
            let mut rec = vec![0u8; V2A_ENTRY_BYTES as usize];
            rec[0..4].copy_from_slice(&id.to_le_bytes());
            rec[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
            rec[8..12].copy_from_slice(
                &((V2A_PAYLOAD_PREFIX_BYTES as usize + p.len()) as u32).to_le_bytes(),
            );
            dir.extend_from_slice(&rec);
            data.extend_from_slice(&[0u8; V2A_PAYLOAD_PREFIX_BYTES as usize]);
            data.extend_from_slice(p);
        }
        for k in keys {
            kt.extend_from_slice(k.as_bytes());
            kt.push(0);
        }
        let hdr: [u32; 11] = [
            V2A,
            1,
            bi,
            bc,
            entries.len() as u32,
            dir.len() as u32,
            keys.len() as u32,
            kt.len() as u32,
            data.len() as u32,
            0,
            0,
        ];
        let mut out: Vec<u8> = hdr.into_iter().flat_map(u32::to_le_bytes).collect();
        out.extend_from_slice(&dir);
        out.extend_from_slice(&kt);
        out.extend_from_slice(&data);
        out
    }
    pub(crate) fn idx_text(k: i32, v: &str) -> Vec<u8> {
        [&[1u8][..], &k.to_le_bytes(), v.as_bytes(), &[0]].concat()
    }
    pub(crate) fn idx_u32(k: i32, v: u32) -> Vec<u8> {
        [&[2u8][..], &k.to_le_bytes(), &v.to_le_bytes()].concat()
    }
    pub(crate) fn idx_obj(k: i32, children: Vec<Vec<u8>>) -> Vec<u8> {
        let mut b = [&[0u8][..], &k.to_le_bytes()].concat();
        b.extend(children.into_iter().flatten());
        b.push(8);
        b
    }
    pub(crate) fn idx_payload(children: Vec<Vec<u8>>) -> Vec<u8> {
        let mut b = idx_obj(0, children);
        b.push(8);
        b
    }

    struct CountedReader {
        inner: Cursor<Vec<u8>>,
        read_bytes: usize,
    }
    impl Read for CountedReader {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.read_bytes += n;
            Ok(n)
        }
    }
    impl Seek for CountedReader {
        fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(from)
        }
    }

    #[test]
    fn v28_v29_names_dlc_and_localization_priority() {
        for sample in [V29_SAMPLE, V28_SAMPLE] {
            for (lang, name) in [("schinese", "妃神会秘史"), ("japanese", "色々教団生活")]
            {
                assert_name(decoded(sample, Some(lang)), name, Some(lang), &[]);
            }
            for lang in [None, Some("english"), Some("unknown"), Some("")] {
                assert_name(decoded(sample, lang), "My Life as a Cult Leader", None, &[]);
            }
        }
        let single_id = [&[2u8][..], b"listofdlc\0", &43u32.to_le_bytes()].concat();
        for (val, exp) in [
            (single_id, vec![43]),
            (text("listofdlc", "43, 17,43,0"), vec![17, 43]),
        ] {
            let mut g = object(
                "appinfo",
                vec![
                    object("common", vec![text("name", "Base")]),
                    object("extended", vec![val]),
                ],
            );
            g.push(8);
            assert_eq!(decoded(&entry(g), None).dlc_appids, exp);
        }
        for (variant, exp) in [
            (text("schinese", " compat "), "compat"),
            (object("schinese", vec![text("name", " obj ")]), "obj"),
        ] {
            for primary in ["", "  ", " primary "] {
                let src = entry(payload(vec![
                    text("name", " default "),
                    object("name_localized", vec![text("schinese", primary)]),
                    object("localization", vec![variant.clone()]),
                ]));
                let name = if primary.trim().is_empty() {
                    exp
                } else {
                    "primary"
                };
                assert_name(decoded(&src, Some("schinese")), name, Some("schinese"), &[]);
                assert_eq!(decoded(&src, None).name, "default");
            }
        }
        let blank = entry(payload(vec![
            text("name", " \t "),
            object("name_localized", vec![text("schinese", "\n")]),
            object(
                "localization",
                vec![object("schinese", vec![text("name", " ")])],
            ),
        ]));
        assert!(parse(&blank, Some("schinese")).unwrap().is_empty());
    }

    #[test]
    fn payload_validation_scalars_tags_utf8_and_duplicates() {
        let good = named_payload("good");
        let mut bad = good.clone();
        bad.push(255);
        let names = parse_names(
            &mut Cursor::new(container(vec![(APPID, bad), (2, good.clone())])),
            &HashSet::from([APPID, 2]),
            None,
        )
        .unwrap();
        assert!(!names.contains_key(&APPID) && names[&2].name == "good");
        for n in 0..good.len() {
            assert!(parse(&entry(good[..n].to_vec()), None).unwrap().is_empty());
        }

        for (tag, size) in [(2, 4), (3, 4), (4, 4), (6, 4), (7, 8), (10, 8)] {
            let mut s = [&[tag, b'x', 0][..], &vec![0; size]].concat();
            let src = entry(payload(vec![text("name", "valid"), s.clone()]));
            assert_eq!(decoded(&src, None).name, "valid");
            s.pop();
            assert!(decode_name(&[text("name", "p"), s].concat(), None, None, LIMITS).is_err());
        }
        let mut bad_utf8 = text("name", "x");
        *bad_utf8.last_mut().unwrap() = 255;
        let invalid_scalars = [5, 9, 11, 255].map(|tag| {
            payload(vec![
                text("name", "p"),
                vec![tag, b'x', 0, 0x60, 0x4f, 0, 0],
            ])
        });
        for data in invalid_scalars.into_iter().chain([payload(vec![bad_utf8])]) {
            assert!(parse(&entry(data), None).unwrap().is_empty());
        }
        for idx in [-1i32, 6, i32::MAX] {
            let s = replace_bytes(V29_SAMPLE, 85, &idx.to_le_bytes());
            assert!(parse(&s, Some("schinese")).unwrap().is_empty());
        }
        let mut s = V29_SAMPLE.to_vec();
        s[84] = 255;
        assert!(parse(&s, None).unwrap().is_empty());
        assert!(parse(
            &container(vec![(APPID, named_payload("stale")), (APPID, vec![255])]),
            None
        )
        .unwrap()
        .is_empty());
    }

    #[test]
    fn container_corruption_key_table_and_limits() {
        let ko = i64::from_le_bytes(V29_SAMPLE[8..16].try_into().unwrap()) as usize;
        for (src, offset, values) in [
            (V28_SAMPLE, 0, &[0u32, 0x0756_4427, 0x0756_4430][..]),
            (V28_SAMPLE, 8, &[0][..]),
            (V29_SAMPLE, 20, &[0, 59, u32::MAX][..]),
            (V29_SAMPLE, ko - 4, &[1][..]),
            (V29_SAMPLE, ko, &[0, 7, 65_537, u32::MAX][..]),
        ] {
            for value in values {
                let damaged = replace_bytes(src, offset, &value.to_le_bytes());
                assert!(
                    parse(&damaged, None).is_err(),
                    "offset {offset}, value {value}"
                );
            }
        }
        let mut tail = entry(named_payload("v"));
        tail.extend_from_slice(&[1, 2, 3, 4]);
        assert!(parse(&tail, None).is_err());
        for sample in [V28_SAMPLE, V29_SAMPLE] {
            for end in 0..sample.len() {
                let r = parse(&sample[..end], Some("schinese"));
                assert!(r.is_err() || r.unwrap().is_empty());
            }
        }
        assert!(parse(&container(vec![]), None).unwrap().is_empty());
        for off in [-1i64, i64::MIN, 0, 19, V29_SAMPLE.len() as i64, i64::MAX] {
            let damaged = replace_bytes(V29_SAMPLE, 8, &off.to_le_bytes());
            assert!(parse(&damaged, None).is_err());
        }
        for (offset, value) in [(ko + 4, 255), (V29_SAMPLE.len() - 1, b'x')] {
            let damaged = replace_bytes(V29_SAMPLE, offset, &[value]);
            assert!(parse(&damaged, None).is_err());
        }
        assert!(parse(&[V29_SAMPLE, &[0]].concat(), None).is_err());

        let (file, pay, kb, slen) = (
            V29_SAMPLE.len() as u64,
            u32::from_le_bytes(V29_SAMPLE[20..24].try_into().unwrap()) as u64 - 60,
            V29_SAMPLE.len() - ko - 4,
            "My Life as a Cult Leader".len(),
        );
        for lim in [
            Limits { file, ..LIMITS },
            Limits {
                payload: pay,
                ..LIMITS
            },
            Limits { keys: 6, ..LIMITS },
            Limits {
                key_bytes: kb,
                ..LIMITS
            },
            Limits {
                string: slen,
                ..LIMITS
            },
            Limits { depth: 3, ..LIMITS },
            Limits { nodes: 6, ..LIMITS },
        ] {
            assert!(limited(lim).unwrap().contains_key(&APPID));
        }
        for lim in [
            Limits {
                file: file - 1,
                ..LIMITS
            },
            Limits { keys: 5, ..LIMITS },
            Limits {
                key_bytes: kb - 1,
                ..LIMITS
            },
            Limits {
                string: "name_localized".len() - 1,
                ..LIMITS
            },
        ] {
            assert!(limited(lim).is_err());
        }
        for lim in [
            Limits {
                payload: pay - 1,
                ..LIMITS
            },
            Limits {
                string: slen - 1,
                ..LIMITS
            },
            Limits { depth: 2, ..LIMITS },
            Limits { nodes: 5, ..LIMITS },
        ] {
            assert!(limited(lim).unwrap().is_empty());
        }

        let mut at_lim = object("x", vec![]);
        for _ in 1..LIMITS.depth {
            at_lim = object("x", vec![at_lim]);
        }
        at_lim.push(8);
        assert!(decode_name(&at_lim, None, None, LIMITS).is_ok());
        let mut over = object("x", vec![at_lim[..at_lim.len() - 1].to_vec()]);
        over.push(8);
        assert!(decode_name(&over, None, None, LIMITS).is_err());
        let mut many: Vec<u8> = (0..LIMITS.nodes).flat_map(|_| [1u8, b'x', 0, 0]).collect();
        many.push(8);
        assert!(decode_name(&many, None, None, LIMITS).is_ok());
        many.pop();
        many.extend_from_slice(&[1, b'x', 0, 0, 8]);
        assert!(decode_name(&many, None, None, LIMITS).is_err());
        let val = "x".repeat(LIMITS.string);
        assert_eq!(
            decoded(&entry(named_payload(&val)), None).name.len(),
            LIMITS.string
        );
        assert!(parse(&entry(named_payload(&format!("{val}x"))), None)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn streaming_skip_growth_and_v2a_shards() {
        let mut r = CountedReader {
            inner: Cursor::new(container(vec![
                (2, vec![255; 1024 * 1024]),
                (APPID, payload(vec![text("name", "req")])),
            ])),
            read_bytes: 0,
        };
        assert_eq!(
            parse_names(&mut r, &targets(), None).unwrap()[&APPID].name,
            "req"
        );
        assert!(r.read_bytes < 256);

        struct GrowingReader {
            inner: Cursor<Vec<u8>>,
            ends: usize,
        }
        impl Read for GrowingReader {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                self.inner.read(b)
            }
        }
        impl Seek for GrowingReader {
            fn seek(&mut self, f: SeekFrom) -> std::io::Result<u64> {
                let res = self.inner.seek(f)?;
                if f == SeekFrom::End(0) {
                    self.ends += 1;
                    if self.ends > 1 {
                        return Ok(res + 1);
                    }
                }
                Ok(res)
            }
        }
        assert!(parse_names(
            &mut GrowingReader {
                inner: Cursor::new(V29_SAMPLE.to_vec()),
                ends: 0
            },
            &targets(),
            None
        )
        .is_err());

        let empty = v2a_container(13, 256, &[], vec![]);
        assert_eq!(empty.len(), V2A_HEADER_BYTES as usize);
        assert!(parse(&empty, Some("schinese")).unwrap().is_empty());

        let keys = &[
            "appinfo",
            "common",
            "name",
            "name_localized",
            "schinese",
            "japanese",
            "extended",
            "listofdlc",
        ];
        let vdf_main = idx_payload(vec![
            idx_obj(
                1,
                vec![
                    idx_text(2, "My Life as a Cult Leader"),
                    idx_obj(
                        3,
                        vec![idx_text(4, "妃神会秘史"), idx_text(5, "色々教団生活")],
                    ),
                ],
            ),
            idx_obj(6, vec![idx_u32(7, 2_303_801)]),
        ]);
        let shard = v2a_container(
            0,
            256,
            keys,
            vec![
                (99, vec![255]),
                (APPID, vdf_main),
                (
                    100,
                    idx_payload(vec![idx_obj(1, vec![idx_text(2, "Other")])]),
                ),
            ],
        );
        let res = parse_names(
            &mut Cursor::new(&shard),
            &HashSet::from([APPID, 100]),
            Some("schinese"),
        )
        .unwrap();
        assert_name(
            res[&APPID].clone(),
            "妃神会秘史",
            Some("schinese"),
            &[2_303_801],
        );
        assert_name(res[&100].clone(), "Other", None, &[]);
        assert!(
            !res.contains_key(&99)
                && parse(&shard, None).unwrap()[&APPID].name == "My Life as a Cult Leader"
        );

        let mut cr = CountedReader {
            inner: Cursor::new(v2a_container(
                1,
                256,
                &keys[..3],
                vec![(42, vec![255; 2048])],
            )),
            read_bytes: 0,
        };
        assert!(
            parse_names(&mut cr, &targets(), Some("schinese"))
                .unwrap()
                .is_empty()
                && cr.read_bytes <= 124
        );

        let good = idx_payload(vec![idx_obj(1, vec![idx_text(2, "stale")])]);
        assert!(parse(
            &v2a_container(
                0,
                256,
                &keys[..3],
                vec![(APPID, good.clone()), (APPID, vec![255])]
            ),
            None
        )
        .unwrap()
        .is_empty());
        let base = v2a_container(0, 256, &keys[..3], vec![(APPID, good)]);
        assert!(parse(&base[..43], None).is_err());
        for (off, val) in [(8, 256u32), (20, 40), (52, 19), (52, 9999)] {
            assert!(parse(&replace_bytes(&base, off, &val.to_le_bytes()), None).is_err());
        }
        let mut extra = base.clone();
        extra.push(0);
        assert!(parse(&extra, None).is_err());
        assert!(parse_with_limits(
            &mut Cursor::new(&base),
            &targets(),
            None,
            Limits { keys: 2, ..LIMITS }
        )
        .is_err());
    }
}
