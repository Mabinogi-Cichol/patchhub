use patchhub_core::{
    sources::{
        http::{FetchRequest, FetchResponse, Fetcher, RequestContext},
        matching::match_games,
        store::SourceStore,
        GameMatchStatus, GameQuery, Overrides, SourceIndex, SourceIndexEntry, SourceRole,
        SourceRule, SOURCE_INDEX_SCHEMA_VERSION,
    },
    steam,
};
use serde_json::{json, Value};
use std::{fs, io, path::Path, time::Instant};

const BASE: u32 = 1_000_000;
const GAMES: u32 = 500;
const APPS: u32 = 2_000;
const KEYS: u32 = 20_000;
const SOURCES: u32 = 5;
const ENTRIES: u32 = 2_100;

fn appinfo() -> Vec<u8> {
    let keys = [
        "appinfo",
        "common",
        "name",
        "name_localized",
        "schinese",
        "extended",
        "listofdlc",
    ];
    let mut data = 0x0756_4429u32.to_le_bytes().to_vec();
    data.extend(1u32.to_le_bytes());
    data.extend([0; 8]);
    for i in 0..APPS {
        let mut body = vec![0; 60]; // V29 fixed entry header
        let field = |buf: &mut Vec<u8>, tag, key: u32| {
            buf.push(tag);
            buf.extend(key.to_le_bytes());
        };
        field(&mut body, 0, 0);
        field(&mut body, 0, 1);
        field(&mut body, 1, 2);
        body.extend(format!("Quest {i}\0").bytes());
        field(&mut body, 0, 3);
        field(&mut body, 1, 4);
        body.extend(format!("星空游戏{i}\0").bytes());
        body.extend([8, 8]);
        if i < GAMES {
            field(&mut body, 0, 5);
            field(&mut body, 1, 6);
            body.extend(format!("{}\0", BASE + GAMES + i).bytes());
            body.push(8);
        }
        body.extend([8, 8]);
        data.extend((BASE + i).to_le_bytes());
        data.extend((body.len() as u32).to_le_bytes());
        data.extend(body);
    }
    data.extend([0; 4]);
    let offset = data.len() as i64;
    data[8..16].copy_from_slice(&offset.to_le_bytes());
    data.extend(KEYS.to_le_bytes());
    for key in keys {
        data.extend(key.bytes());
        data.push(0);
    }
    for i in keys.len() as u32..KEYS {
        data.extend(format!("key{i}\0").bytes());
    }
    data
}

fn scan(dir: &Path) -> io::Result<(Value, Vec<GameQuery>)> {
    let libs = [dir.join("Steam"), dir.join("Library")];
    let root = &libs[0];
    for i in 0..GAMES {
        let apps = libs[i as usize % 2].join("steamapps");
        fs::create_dir_all(apps.join(format!("common/Quest{i}")))?;
        let id = BASE + i;
        fs::write(
            apps.join(format!("appmanifest_{id}.acf")),
            format!(
                r#""AppState" {{ "appid" "{id}" "name" "Quest {i}" "installdir" "Quest{i}" "StateFlags" "4" "buildid" "1" }}"#
            ),
        )?;
    }
    fs::write(
        root.join("steamapps/libraryfolders.vdf"),
        format!(
            r#""libraryfolders" {{ "0" {{ "path" {} }} "1" {{ "path" {} }} }}"#,
            json!(root),
            json!(libs[1])
        ),
    )?;
    fs::create_dir(root.join("config"))?;
    fs::write(
        root.join("config/config.vdf"),
        r#""InstallConfigStore" { "Software" { "Valve" { "Steam" { "Language" "schinese" } } } }"#,
    )?;
    fs::create_dir(root.join("appcache"))?;
    fs::write(root.join("appcache/appinfo.vdf"), appinfo())?;

    let mut times = Vec::new();
    let mut games = Vec::new();
    for _ in 0..5 {
        let start = Instant::now();
        let report = steam::scan(std::slice::from_ref(root));
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
        assert_eq!(report.installs.len(), GAMES as usize);
        for (i, game) in (0..GAMES).zip(&report.installs) {
            assert_eq!(game.appid, BASE + i);
            assert_eq!(
                game.localized_name.as_ref().unwrap(),
                &format!("星空游戏{i}")
            );
            assert_eq!(game.related_dlc[0].appid, BASE + GAMES + i);
        }
        games = report.installs.iter().map(GameQuery::from).collect();
    }
    let mut warm = times[1..].to_vec();
    warm.sort_by(f64::total_cmp);
    Ok((
        json!({
            "games": games.len(), "apps": APPS, "keys": KEYS, "runs_ms": times,
            "first_ms": times[0], "warm_median_ms": (warm[1]+warm[2])/2.0
        }),
        games,
    ))
}

fn entry(i: u32) -> SourceIndexEntry {
    let page = format!("https://bench.invalid/{i}");
    let id = match i {
        0..100 => Some(BASE + i),
        100..200 => Some(BASE + GAMES + i),
        _ => None,
    };
    let title = format!("星空遊戲{i}");
    let alias = if (300..400).contains(&i) {
        format!("星空游戏{i}")
    } else {
        format!("Adventure {i}")
    };
    serde_json::from_value(json!({
        "title": title, "page": page, "appid": id, "aliases": [alias],
        "details": [{
            "title": title, "page": page, "aliases": [alias],
            "steam_ids": id.as_slice(), "languages": ["zh-cn"],
            "mirrors": [{"url": format!("{page}.zip"), "format":"zip"}]
        }]
    }))
    .unwrap()
}

fn publisher(store: &SourceStore, n: u32) -> io::Result<SourceRule> {
    let rule = SourceRule {
        id: format!("bench-{n}"),
        adapter: "bench".into(),
        role: SourceRole::Publisher,
        official_title_match: true,
        priority: 10,
        enabled: true,
        pages: vec!["https://bench.invalid/".into()],
        page_hosts: vec!["bench.invalid".into()],
        download_hosts: vec!["bench.invalid".into()],
        script: None,
    };
    let entries = (n..ENTRIES).step_by(SOURCES as usize).map(entry).collect();
    store.save_index(&SourceIndex {
        schema_version: SOURCE_INDEX_SCHEMA_VERSION,
        source_id: rule.id.clone(),
        parser_fingerprint: None,
        revision: 1,
        complete: true,
        checked_at: 1,
        updated_at: 1,
        etag: None,
        modified: None,
        entries,
        pending: vec![],
    })?;
    Ok(rule)
}

struct Offline;
impl Fetcher for Offline {
    fn fetch(&self, _: &FetchRequest) -> io::Result<FetchResponse> {
        panic!("unexpected network request")
    }
}

fn matching(dir: &Path, games: &mut [GameQuery]) -> io::Result<Value> {
    let store = SourceStore::open(dir)?;
    let rules = (0..SOURCES)
        .map(|n| publisher(&store, n))
        .collect::<io::Result<Vec<_>>>()?;
    for game in &mut games[200..300] {
        game.localized_name = Some(format!("星空遊戲{}", game.appid - BASE));
    }
    let mut ctx = RequestContext::with_fetcher(Box::new(Offline));
    let mut times = Vec::new();
    let mut hits = 0;
    for round in 0..5 {
        if round > 0 {
            for game in games.iter() {
                fs::remove_file(store.paths().matches(game.appid))?;
            }
        }
        let start = Instant::now();
        let results = match_games(
            &store,
            &rules,
            &Overrides::default(),
            games,
            &[],
            false,
            &mut ctx,
            &Default::default(),
            1,
            |_| {},
            |_| {},
        )?;
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(results.len(), games.len());
        hits = 0;
        for result in results {
            let matched = result.status == GameMatchStatus::PublisherMatch;
            assert_eq!(matched, result.appid < BASE + 400, "{result:?}");
            assert!(matched || result.candidates.is_empty(), "{result:?}");
            hits += usize::from(matched);
        }
        assert_eq!(hits, 400);
    }
    let mut sorted = times.clone();
    sorted.sort_by(f64::total_cmp);
    Ok(json!({
        "games": games.len(), "sources": rules.len(), "entries": ENTRIES, "hits": hits,
        "runs_ms": times, "median_ms": sorted[2], "games_per_second": games.len() as f64*1000.0/sorted[2]
    }))
}

fn main() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let (scan, mut games) = scan(dir.path())?;
    let matching = matching(&dir.path().join("state"), &mut games)?;
    dir.close()?;
    println!("{:#}", json!({"scan":scan,"matching":matching}));
    Ok(())
}
