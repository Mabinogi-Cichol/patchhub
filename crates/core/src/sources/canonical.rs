//! Deterministic source identity encoding (P0 contract v0.5 §1).
//!
//! Replaces the former Python-`json.dumps`-equivalent `python_json`: byte parity
//! with Python is explicitly **not** a requirement. Instead every identity hash
//! is derived from [`canonical_bytes`], a self-describing deterministic JSON
//! encoding versioned by `SOURCES_ENCODING_VERSION`.
//!
//! Encoding rules (contract §1.1):
//! - object keys sort by UTF-8 byte order (equal to Unicode codepoint order);
//! - separators carry no spaces (`,` / `:`);
//! - strings are raw UTF-8 with only the JSON-mandatory escapes
//!   (`"`, `\`, control characters); no `ensure_ascii` escaping;
//! - integers are decimal; floats are rejected with `invalid_canonical_value`.
//!
//! The encoder goes through a `serde_json::Value` intermediate: the field set
//! still comes from the explicit `Serialize` impl of `T` (contract §1.1), while
//! the runtime representation lets the identity helpers clone-and-strip the
//! volatile keys of `fingerprint`. `serde_json`'s default map backend is already
//! sorted, but the encoder sorts explicitly so key order never depends on the
//! backend.

use super::{invalid, Result};
use sha2::{Digest, Sha256};

/// Deterministic JSON bytes for any `Serialize` value (contract §1.1).
///
/// Floats (including integers that overflow `i64`/`u64`) are rejected with
/// [`invalid`]`("invalid_canonical_value")`.
pub fn canonical_bytes<T: serde::Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let value = serde_json::to_value(value).map_err(|_| invalid("invalid_canonical_value"))?;
    let mut out = Vec::new();
    write_value(&mut out, &value)?;
    Ok(out)
}

/// [`canonical_bytes`] rendered as a UTF-8 string.
pub fn canonical_string<T: serde::Serialize + ?Sized>(value: &T) -> Result<String> {
    let bytes = canonical_bytes(value)?;
    String::from_utf8(bytes).map_err(|_| invalid("invalid_canonical_value"))
}

/// `sha256(canonical_bytes(value))` as lowercase hex.
///
/// The input must not contain floats (guaranteed by the fixed identity
/// structures); float input is rejected with `invalid_canonical_value` at the
/// [`canonical_bytes`] layer, which this helper treats as unreachable.
pub fn canonical_sha256<T: serde::Serialize + ?Sized>(value: &T) -> String {
    sha256_hex(&canonical_bytes(value).expect("canonical identity input must not contain floats"))
}

fn write_value(out: &mut Vec<u8>, value: &serde_json::Value) -> Result<()> {
    match value {
        serde_json::Value::Null => out.extend_from_slice(b"null"),
        serde_json::Value::Bool(true) => out.extend_from_slice(b"true"),
        serde_json::Value::Bool(false) => out.extend_from_slice(b"false"),
        serde_json::Value::Number(number) => write_number(out, number)?,
        serde_json::Value::String(text) => write_string(out, text),
        serde_json::Value::Array(items) => {
            out.push(b'[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_value(out, item)?;
            }
            out.push(b']');
        }
        serde_json::Value::Object(map) => {
            // `String` ordering is UTF-8 byte order, which equals Unicode
            // codepoint order for scalar values.
            let mut entries: Vec<(&String, &serde_json::Value)> = map.iter().collect();
            entries.sort_unstable_by(|left, right| left.0.cmp(right.0));
            out.push(b'{');
            for (index, (key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(b',');
                }
                write_string(out, key);
                out.push(b':');
                write_value(out, item)?;
            }
            out.push(b'}');
        }
    }
    Ok(())
}

fn write_number(out: &mut Vec<u8>, number: &serde_json::Number) -> Result<()> {
    if !number.is_u64() && !number.is_i64() {
        return Err(invalid("invalid_canonical_value"));
    }
    out.extend_from_slice(number.to_string().as_bytes());
    Ok(())
}

fn write_string(out: &mut Vec<u8>, text: &str) {
    serde_json::to_writer(out, text).expect("JSON string writes to Vec cannot fail");
}

/// Lowercase the authority, preserve the port and raw path, and remove fragments.
/// Query parameters are dropped for callers that only need the path.
pub fn canonical_url(url: &str) -> String {
    canonical_page(url, false)
}

/// Normalize a source page while retaining the query selected by the script.
pub fn canonical_page_url(url: &str) -> String {
    canonical_page(url, true)
}

fn canonical_page(input: &str, keep_query: bool) -> String {
    // Preserve the raw authority and path: they are part of persisted identity keys.
    let without_fragment = input.split('#').next().unwrap_or_default();
    let without_query = if keep_query {
        without_fragment
    } else {
        without_fragment.split('?').next().unwrap_or_default()
    };
    let without_query = if without_query
        .split_once('?')
        .is_some_and(|(_, query)| query.is_empty())
    {
        without_query.strip_suffix('?').unwrap_or(without_query)
    } else {
        without_query
    };
    if let Some((scheme, rest)) = without_query.split_once("://") {
        let end = rest.find(['/', '?']).unwrap_or(rest.len());
        format!(
            "{}://{}{}",
            scheme.to_ascii_lowercase(),
            rest[..end].to_lowercase(),
            &rest[end..]
        )
    } else {
        without_query.to_string()
    }
}

/// `"candidate-" + sha256(canonical_bytes(identity))[:24]` (contract §1.2).
///
/// `identity` is the ordered array
/// `[source_id, canonical_page_url(source_page), variant, languages, version_identity]`.
///
/// The input must not contain floats (guaranteed by the fixed identity shape);
/// float input is rejected with `invalid_canonical_value` at [`canonical_bytes`].
pub fn candidate_id(identity: &serde_json::Value) -> String {
    let digest =
        sha256_hex(&canonical_bytes(identity).expect("candidate identity must not contain floats"));
    format!("candidate-{}", &digest[..24])
}

/// `sha256(canonical_bytes(candidate minus fingerprint/observed_at/cache_status))`
/// (contract §1.2). The `serde_json::Value` intermediate is the frozen choice for
/// dropping the three volatile keys.
///
/// The input must not contain floats (guaranteed by the candidate structure);
/// float input is rejected with `invalid_canonical_value` at [`canonical_bytes`].
pub fn fingerprint(candidate: &serde_json::Value) -> String {
    let mut value = candidate.clone();
    if let serde_json::Value::Object(map) = &mut value {
        map.remove("fingerprint");
        map.remove("observed_at");
        map.remove("cache_status");
    }
    sha256_hex(&canonical_bytes(&value).expect("candidate fingerprint must not contain floats"))
}

/// `sha256(canonical_bytes(query))`; `query` carries the matching-input keys plus
/// `encoding_version` (contract §1.2).
///
/// The input must not contain floats (guaranteed by the fixed query shape);
/// float input is rejected with `invalid_canonical_value` at [`canonical_bytes`].
pub fn query_key(query: &serde_json::Value) -> String {
    sha256_hex(&canonical_bytes(query).expect("query key must not contain floats"))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn canonical_urls_and_bytes_invariants() {
        let fix: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/sources/encoding-golden.json"
        ))
        .unwrap();
        assert_eq!(
            fix["encoding_version"].as_u64(),
            Some(crate::sources::SOURCES_ENCODING_VERSION as u64)
        );
        for c in fix["canonical_urls"].as_array().unwrap() {
            assert_eq!(
                canonical_url(c["input"].as_str().unwrap()),
                c["expected"].as_str().unwrap()
            );
        }
        assert_eq!(
            canonical_url("https://Example.COM/Game/?q=1#frag"),
            "https://example.com/Game/"
        );
        assert_eq!(
            canonical_url("https://example.com:443"),
            "https://example.com:443"
        );
        assert_eq!(
            canonical_page_url("https://Example.COM:443/a/../b/%7E?q=1#f"),
            "https://example.com:443/a/../b/%7E?q=1"
        );
        assert_eq!(
            canonical_page_url("https://Example.COM/?p=161#patch"),
            "https://example.com/?p=161"
        );
        assert_ne!(
            canonical_page_url("https://example.com/?p=150"),
            canonical_page_url("https://example.com/?p=161")
        );

        let a: Value = serde_json::from_str(r#"{"b":1,"a":2,"emoji":"😀","中文":"值"}"#).unwrap();
        let b: Value = serde_json::from_str(r#"{"中文":"值","emoji":"😀","a":2,"b":1}"#).unwrap();
        assert_eq!(canonical_bytes(&a).unwrap(), canonical_bytes(&b).unwrap());
        assert_eq!(
            String::from_utf8(canonical_bytes(&a).unwrap()).unwrap(),
            "{\"a\":2,\"b\":1,\"emoji\":\"😀\",\"中文\":\"值\"}"
        );
        for (value, expected) in [
            (json!("\"\u{1}\n/"), "\"\\\"\\u0001\\n/\"".into()),
            (json!({"é": "→"}), "{\"é\":\"→\"}".into()),
            (json!({"a": [-3, 42]}), "{\"a\":[-3,42]}".into()),
            (json!(u64::MAX), u64::MAX.to_string()),
            (json!(i64::MIN), i64::MIN.to_string()),
        ] {
            assert_eq!(canonical_string(&value).unwrap(), expected);
        }
        for code in 0..32 {
            let escaped = match code {
                8 => "\\b".into(),
                9 => "\\t".into(),
                10 => "\\n".into(),
                12 => "\\f".into(),
                13 => "\\r".into(),
                _ => format!("\\u{code:04x}"),
            };
            assert_eq!(
                canonical_string(&char::from(code).to_string()).unwrap(),
                format!("\"{escaped}\"")
            );
        }

        for bad in [
            json!(1.5),
            json!({"a": [1, 2.5]}),
            serde_json::from_str("18446744073709551616").unwrap(),
            serde_json::from_str("-9223372036854775809").unwrap(),
        ] {
            assert_eq!(
                canonical_bytes(&bad).unwrap_err().to_string(),
                "invalid_canonical_value"
            );
        }
        let (nfc, nfd) = (
            Value::String("\u{00e9}".into()),
            Value::String("e\u{0301}".into()),
        );
        assert_ne!(
            canonical_bytes(&nfc).unwrap(),
            canonical_bytes(&nfd).unwrap()
        );
        assert_ne!(
            canonical_bytes(&json!({"\u{00e9}": 1})).unwrap(),
            canonical_bytes(&json!({"e\u{0301}": 1})).unwrap()
        );

        for c in fix["canonical"].as_array().unwrap() {
            assert_eq!(
                String::from_utf8(canonical_bytes(&c["input"]).unwrap()).unwrap(),
                c["expected"].as_str().unwrap()
            );
        }
        for (name, input, hash) in [
            (
                "candidate_id",
                "identity",
                candidate_id as fn(&Value) -> String,
            ),
            ("query_key", "input", query_key),
            ("fingerprint", "input", fingerprint),
            ("rule_fingerprint", "input", canonical_sha256::<Value>),
        ] {
            for c in fix[name].as_array().unwrap() {
                assert_eq!(hash(&c[input]), c["expected"].as_str().unwrap());
            }
        }

        let base = json!({"a": 1, "fingerprint": "x", "observed_at": "y", "cache_status": "fresh"});
        let exp = json!({"a": 1});
        assert_eq!(
            (fingerprint(&base), fingerprint(&exp)),
            (fingerprint(&exp), sha256_hex(b"{\"a\":1}"))
        );
        let id1 = json!([
            "kagura-cn",
            "https://kagurafan.com/game/",
            "base",
            ["zh-CN"],
            "1"
        ]);
        let id2: Value = serde_json::from_str(
            r#"["kagura-cn","https://kagurafan.com/game/","base",["zh-CN"],"1"]"#,
        )
        .unwrap();
        assert_eq!(candidate_id(&id1), candidate_id(&id2));
    }
}
