//! Official application release selection shared by the desktop and Decky hosts.

use crate::catalog::Platform;
use crate::i18n::{current_locale, t};
use crate::projection::DomainError;
use reqwest::blocking::Client;
use reqwest::header::HeaderMap;
use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use url::Url;

const REPOSITORY: &str = "Mabinogi-Cichol/patchhub";
const SUMS: &str = "SHA256SUMS.txt";

#[derive(Deserialize)]
struct Release {
    id: u64,
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    body: Option<String>,
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<Value>,
}

fn update_error(code: &str, params: &[(&str, &str)]) -> DomainError {
    DomainError::new(
        code,
        t(current_locale(), &format!("core.app_update.{code}"), params),
    )
}

fn version(value: &str) -> Result<Version, DomainError> {
    Version::parse(value.strip_prefix('v').unwrap_or(value))
        .map_err(|_| update_error("invalid_version", &[]))
}

fn select(
    release: Release,
    current: &str,
    local: &Version,
    platform: Platform,
    source: Option<&str>,
) -> Result<Value, DomainError> {
    let tag = &release.tag_name;
    let remote = version(tag)?;
    if release.draft || release.prerelease || !remote.pre.is_empty() {
        return Err(update_error("release_not_stable", &[]));
    }
    let newer = remote.cmp_precedence(local) == Ordering::Greater;
    let mut result = json!({
        "current": current,
        "tag": tag,
        "release_id": release.id,
        "notes": release.body.unwrap_or_default(),
        "published_at": release.published_at,
        "page": format!("https://github.com/{REPOSITORY}/releases/tag/{tag}"),
        "state": "up_to_date",
        "newer": newer,
    });
    if !newer {
        return Ok(result);
    }
    let asset = match platform {
        Platform::Windows => "patchhub-windows-portable.zip",
        Platform::Steamos => "patchhub-decky.zip",
    };
    let official = format!("https://github.com/{REPOSITORY}/releases");
    let source = source.unwrap_or(&official);
    let find_asset = |name| {
        let mut matches = release.assets.iter().filter(|item| item["name"] == name);
        let Some(item) = matches.next().filter(|_| matches.next().is_none()) else {
            return Ok(None);
        };
        if item["browser_download_url"] != format!("{source}/download/{tag}/{name}") {
            return Err(update_error("unofficial_asset", &[]));
        }
        Ok(Some(item))
    };
    if let (Some(asset), Some(sums)) = (find_asset(asset)?, find_asset(SUMS)?) {
        result["asset"] = asset.clone();
        result["sums"] = sums.clone();
        result["state"] = json!("available");
    } else {
        let error = update_error("platform_package_unavailable", &[]);
        result["state"] = json!("unavailable");
        result["code"] = json!(error.code);
        result["error"] = json!(error.detail);
    }
    Ok(result)
}

fn validate_debug_source(source: &str) -> Result<(), DomainError> {
    let valid = Url::parse(source).is_ok_and(|url| {
        let session = url.path().strip_prefix('/').unwrap_or_default();
        url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.port().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none()
            && !session.is_empty()
            && session
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-')
    });
    if !valid {
        return Err(update_error("invalid_debug_source", &[]));
    }
    Ok(())
}

fn retry_at(headers: &HeaderMap, now: u64) -> Option<u64> {
    let read = |name| headers.get(name)?.to_str().ok();
    read("retry-after")
        .and_then(|value| value.parse::<u64>().ok())
        .and_then(|seconds| now.checked_add(seconds))
        .or_else(|| {
            (read("x-ratelimit-remaining") == Some("0"))
                .then(|| read("x-ratelimit-reset")?.parse().ok())
                .flatten()
        })
}

fn fetch(
    current: &str,
    platform: Platform,
    debug_source: Option<&str>,
) -> Result<Value, DomainError> {
    let local = version(current)?;
    let url = if let Some(source) = debug_source {
        validate_debug_source(source)?;
        format!("{source}/latest")
    } else {
        format!("https://api.github.com/repos/{REPOSITORY}/releases/latest")
    };
    let policy = if debug_source.is_some() {
        reqwest::redirect::Policy::none()
    } else {
        reqwest::redirect::Policy::default()
    };
    let response = Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(policy)
        .build()
        .and_then(|client| {
            client
                .get(url)
                .header("User-Agent", "patchhub")
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .send()
        })
        .map_err(|error| update_error("connection_failed", &[("error", &error.to_string())]))?;
    let status = response.status().as_u16();
    if matches!(status, 403 | 429) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if let Some(retry_at) = retry_at(response.headers(), now) {
            let error = update_error("github_rate_limited", &[]);
            return Ok(json!({"state": "failed", "current": current,
                "code": error.code, "error": error.detail, "retry_at": retry_at}));
        }
    }
    if status != 200 {
        return Err(DomainError::new(
            "github_http_error",
            format!("GitHub HTTP {status}"),
        ));
    }
    let release = serde_json::from_reader(response)
        .map_err(|error| DomainError::new("invalid_release_response", error.to_string()))?;
    select(release, current, &local, platform, debug_source)
}

pub fn check(current: &str, platform: Platform, debug_source: Option<&str>) -> Value {
    fetch(current, platform, debug_source).unwrap_or_else(|error| {
        json!({"state": "failed", "current": current, "code": error.code, "error": error.detail})
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_update_reports_a_code_and_message() {
        let response = check("invalid", Platform::Windows, None);
        assert_eq!(response["state"], "failed");
        assert_eq!(response["code"], "invalid_version");
        assert_eq!(
            response["error"],
            t(current_locale(), "core.app_update.invalid_version", &[])
        );
    }

    #[test]
    fn semver_uses_precedence_and_ignores_build_metadata() {
        let cases: Value =
            serde_json::from_str(include_str!("../../../scripts/fixtures/app-update.json"))
                .unwrap();
        for case in cases["versions"].as_array().unwrap() {
            let remote = version(case["remote"].as_str().unwrap()).unwrap();
            let local = version(case["local"].as_str().unwrap()).unwrap();
            assert_eq!(
                remote.cmp_precedence(&local).is_gt(),
                case["newer"].as_bool().unwrap()
            );
        }
        for case in cases["invalid"].as_array().unwrap() {
            assert!(version(case.as_str().unwrap()).is_err(), "{case}");
        }
    }

    #[test]
    fn selects_one_asset_for_each_platform_and_checks_the_release_url() {
        let mut release = json!({"id": 1, "tag_name": "v1.0.0", "assets": []});
        let assets = ["patchhub-decky.zip", "patchhub-windows-portable.zip", SUMS];
        for name in assets {
            release["assets"].as_array_mut().unwrap().push(json!({"name": name,
                "browser_download_url": format!("https://github.com/{REPOSITORY}/releases/download/v1.0.0/{name}")}));
        }
        let local = version("0.7.4").unwrap();
        let select = |release: &Value, platform| {
            super::select(
                serde_json::from_value(release.clone()).unwrap(),
                "0.7.4",
                &local,
                platform,
                None,
            )
        };
        assert_eq!(
            select(&release, Platform::Windows).unwrap()["asset"]["name"],
            assets[1]
        );
        assert_eq!(
            select(&release, Platform::Steamos).unwrap()["asset"]["name"],
            assets[0]
        );
        let duplicate = release["assets"][0].clone();
        release["assets"].as_array_mut().unwrap().push(duplicate);
        let unavailable = select(&release, Platform::Steamos).unwrap();
        assert_eq!(unavailable["state"], "unavailable");
        assert_eq!(unavailable["code"], "platform_package_unavailable");
        release["assets"][1]["browser_download_url"] =
            json!("https://example.com/patchhub-windows-portable.zip");
        assert!(select(&release, Platform::Windows).is_err());
    }

    #[test]
    fn prefers_relative_rate_limit_delay_then_uses_reset_epoch() {
        let mut headers = HeaderMap::new();
        assert_eq!(retry_at(&headers, 100), None);
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert("x-ratelimit-reset", "180".parse().unwrap());
        assert_eq!(retry_at(&headers, 100), Some(180));
        headers.insert("retry-after", "30".parse().unwrap());
        assert_eq!(retry_at(&headers, 100), Some(130));
    }
}
