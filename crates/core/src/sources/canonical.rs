//! Source identity uses sorted UTF-8 JSON without floats or whitespace.

use super::{invalid, Result};
use sha2::{Digest, Sha256};

pub fn canonical_bytes<T: serde::Serialize + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let mut value = serde_json::to_value(value).map_err(|_| invalid("invalid_canonical_value"))?;
    fn valid(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Number(n) => n.is_i64() || n.is_u64(),
            serde_json::Value::Array(a) => a.iter().all(valid),
            serde_json::Value::Object(m) => m.values().all(valid),
            _ => true,
        }
    }
    if !valid(&value) {
        return Err(invalid("invalid_canonical_value"));
    }
    value.sort_all_objects();
    serde_json::to_vec(&value).map_err(|_| invalid("invalid_canonical_value"))
}

/// [`canonical_bytes`] rendered as a UTF-8 string.
pub fn canonical_string<T: serde::Serialize + ?Sized>(value: &T) -> Result<String> {
    let bytes = canonical_bytes(value)?;
    String::from_utf8(bytes).map_err(|_| invalid("invalid_canonical_value"))
}

pub fn canonical_sha256<T: serde::Serialize + ?Sized>(value: &T) -> String {
    sha256_hex(&canonical_bytes(value).expect("canonical identity input must not contain floats"))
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
    let page = input.split('#').next().unwrap();
    let without_query = match page.split_once('?') {
        Some((path, q)) if !keep_query || q.is_empty() => path,
        _ => page,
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

pub fn candidate_id(identity: &serde_json::Value) -> String {
    format!("candidate-{}", &canonical_sha256(identity)[..24])
}

pub fn fingerprint(candidate: &serde_json::Value) -> String {
    let mut value = candidate.clone();
    if let serde_json::Value::Object(map) = &mut value {
        map.remove("fingerprint");
        map.remove("observed_at");
        map.remove("cache_status");
    }
    canonical_sha256(&value)
}

pub fn query_key(query: &serde_json::Value) -> String {
    canonical_sha256(query)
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
            canonical_string(&a).unwrap(),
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
                canonical_string(&c["input"]).unwrap(),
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
