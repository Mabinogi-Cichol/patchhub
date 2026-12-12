use patchhub_core::sources::{
    builtin::default_builtins,
    http::{FakeFetcher, FetchResponse, RequestContext},
    SourceRule,
};
use std::{sync::Arc, time::Duration};

pub fn ctx(fake: &Arc<FakeFetcher>) -> RequestContext {
    RequestContext::with_settings(Box::new(Arc::clone(fake)), Duration::ZERO)
}

pub fn response(html: &str, url: &str) -> FetchResponse {
    FetchResponse {
        status: 200,
        body: html.as_bytes().to_vec(),
        final_url: url.into(),
        ..FetchResponse::default()
    }
}

pub fn rule(id: &str) -> SourceRule {
    default_builtins()
        .into_iter()
        .find(|source| source.rule.id == id)
        .unwrap()
        .rule
}
