//! Current-parser bindings for synthetic unit-test records, never production.
use super::{
    http::{FetchRequest, FetchResponse, Fetcher, ReqwestFetcher},
    model::*,
    registry::SourceRegistry,
    Result,
};
use std::{
    io::{BufRead, BufReader, Read},
    net::TcpStream,
};

pub(crate) fn default_rule(id: &str) -> SourceRule {
    super::builtin::default_builtins()
        .into_iter()
        .find(|entry| entry.rule.id == id)
        .unwrap()
        .rule
}

pub(crate) fn response(status: u16, body: &[u8], url: &str) -> FetchResponse {
    FetchResponse {
        status,
        body: body.to_vec(),
        final_url: url.into(),
        ..Default::default()
    }
}

pub(crate) fn redirect(location: &str, url: &str) -> FetchResponse {
    FetchResponse {
        location: Some(location.into()),
        ..response(302, b"", url)
    }
}

pub(crate) struct Loopback(pub(crate) ReqwestFetcher, pub(crate) String);

impl Fetcher for Loopback {
    fn fetch(&self, request: &FetchRequest) -> Result<FetchResponse> {
        let mut local = request.clone();
        local.url.clone_from(&self.1);
        self.0.fetch(&local)
    }
}

pub(crate) fn read_request(socket: &mut TcpStream, read_body: bool) -> (String, Vec<u8>) {
    let (mut reader, mut headers, mut length) = (BufReader::new(socket), String::new(), 0);
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
        }
        headers.push_str(&line.to_ascii_lowercase());
    }
    let mut body = vec![0; if read_body { length } else { 0 }];
    reader.read_exact(&mut body).unwrap();
    (headers, body)
}

pub(crate) fn complete_index(
    id: &str,
    parser_fingerprint: Option<String>,
    revision: u64,
    timestamp: u64,
    entries: Vec<SourceIndexEntry>,
) -> SourceIndex {
    SourceIndex {
        parser_fingerprint,
        schema_version: super::SOURCE_INDEX_SCHEMA_VERSION,
        source_id: id.into(),
        revision,
        complete: true,
        checked_at: timestamp,
        updated_at: timestamp,
        etag: None,
        modified: None,
        entries,
        pending: vec![],
    }
}

pub(crate) fn save_match(registry: &SourceRegistry, mut record: GameMatchRecord) -> Result<()> {
    for (id, source) in &mut record.sources {
        let rule = registry.rules().iter().find(|r| r.id == *id).unwrap();
        let fingerprint = super::index::parser_fingerprint(rule);
        for candidate in &mut source.candidates {
            // Selection identities are deliberately supplied by each test.
            candidate.parser_fingerprint = fingerprint.clone();
        }
        if fingerprint.is_some() && registry.store().load_index(id)?.is_none() {
            registry.store().save_index(&complete_index(
                id,
                fingerprint,
                source.index_revision,
                source.checked_at,
                vec![],
            ))?;
        }
    }
    registry.store().save_match(&record)
}
