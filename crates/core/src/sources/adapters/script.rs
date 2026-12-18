//! Lua source execution. HTTP borrows the task context; DOM owns its document.

use crate::{
    operation,
    sources::{
        http::{FetchResponse, RequestContext},
        invalid,
        model::{
            Diagnostic, QueryContext, SourceDetail, SourceIndex, SourceIndexEntry, SourceRule,
        },
        validate, Result,
    },
};
use mlua::{
    chunk::ChunkMode, Function, HookTriggers, Lua, LuaOptions, LuaSerdeExt, MultiValue, StdLib,
    Table, UserData, UserDataMethods, Value, VmState,
};
use scraper::{ElementRef, Html, Selector};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptProgress {
    pub source_id: String,
    pub entry: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptDiagnostic {
    code: String,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptIndex {
    #[serde(default)]
    entries: Vec<SourceIndexEntry>,
    #[serde(default)]
    pending: Vec<String>,
    #[serde(default)]
    complete: bool,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    modified: Option<String>,
    #[serde(default)]
    not_modified: bool,
    #[serde(default)]
    diagnostics: Vec<ScriptDiagnostic>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DetailStepState {
    pub title: String,
    pub aliases: Vec<String>,
    pub page: String,
    pub appid: Option<u32>,
    pub current_step: u32,
    pub total_steps: u32,
    pub step_data: Option<serde_json::Value>,
    pub details: Vec<SourceDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptDetailStep {
    current_step: u32,
    total_steps: u32,
    #[serde(default)]
    step_data: Option<serde_json::Value>,
    #[serde(default)]
    details: Vec<SourceDetail>,
    #[serde(default)]
    diagnostics: Vec<ScriptDiagnostic>,
}

#[derive(Debug, Clone)]
pub struct DetailStepOutcome {
    pub current_step: u32,
    pub total_steps: u32,
    pub step_data: Option<serde_json::Value>,
    pub details: Vec<SourceDetail>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdentityFact {
    pub appid: u32,
    pub page: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ScriptDiscovery {
    #[serde(default)]
    pub details: Vec<SourceDetail>,
    #[serde(default)]
    pub identities: Vec<IdentityFact>,
    pub complete: bool,
    #[serde(default)]
    diagnostics: Vec<ScriptDiagnostic>,
}

#[derive(Debug)]
pub struct DiscoveryFacts {
    pub details: Vec<SourceDetail>,
    pub identities: Vec<IdentityFact>,
    pub complete: bool,
    pub diagnostics: Vec<Diagnostic>,
}

fn failure(
    rule: &SourceRule,
    entry: &str,
    code: &str,
    detail: impl std::fmt::Display,
) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        crate::projection::DomainError::new(
            code,
            format!("source={}, entry={entry}: {detail}", rule.id),
        ),
    )
}

#[allow(clippy::too_many_arguments)]
fn run<T: DeserializeOwned>(
    rule: &SourceRule,
    code: &str,
    entry: &str,
    inputs: &[serde_json::Value],
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    mut report: impl FnMut(ScriptProgress),
) -> Result<T> {
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("task_cancelled"));
    }
    crate::sources::script::verify(rule, Some(code)).map_err(|e| {
        let msg = e.to_string();
        let code = if msg.starts_with("script_source_digest_mismatch") {
            "script_source_digest_mismatch"
        } else if msg == "unsupported_script_api_version" {
            "unsupported_script_api_version"
        } else {
            "script_source_contract_error"
        };
        failure(rule, entry, code, e)
    })?;
    let phase = std::cell::Cell::new("script_source_runtime_error");
    let result = execute(
        code,
        entry,
        rule,
        inputs,
        ctx,
        Arc::clone(&cancel),
        |message| {
            report(ScriptProgress {
                source_id: rule.id.clone(),
                entry: entry.into(),
                message: message.into(),
            })
        },
        &phase,
    );
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("task_cancelled"));
    }
    result
        .map(|v| v.value)
        .map_err(|e| failure(rule, entry, phase.get(), e))
}

fn diagnostics(rule: &SourceRule, values: Vec<ScriptDiagnostic>) -> Vec<Diagnostic> {
    values
        .into_iter()
        .map(|i| Diagnostic {
            source_id: Some(rule.id.clone()),
            code: i.code,
            detail: i.detail,
        })
        .collect()
}

fn contract<T>(rule: &SourceRule, entry: &str, result: Result<T>) -> Result<T> {
    result.map_err(|e| failure(rule, entry, "script_source_contract_error", e))
}

pub fn collect_index(
    rule: &SourceRule,
    code: &str,
    previous: Option<&SourceIndex>,
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    report: impl FnMut(ScriptProgress),
) -> Result<super::IndexOutcome> {
    let prev_in = previous.map(|i| serde_json::json!({"entries":i.entries,"pending":i.pending,"complete":i.complete,"etag":i.etag,"modified":i.modified}))
        .unwrap_or(serde_json::Value::Null);
    let mut output: ScriptIndex = run(
        rule,
        code,
        "collect_index",
        &[prev_in],
        ctx,
        Arc::clone(&cancel),
        report,
    )?;
    contract(
        rule,
        "collect_index",
        (|| {
            if output.not_modified {
                let prev = previous
                    .filter(|i| i.complete)
                    .ok_or_else(|| invalid("source_cache_missing"))?;
                output.entries = prev.entries.clone();
                output.pending = prev.pending.clone();
                output.complete = true;
            }
            if output.complete && !output.pending.is_empty() {
                return Err(invalid("complete_index_has_pending_pages"));
            }
            for entry in &mut output.entries {
                if entry.title.trim().is_empty()
                    || entry.appid == Some(0)
                    || entry.current_step == 0
                    || entry.total_steps == 0
                    || entry.current_step > entry.total_steps
                {
                    return Err(invalid("invalid_source_entry"));
                }
                validate::allowed_url(&entry.page, &rule.page_hosts, false)?;
                if entry.is_complete() && entry.details.is_empty() {
                    return Err(invalid("invalid_source_entry"));
                }
                let req_dl = entry.is_complete() && !rule.download_hosts.is_empty();
                for detail in &mut entry.details {
                    validate_detail(rule, detail, req_dl)?;
                }
            }
            for page in &output.pending {
                validate::allowed_url(page, &rule.page_hosts, false)?;
            }
            Ok(())
        })(),
    )?;
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("task_cancelled"));
    }
    Ok(super::IndexOutcome {
        entries: output.entries,
        pending: output.pending,
        complete: output.complete,
        etag: output.etag,
        modified: output.modified,
        not_modified: output.not_modified,
        checked_at: super::now_unix(),
        diagnostics: diagnostics(rule, output.diagnostics),
    })
}

fn validate_detail(
    rule: &SourceRule,
    detail: &mut SourceDetail,
    require_download_host: bool,
) -> Result<()> {
    if detail.title.trim().is_empty() || detail.steam_ids.contains(&0) {
        return Err(invalid("invalid_source_detail"));
    }
    validate::allowed_url(&detail.page, &rule.page_hosts, false)?;
    detail.page = crate::sources::canonical::canonical_page_url(&detail.page);
    if require_download_host && detail.mirrors.is_empty() {
        return Err(invalid("invalid_source_detail"));
    }
    for m in &mut detail.mirrors {
        if require_download_host {
            validate::allowed_url(&m.url, &rule.download_hosts, true)?;
        } else {
            validate::navigation_url(&m.url)?;
        }
        m.format = crate::sources::identity::format(&m.url);
    }
    if detail
        .reported_format
        .as_deref()
        .is_some_and(|r| !matches!(r, "unknown" | "zip" | "7z" | "exe" | "web"))
    {
        return Err(invalid("invalid_reported_format"));
    }
    if let Some(upstream) = &detail.upstream_page {
        validate::navigation_url(upstream)?;
    }
    Ok(())
}

pub fn resolve_detail(
    rule: &SourceRule,
    code: &str,
    state: &DetailStepState,
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    report: impl FnMut(ScriptProgress),
) -> Result<DetailStepOutcome> {
    validate::allowed_url(&state.page, &rule.page_hosts, false)?;
    let state_json = serde_json::to_value(state)
        .map_err(|e| failure(rule, "resolve_detail", "script_source_contract_error", e))?;
    let mut output: ScriptDetailStep = run(
        rule,
        code,
        "resolve_detail",
        &[state_json],
        ctx,
        Arc::clone(&cancel),
        report,
    )?;
    contract(
        rule,
        "resolve_detail",
        (|| {
            if output.total_steps == 0
                || output.current_step > output.total_steps
                || (output.current_step <= state.current_step && output.diagnostics.is_empty())
            {
                return Err(invalid("invalid_detail_step"));
            }
            for detail in &mut output.details {
                validate_detail(rule, detail, false)?;
            }
            Ok(())
        })(),
    )?;
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("task_cancelled"));
    }
    Ok(DetailStepOutcome {
        current_step: output.current_step,
        total_steps: output.total_steps,
        step_data: output.step_data,
        details: output.details,
        diagnostics: diagnostics(rule, output.diagnostics),
    })
}

pub fn match_appid(
    rule: &SourceRule,
    code: &str,
    ids: &[u32],
    query: &QueryContext,
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
) -> Result<Option<bool>> {
    run(
        rule,
        code,
        "match_appid",
        &[serde_json::json!(ids), serde_json::json!(query)],
        ctx,
        cancel,
        |_| {},
    )
}

pub fn discover(
    rule: &SourceRule,
    code: &str,
    query: &QueryContext,
    previous: &super::DiscoverPrevious,
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    report: impl FnMut(ScriptProgress),
) -> Result<DiscoveryFacts> {
    let q = serde_json::json!({"appid":query.appid,"name":query.name,"name_hints":query.name_hints,
        "terms":crate::sources::identity::query_terms(&query.name, &query.name_hints),"force":query.force});
    let prev = serde_json::json!({"known_candidates": previous.known_candidates});
    let mut output: ScriptDiscovery = run(
        rule,
        code,
        "discover",
        &[q, prev],
        ctx,
        Arc::clone(&cancel),
        report,
    )?;
    contract(
        rule,
        "discover",
        (|| {
            for detail in &mut output.details {
                validate_detail(rule, detail, false)?;
            }
            for id in &output.identities {
                if id.appid == 0 {
                    return Err(invalid("invalid_source_appid"));
                }
                validate::allowed_url(&id.page, &rule.page_hosts, false)?;
            }
            Ok(())
        })(),
    )?;
    if cancel.load(Ordering::Relaxed) {
        return Err(invalid("task_cancelled"));
    }
    Ok(DiscoveryFacts {
        details: output.details,
        identities: output.identities,
        complete: output.complete,
        diagnostics: diagnostics(rule, output.diagnostics),
    })
}

#[derive(Clone)]
struct Node {
    document: Rc<Html>,
    id: ego_tree::NodeId,
}
impl Node {
    fn element(&self) -> ElementRef<'_> {
        ElementRef::wrap(
            self.document
                .tree
                .get(self.id)
                .expect("owned document node"),
        )
        .expect("element handle")
    }
    fn wrap(&self, el: ElementRef<'_>) -> Self {
        Self {
            document: Rc::clone(&self.document),
            id: el.id(),
        }
    }
}
impl UserData for Node {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("select", |lua, node, css: String| {
            let sel = Selector::parse(&css)
                .map_err(|e| mlua::Error::runtime(format!("invalid CSS selector: {e}")))?;
            lua.create_sequence_from(
                node.element()
                    .select(&sel)
                    .map(|e| node.wrap(e))
                    .collect::<Vec<_>>(),
            )
        });
        methods.add_method("text", |_, node, ()| {
            Ok(node
                .element()
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" "))
        });
        methods.add_method("attr", |_, node, name: String| {
            Ok(node.element().attr(&name).map(str::to_owned))
        });
        methods.add_method("tag", |_, node, ()| {
            Ok(node.element().value().name().to_string())
        });
        methods.add_method("parent", |_, node, ()| {
            Ok(node
                .element()
                .parent()
                .and_then(ElementRef::wrap)
                .map(|e| node.wrap(e)))
        });
        methods.add_method("children", |lua, node, ()| {
            lua.create_sequence_from(
                node.element()
                    .children()
                    .filter_map(ElementRef::wrap)
                    .map(|e| node.wrap(e)),
            )
        });
    }
}

pub(crate) fn environment(lua: &Lua, cancel: &Arc<AtomicBool>) -> mlua::Result<Table> {
    let globals = lua.globals();
    let env = lua.create_table()?;
    for name in [
        "_VERSION", "assert", "error", "ipairs", "next", "pairs", "select", "tonumber", "tostring",
        "type", "string", "table", "math", "utf8",
    ] {
        env.set(name, globals.get::<Value>(name)?)?;
    }
    env.get::<Table>("string")?.set("dump", Value::Nil)?;
    for name in ["pcall", "xpcall"] {
        let protected: Function = globals.get(name)?;
        let flag = Arc::clone(cancel);
        env.set(
            name,
            lua.create_function(move |_, args: MultiValue| {
                if flag.load(Ordering::Relaxed) {
                    return Err(mlua::Error::runtime("task_cancelled"));
                }
                let res = protected.call::<MultiValue>(args);
                if flag.load(Ordering::Relaxed) {
                    return Err(mlua::Error::runtime("task_cancelled"));
                }
                res
            })?,
        )?;
    }
    env.set("_G", env.clone())?;
    Ok(env)
}

pub(crate) fn vm() -> mlua::Result<Lua> {
    Lua::new_with(
        StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
        LuaOptions::default(),
    )
}

pub(crate) fn from_value<T: DeserializeOwned>(lua: &Lua, value: Value) -> mlua::Result<T> {
    let mut active = HashSet::new();
    let mut pending = vec![(value.clone(), false)];
    while let Some((val, leaving)) = pending.pop() {
        if matches!(val, Value::Number(n) if !n.is_finite()) {
            return Err(mlua::Error::runtime("non-finite script number"));
        }
        let Value::Table(table) = val else { continue };
        if leaving {
            active.remove(&table.to_pointer());
            continue;
        }
        if !active.insert(table.to_pointer()) {
            return Err(mlua::Error::runtime("recursive script table"));
        }
        pending.push((Value::Table(table.clone()), true));
        let (mut strings, mut integers, mut largest) = (0, 0, 0);
        for pair in table.pairs::<Value, Value>() {
            let (k, v) = pair?;
            match k {
                Value::String(_) => strings += 1,
                Value::Integer(i) if i > 0 => {
                    integers += 1;
                    largest = largest.max(i);
                }
                _ => {
                    return Err(mlua::Error::runtime(
                        "script table keys must be strings or array indices",
                    ))
                }
            }
            pending.push((v, false));
        }
        if integers > 0 && strings > 0 {
            return Err(mlua::Error::runtime("mixed script table"));
        }
        if largest != integers {
            return Err(mlua::Error::runtime("sparse script array"));
        }
        if strings > 0 && table.metatable().as_ref() == Some(&lua.array_metatable()) {
            return Err(mlua::Error::runtime("string keys on script array"));
        }
    }
    lua.from_value(value)
}

fn json_value(lua: &Lua, value: &serde_json::Value) -> mlua::Result<Value> {
    let mut pending = vec![value];
    while let Some(val) = pending.pop() {
        match val {
            serde_json::Value::Number(n) if n.is_u64() && n.as_i64().is_none() => {
                return Err(mlua::Error::runtime(
                    "JSON integer exceeds Lua signed 64-bit range; use a string ID",
                ));
            }
            serde_json::Value::Array(a) => pending.extend(a),
            serde_json::Value::Object(o) => pending.extend(o.values()),
            _ => {}
        }
    }
    lua.to_value(value)
}

fn response(lua: &Lua, res: FetchResponse) -> mlua::Result<Table> {
    let t = lua.create_table()?;
    t.set("status", res.status)?;
    t.set("text", res.text())?;
    t.set("url", res.final_url)?;
    t.set("etag", res.etag)?;
    t.set("modified", res.last_modified)?;
    Ok(t)
}

fn call(
    function: Function,
    args: impl mlua::IntoLuaMulti,
    cancel: &AtomicBool,
) -> mlua::Result<Value> {
    operation::check().map_err(mlua::Error::external)?;
    let res = function.call::<Value>(args);
    if cancel.load(Ordering::Relaxed) {
        return Err(mlua::Error::external(std::io::Error::other(
            "task_cancelled",
        )));
    }
    operation::check().map_err(mlua::Error::external)?;
    res
}

#[derive(Debug)]
struct Invocation<T> {
    pub value: T,
    #[cfg(test)]
    pub lua_bytes: usize,
}

#[allow(clippy::too_many_arguments)]
fn execute<T: DeserializeOwned>(
    code: &str,
    entry: &str,
    rule: &SourceRule,
    inputs: &[serde_json::Value],
    ctx: &mut RequestContext,
    cancel: Arc<AtomicBool>,
    mut progress: impl FnMut(&str),
    phase: &std::cell::Cell<&'static str>,
) -> mlua::Result<Invocation<T>> {
    operation::with_cancel(Arc::clone(&cancel), || {
        let lua = vm()?;
        let flag = Arc::clone(&cancel);
        lua.set_global_hook(
            HookTriggers::new().every_nth_instruction(10_000),
            move |_, _| {
                if flag.load(Ordering::Relaxed) {
                    Err(mlua::Error::runtime("task_cancelled"))
                } else {
                    Ok(VmState::Continue)
                }
            },
        )?;
        let net = RefCell::new(ctx);
        lua.scope(|scope| {
            let host = lua.create_table()?;
            host.set("browser_available", net.borrow().has_browser_transport())?;
            host.set("null", lua.null())?;
            host.set(
                "get",
                scope.create_function(|lua, (url, val): (String, Option<Table>)| {
                    let opt = |k| {
                        val.as_ref()
                            .map(|v| {
                                v.get::<Value>(k)
                                    .and_then(|x| from_value::<Option<String>>(lua, x))
                            })
                            .transpose()
                            .map(Option::flatten)
                    };
                    let (etag, modified) = (opt("etag")?, opt("modified")?);
                    response(
                        lua,
                        net.borrow_mut()
                            .fetch_conditional(
                                &url,
                                &rule.page_hosts,
                                etag.as_deref(),
                                modified.as_deref(),
                            )
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "post",
                scope.create_function(|lua, (url, ct, body): (String, String, String)| {
                    response(
                        lua,
                        net.borrow_mut()
                            .fetch_post(&url, &rule.page_hosts, Some(&ct), body.into_bytes())
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "form",
                scope.create_function(|lua, (url, fields): (String, Value)| {
                    let fields: Vec<(String, String)> = from_value(lua, fields)?;
                    response(
                        lua,
                        net.borrow_mut()
                            .fetch_form(&url, &rule.page_hosts, &fields)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "browser_get",
                scope.create_function(|lua, url: String| {
                    response(
                        lua,
                        net.borrow()
                            .fetch_browser(&url, &rule.page_hosts, None)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "browser_snapshot",
                scope.create_function(|lua, url: String| {
                    response(
                        lua,
                        net.borrow()
                            .snapshot_browser(&url, &rule.page_hosts)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "browser_click",
                scope.create_function(|lua, (url, sel): (String, String)| {
                    response(
                        lua,
                        net.borrow()
                            .click_browser(&url, &rule.page_hosts, &sel)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "browser_form",
                scope.create_function(|lua, (url, fields): (String, Value)| {
                    let fields: Vec<(String, String)> = from_value(lua, fields)?;
                    let body = url::form_urlencoded::Serializer::new(String::new())
                        .extend_pairs(&fields)
                        .finish();
                    response(
                        lua,
                        net.borrow()
                            .fetch_browser(
                                &url,
                                &rule.page_hosts,
                                Some(("application/x-www-form-urlencoded".into(), body)),
                            )
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "browser_post",
                scope.create_function(|lua, (url, ct, body): (String, String, String)| {
                    response(
                        lua,
                        net.borrow()
                            .fetch_browser(&url, &rule.page_hosts, Some((ct, body)))
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "html",
                lua.create_function(|_, html: String| {
                    let document = Rc::new(Html::parse_document(&html));
                    let id = document.root_element().id();
                    Ok(Node { document, id })
                })?,
            )?;
            host.set(
                "url_join",
                lua.create_function(|_, (base, r): (String, String)| {
                    Ok(url::Url::parse(&base)
                        .map_err(mlua::Error::external)?
                        .join(&r)
                        .map_err(mlua::Error::external)?
                        .to_string())
                })?,
            )?;
            host.set(
                "canonical_url",
                lua.create_function(|_, v: String| {
                    Ok(crate::sources::canonical::canonical_url(&v))
                })?,
            )?;
            host.set(
                "url_parts",
                lua.create_function(|lua, v: String| {
                    let u = url::Url::parse(&v).map_err(mlua::Error::external)?;
                    let p = lua.create_table()?;
                    p.set("host", u.host_str().unwrap_or(""))?;
                    p.set("path", u.path())?;
                    p.set("query", u.query())?;
                    Ok(p)
                })?,
            )?;
            host.set(
                "navigation_url",
                lua.create_function(|_, v: String| Ok(validate::navigation_url(&v).is_ok()))?,
            )?;
            host.set(
                "steam_ids",
                lua.create_function(|lua, v: Value| {
                    lua.to_value(&crate::sources::identity::steam_ids(&from_value::<
                        Vec<String>,
                    >(
                        lua, v
                    )?))
                })?,
            )?;
            host.set(
                "aliases",
                lua.create_function(|lua, (t, v): (String, Value)| {
                    lua.to_value(&crate::sources::identity::aliases(
                        &t,
                        &from_value::<Vec<String>>(lua, v)?,
                    ))
                })?,
            )?;
            host.set(
                "game_title",
                lua.create_function(|_, v: String| Ok(crate::sources::identity::game_title(&v)))?,
            )?;
            host.set(
                "date",
                lua.create_function(|_, v: String| Ok(crate::sources::identity::date(&v)))?,
            )?;
            host.set(
                "normalize_date",
                lua.create_function(|_, v: String| {
                    validate::normalize_date(&v).map_err(mlua::Error::external)
                })?,
            )?;
            host.set(
                "word_contains",
                lua.create_function(|_, (text, word): (String, String)| {
                    if word.is_empty() {
                        return Ok(false);
                    }
                    let (lower, word) = (text.to_ascii_lowercase(), word.to_ascii_lowercase());
                    let wc = |c: char| c.is_alphanumeric() || c == '_';
                    Ok(lower.match_indices(&word).any(|(p, _)| {
                        !text[..p].chars().next_back().is_some_and(wc)
                            && !text[p + word.len()..].chars().next().is_some_and(wc)
                    }))
                })?,
            )?;
            host.set(
                "array",
                lua.create_function(|lua, ()| {
                    let a = lua.create_table()?;
                    a.set_metatable(Some(lua.array_metatable()))?;
                    Ok(a)
                })?,
            )?;
            host.set(
                "json_decode",
                lua.create_function(|lua, t: String| {
                    json_value(
                        lua,
                        &serde_json::from_str::<serde_json::Value>(&t)
                            .map_err(mlua::Error::external)?,
                    )
                })?,
            )?;
            host.set(
                "json_encode",
                lua.create_function(|lua, v: Value| {
                    serde_json::to_string(&from_value::<serde_json::Value>(lua, v)?)
                        .map_err(mlua::Error::external)
                })?,
            )?;
            host.set(
                "check_cancel",
                lua.create_function(|_, ()| operation::check().map_err(mlua::Error::external))?,
            )?;
            host.set(
                "progress",
                scope.create_function_mut(|_, m: String| {
                    operation::check().map_err(mlua::Error::external)?;
                    progress(&m);
                    Ok(())
                })?,
            )?;

            phase.set("script_source_syntax_error");
            let module = lua
                .load(code)
                .set_name(format!("@source/{}.lua", rule.id))
                .set_mode(ChunkMode::Text)
                .set_environment(environment(&lua, &cancel)?)
                .into_function()?;
            phase.set("script_source_runtime_error");
            let exports = call(module, (), &cancel)?;
            phase.set("script_source_contract_error");
            let Value::Table(exports) = exports else {
                return Err(mlua::Error::runtime("script module must return a table"));
            };
            let export: Value = exports.get(entry)?;
            if entry == "match_appid" && export.is_nil() {
                return Ok(Invocation {
                    value: from_value(&lua, Value::Nil)?,
                    #[cfg(test)]
                    lua_bytes: lua.used_memory(),
                });
            }
            let Value::Function(function) = export else {
                return Err(mlua::Error::runtime(format!(
                    "missing or invalid {entry} function"
                )));
            };
            let mut args = MultiValue::from_vec(vec![Value::Table(host), lua.to_value(rule)?]);
            for input in inputs {
                args.push_back(json_value(&lua, input)?);
            }
            phase.set("script_source_runtime_error");
            let output = call(function, args, &cancel)?;
            phase.set("script_source_contract_error");
            let value = from_value(&lua, output)?;
            operation::check().map_err(mlua::Error::external)?;
            Ok(Invocation {
                value,
                #[cfg(test)]
                lua_bytes: lua.used_memory(),
            })
        })
    })
}

#[cfg(test)]
#[path = "script/tests.rs"]
mod tests;
