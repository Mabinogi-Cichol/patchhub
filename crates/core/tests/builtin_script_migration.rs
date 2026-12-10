use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

use patchhub_core::sources::{
    self, adapters,
    http::{FakeFetcher, FetchResponse, RequestContext},
    identity, QueryContext,
};
use serde_json::{json, Value};

fn normalize(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for k in [
                "candidate_id",
                "fingerprint",
                "parser_fingerprint",
                "observed_at",
            ] {
                m.remove(k);
            }
            for val in m.values_mut() {
                normalize(val);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize),
        _ => {}
    }
}

fn run(case: &Value) -> sources::Result<Value> {
    let id = case["rule"]["id"].as_str().unwrap();
    let rule = sources::builtin::default_builtins()
        .into_iter()
        .find(|e| e.rule.id == id)
        .unwrap()
        .rule;
    let fake = Arc::new(FakeFetcher::new());
    for r in case["responses"].as_array().unwrap() {
        fake.push(FetchResponse {
            status: 200,
            body: r["body"].as_str().unwrap().as_bytes().to_vec(),
            final_url: r["url"].as_str().unwrap().into(),
            ..Default::default()
        });
    }
    let mut ctx = RequestContext::with_settings(Box::new(Arc::clone(&fake)), Duration::ZERO);
    let cancel = Arc::new(AtomicBool::new(false));
    let mut output = match case["kind"].as_str().unwrap() {
        "index" => {
            let r = adapters::source_adapter(&rule, None)?
                .collect_index(&rule, None, &mut ctx, &cancel)?;
            json!({"entries":r.entries,"pending":r.pending,"complete":r.complete,"etag":r.etag,"modified":r.modified,"not_modified":r.not_modified})
        }
        "detail" => {
            let (page, name) = (
                case["page"].as_str().unwrap(),
                case["name"].as_str().unwrap(),
            );
            let state = adapters::script::DetailStepState {
                title: name.into(),
                aliases: vec![],
                page: page.into(),
                appid: None,
                current_step: 1,
                total_steps: 2,
                step_data: name
                    .contains("category")
                    .then(|| json!({"kind": "category"})),
                details: vec![],
            };
            let r = adapters::source_adapter(&rule, None)?
                .resolve_detail(&rule, &state, &mut ctx, &cancel)?;
            json!({"current_step":r.current_step,"total_steps":r.total_steps,"step_data":r.step_data,"details":r.details,"diagnostics":r.diagnostics})
        }
        "discover" => {
            let q = QueryContext {
                appid: 42,
                name: "Game".into(),
                localized_name: None,
                related_dlc: vec![],
                name_hints: vec![],
                force: false,
                legacy_match: false,
                source_context: vec![],
                parser_version: 2,
                query_version: 1,
                settings_revision: 0,
                generation: None,
            };
            let r = adapters::source_adapter(&rule, None)?.discover(
                &rule,
                &q,
                &mut ctx,
                &adapters::DiscoverPrevious::default(),
                &cancel,
            )?;
            let candidates = identity::enrich_candidates(&r.candidates, &r.identities);
            json!({"candidates":candidates,"identities":r.identities.iter().map(|i|json!({"appid":i.appid,"page":i.page,"aliases":i.aliases})).collect::<Vec<_>>(),"diagnostics":r.diagnostics,"status":r.status})
        }
        _ => unreachable!(),
    };
    normalize(&mut output);
    Ok(
        json!({"result":output,"requests":fake.calls().iter().map(|r|json!({"url":r.url,"method":r.method,"body":r.body})).collect::<Vec<_>>()}),
    )
}

#[test]
fn builtin_scripts_match_recorded_legacy_facts_and_requests() {
    let inputs: Vec<Value> =
        serde_json::from_str(include_str!("fixtures/builtin-migration/inputs.json")).unwrap();
    let expected: Value =
        serde_json::from_str(include_str!("fixtures/builtin-migration/expected.json")).unwrap();
    for case in inputs {
        let name = case["name"].as_str().unwrap();
        assert_eq!(run(&case).unwrap(), expected[name], "{name}");
    }
}
