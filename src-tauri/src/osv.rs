use crate::deps::Dependency;
use futures_util::future::FutureExt;
use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

#[derive(Serialize)]
pub struct VulnFinding {
    pub package: String,
    pub version: String,
    pub ecosystem: String,
    pub manifest: String,
    pub vuln_id: String,
    pub cve: Option<String>,
    pub aliases: Vec<String>,
    pub summary: String,
    pub severity: Option<String>,
    pub fixed: Option<String>,
    pub url: String,
    /// 악성코드로 신고된 패키지 (OpenSSF MAL- 기록).
    pub malicious: bool,
    /// 실제 공격에 쓰인 것이 확인된 취약점 (CISA KEV).
    pub exploited: bool,
}

enum Tok {
    Num(u64),
    Str(String),
}

fn tokenize(v: &str) -> Vec<Tok> {
    v.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| match s.parse::<u64>() {
            Ok(n) => Tok::Num(n),
            Err(_) => Tok::Str(s.to_lowercase()),
        })
        .collect()
}

fn ver_cmp(a: &str, b: &str) -> Ordering {
    let ta = tokenize(a);
    let tb = tokenize(b);
    let n = ta.len().max(tb.len());
    for i in 0..n {
        let ord = match (ta.get(i), tb.get(i)) {
            (Some(Tok::Num(x)), Some(Tok::Num(y))) => x.cmp(y),
            (Some(Tok::Num(_)), Some(Tok::Str(_))) => Ordering::Greater,
            (Some(Tok::Str(_)), Some(Tok::Num(_))) => Ordering::Less,
            (Some(Tok::Str(x)), Some(Tok::Str(y))) => x.cmp(y),
            (Some(_), None) => Ordering::Greater,
            (None, Some(_)) => Ordering::Less,
            (None, None) => Ordering::Equal,
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    Ordering::Equal
}

#[derive(Serialize)]
pub struct CveReport {
    pub manifests: Vec<String>,
    pub dependency_count: usize,
    pub unique_vulns: usize,
    pub findings: Vec<VulnFinding>,
    pub errors: Vec<String>,
    pub duration_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct VulnDetail {
    aliases: Vec<String>,
    cve: Option<String>,
    summary: String,
    severity: Option<String>,
    fixed: Option<String>,
}

const API: &str = "https://api.osv.dev/v1";
/// querybatch 한 번에 보내는 패키지 수 (API 한도는 1000).
const BATCH_SIZE: usize = 250;
const BATCH_CONCURRENCY: usize = 6;
const DETAIL_CONCURRENCY: usize = 32;
const ATTEMPTS: u32 = 3;

/// 네트워크 오류, 429, 5xx는 잠시 후 다시 시도한다.
async fn send_json(req: reqwest::RequestBuilder) -> Result<Value, String> {
    let mut last = String::new();
    for attempt in 0..ATTEMPTS {
        if attempt > 0 {
            let wait = Duration::from_millis(400 * 2u64.pow(attempt - 1));
            let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(wait)).await;
        }
        let Some(r) = req.try_clone() else { break };
        match r.send().await {
            Ok(resp) if resp.status().is_success() => match resp.json().await {
                Ok(v) => return Ok(v),
                Err(e) => last = e.to_string(),
            },
            Ok(resp) => {
                let st = resp.status();
                last = format!("HTTP {st}");
                if !st.is_server_error() && st.as_u16() != 429 {
                    break;
                }
            }
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// 상세 정보 디스크 캐시. 취약점 목록 자체는 매번 OSV에 새로 묻고,
/// 그 응답의 `modified`가 캐시와 같을 때만 상세를 재사용하므로 오래된 정보가 남지 않는다.
#[derive(Default, Serialize, Deserialize)]
struct DetailCache(HashMap<String, (String, VulnDetail)>);

impl DetailCache {
    // VulnDetail을 만드는 방식이 바뀌면 파일 이름의 버전을 올릴 것.
    fn path() -> std::path::PathBuf {
        crate::settings::settings_dir().join("osv-details-v1.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn get(&self, id: &str, modified: &str) -> Option<VulnDetail> {
        let (m, d) = self.0.get(id)?;
        (!modified.is_empty() && m == modified).then(|| d.clone())
    }

    fn save(&self) {
        let path = Self::path();
        let tmp = path.with_extension("tmp");
        if let Ok(json) = serde_json::to_vec(self) {
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

const KEV_URL: &str =
    "https://www.cisa.gov/sites/default/files/feeds/known_exploited_vulnerabilities.json";
const KEV_MAX_AGE: Duration = Duration::from_secs(24 * 3600);

fn parse_kev(v: &Value) -> HashSet<String> {
    v.get("vulnerabilities")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
        .filter_map(|e| e.get("cveID").and_then(|x| x.as_str()))
        .map(str::to_string)
        .collect()
}

/// CISA의 실제 악용 취약점 목록. 하루 한 번만 받고, 받지 못하면 이전 목록을 쓴다.
async fn load_kev(client: &reqwest::Client, errors: &mut Vec<String>) -> HashSet<String> {
    let path = crate::settings::settings_dir().join("kev-v1.json");
    let cached = || -> Option<HashSet<String>> {
        serde_json::from_slice(&std::fs::read(&path).ok()?).ok()
    };
    let fresh = std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|m| m.elapsed().ok())
        .is_some_and(|age| age < KEV_MAX_AGE);
    if fresh {
        if let Some(ids) = cached() {
            return ids;
        }
    }
    let reason = match send_json(client.get(KEV_URL)).await {
        Ok(v) => {
            let ids = parse_kev(&v);
            if !ids.is_empty() {
                if let Ok(json) = serde_json::to_vec(&ids) {
                    let _ = std::fs::write(&path, json);
                }
                return ids;
            }
            "목록이 비어 있습니다".to_string()
        }
        Err(e) => e,
    };
    match cached() {
        Some(ids) => {
            errors.push(format!("CISA 악용 목록을 갱신하지 못해 이전 목록으로 표시했습니다: {reason}"));
            ids
        }
        None => {
            errors.push(format!("CISA 악용 목록을 받지 못해 악용 여부를 표시하지 못했습니다: {reason}"));
            HashSet::new()
        }
    }
}

fn is_malicious(id: &str, aliases: &[String]) -> bool {
    id.starts_with("MAL-") || aliases.iter().any(|a| a.starts_with("MAL-"))
}

fn is_exploited(id: &str, aliases: &[String], kev: &HashSet<String>) -> bool {
    kev.contains(id) || aliases.iter().any(|a| kev.contains(a))
}

fn severity_rank(s: &Option<String>) -> u8 {
    match s.as_deref() {
        Some("CRITICAL") => 4,
        Some("HIGH") => 3,
        Some("MODERATE") | Some("MEDIUM") => 2,
        Some("LOW") => 1,
        _ => 0,
    }
}

fn parse_detail(id: &str, v: &Value) -> VulnDetail {
    let mut aliases = Vec::new();
    let mut cve = None;
    if let Some(a) = v.get("aliases").and_then(|x| x.as_array()) {
        for al in a {
            if let Some(s) = al.as_str() {
                aliases.push(s.to_string());
                if cve.is_none() && s.starts_with("CVE-") {
                    cve = Some(s.to_string());
                }
            }
        }
    }
    if cve.is_none() && id.starts_with("CVE-") {
        cve = Some(id.to_string());
    }

    let summary = v
        .get("summary")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let severity = v
        .get("database_specific")
        .and_then(|d| d.get("severity"))
        .and_then(|s| s.as_str())
        .map(|s| s.to_uppercase());

    let mut fixed: Option<String> = None;
    if let Some(affected) = v.get("affected").and_then(|a| a.as_array()) {
        for af in affected {
            if let Some(ranges) = af.get("ranges").and_then(|r| r.as_array()) {
                for ra in ranges {
                    if let Some(events) = ra.get("events").and_then(|e| e.as_array()) {
                        for ev in events {
                            if let Some(f) = ev.get("fixed").and_then(|x| x.as_str()) {
                                if f != "0" {
                                    let better = match &fixed {
                                        Some(cur) => ver_cmp(f, cur) == Ordering::Greater,
                                        None => true,
                                    };
                                    if better {
                                        fixed = Some(f.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    VulnDetail {
        aliases,
        cve,
        summary,
        severity,
        fixed,
    }
}

/// 한 묶음의 패키지를 조회해 (패키지 번호, 취약점 id, modified)를 돌려준다.
/// 일부 패키지에 next_page_token이 붙으면 그 패키지만 이어서 조회한다.
async fn query_batch(
    client: &reqwest::Client,
    packages: &[(usize, &Dependency)],
) -> Result<Vec<(usize, String, String)>, String> {
    let mut out = Vec::new();
    let mut todo: Vec<(usize, Value)> = packages
        .iter()
        .map(|(i, d)| {
            (
                *i,
                json!({
                    "package": { "name": d.name, "ecosystem": d.ecosystem },
                    "version": d.version
                }),
            )
        })
        .collect();

    while !todo.is_empty() {
        let queries: Vec<&Value> = todo.iter().map(|(_, q)| q).collect();
        let value = send_json(
            client
                .post(format!("{API}/querybatch"))
                .json(&json!({ "queries": queries })),
        )
        .await?;
        let results = value
            .get("results")
            .and_then(|r| r.as_array())
            .filter(|r| r.len() == todo.len())
            .ok_or("응답 형식이 올바르지 않습니다")?;

        let mut next = Vec::new();
        for ((i, query), res) in todo.iter().zip(results) {
            for vul in res.get("vulns").and_then(|x| x.as_array()).into_iter().flatten() {
                if let Some(id) = vul.get("id").and_then(|x| x.as_str()) {
                    let modified = vul.get("modified").and_then(|x| x.as_str()).unwrap_or("");
                    out.push((*i, id.to_string(), modified.to_string()));
                }
            }
            if let Some(token) = res.get("next_page_token").and_then(|x| x.as_str()) {
                if !token.is_empty() {
                    let mut q = query.clone();
                    q["page_token"] = json!(token);
                    next.push((*i, q));
                }
            }
        }
        todo = next;
    }
    Ok(out)
}

pub async fn scan(deps: &[Dependency], manifests: Vec<String>) -> CveReport {
    let start = Instant::now();
    let mut errors = Vec::new();

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return CveReport {
                manifests,
                dependency_count: deps.len(),
                unique_vulns: 0,
                findings: Vec::new(),
                errors: vec![format!("HTTP 클라이언트 생성 실패: {e}")],
                duration_ms: start.elapsed().as_millis() as u64,
            }
        }
    };

    // 여러 프로젝트가 같은 패키지를 쓰면 한 번만 조회하고 결과를 모두에 연결한다.
    let mut index: HashMap<(&str, &str, &str), usize> = HashMap::new();
    let mut packages: Vec<(usize, &Dependency)> = Vec::new();
    let mut users: Vec<Vec<usize>> = Vec::new();
    for (dep_index, d) in deps.iter().enumerate() {
        let i = *index
            .entry((&d.ecosystem, &d.name, &d.version))
            .or_insert_with(|| {
                packages.push((users.len(), d));
                users.push(Vec::new());
                users.len() - 1
            });
        users[i].push(dep_index);
    }

    // 퓨처를 먼저 Vec으로 모아야 tauri 커맨드의 Send 추론이 통과한다.
    let mut batch_jobs = Vec::new();
    for chunk in packages.chunks(BATCH_SIZE) {
        batch_jobs.push(query_batch(&client, chunk).boxed());
    }
    let batches: Vec<_> = stream::iter(batch_jobs)
        .buffered(BATCH_CONCURRENCY)
        .collect()
        .await;

    let mut pairs: Vec<(usize, String)> = Vec::new();
    let mut unique_ids: Vec<(String, String)> = Vec::new();
    let mut seen = HashSet::new();
    for (batch, chunk) in batches.into_iter().zip(packages.chunks(BATCH_SIZE)) {
        match batch {
            Ok(hits) => {
                for (i, id, modified) in hits {
                    pairs.extend(users[i].iter().map(|d| (*d, id.clone())));
                    if seen.insert(id.clone()) {
                        unique_ids.push((id, modified));
                    }
                }
            }
            Err(e) => errors.push(format!(
                "패키지 {}개를 조회하지 못했습니다: {e}",
                chunk.len()
            )),
        }
    }

    let mut cache = DetailCache::load();
    let mut details: HashMap<String, VulnDetail> = HashMap::new();
    let mut to_fetch: Vec<&(String, String)> = Vec::new();
    for entry in &unique_ids {
        match cache.get(&entry.0, &entry.1) {
            Some(d) => {
                details.insert(entry.0.clone(), d);
            }
            None => to_fetch.push(entry),
        }
    }

    let mut detail_jobs = Vec::new();
    for (id, modified) in to_fetch {
        let req = client.get(format!("{API}/vulns/{id}"));
        detail_jobs.push(async move { (id, modified, send_json(req).await) }.boxed());
    }
    let fetched: Vec<_> = stream::iter(detail_jobs)
        .buffer_unordered(DETAIL_CONCURRENCY)
        .collect()
        .await;

    let mut failed = 0usize;
    let mut dirty = false;
    for (id, modified, res) in fetched {
        match res {
            Ok(v) => {
                let d = parse_detail(id, &v);
                cache.0.insert(id.clone(), (modified.clone(), d.clone()));
                details.insert(id.clone(), d);
                dirty = true;
            }
            Err(_) => failed += 1,
        }
    }
    if dirty {
        cache.save();
    }
    if failed > 0 {
        errors.push(format!("취약점 {failed}개의 상세 정보를 받지 못했습니다."));
    }

    let kev = if unique_ids.is_empty() {
        HashSet::new()
    } else {
        load_kev(&client, &mut errors).await
    };

    let mut findings: Vec<VulnFinding> = pairs
        .iter()
        .map(|(dep_index, vuln_id)| {
            let dep = &deps[*dep_index];
            let det = details.get(vuln_id);
            let aliases = det.map(|d| d.aliases.clone()).unwrap_or_default();
            VulnFinding {
                package: dep.name.clone(),
                version: dep.version.clone(),
                ecosystem: dep.ecosystem.clone(),
                manifest: dep.manifest.clone(),
                vuln_id: vuln_id.clone(),
                cve: det.and_then(|d| d.cve.clone()),
                malicious: is_malicious(vuln_id, &aliases),
                exploited: is_exploited(vuln_id, &aliases, &kev),
                aliases,
                summary: det.map(|d| d.summary.clone()).unwrap_or_default(),
                severity: det.and_then(|d| d.severity.clone()),
                fixed: det.and_then(|d| d.fixed.clone()),
                url: format!("https://osv.dev/vulnerability/{vuln_id}"),
            }
        })
        .collect();

    findings.sort_by(|a, b| {
        (b.malicious, b.exploited, severity_rank(&b.severity))
            .cmp(&(a.malicious, a.exploited, severity_rank(&a.severity)))
            .then_with(|| a.package.cmp(&b.package))
    });

    CveReport {
        manifests,
        dependency_count: deps.len(),
        unique_vulns: unique_ids.len(),
        findings,
        errors,
        duration_ms: start.elapsed().as_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_malicious_and_exploited() {
        let kev = parse_kev(&json!({"vulnerabilities": [{"cveID": "CVE-2021-44228"}, {}]}));
        assert_eq!(kev.len(), 1);
        let log4j = vec!["CVE-2021-44228".to_string()];
        assert!(is_exploited("GHSA-jfh8-c2jp-5v3q", &log4j, &kev));
        assert!(!is_exploited("GHSA-x", &[], &kev));
        assert!(is_malicious("MAL-2026-1", &[]));
        assert!(is_malicious("GHSA-x", &["MAL-2026-1".to_string()]));
        assert!(!is_malicious("GHSA-x", &log4j));
    }

    #[test]
    fn cache_is_used_only_when_modified_matches() {
        let d = parse_detail(
            "GHSA-x",
            &json!({"aliases": ["CVE-1"], "summary": "s", "database_specific": {"severity": "high"}}),
        );
        assert_eq!(d.cve.as_deref(), Some("CVE-1"));
        assert_eq!(d.severity.as_deref(), Some("HIGH"));
        let mut c = DetailCache::default();
        c.0.insert("GHSA-x".into(), ("t1".into(), d.clone()));
        assert_eq!(c.get("GHSA-x", "t1"), Some(d));
        assert_eq!(c.get("GHSA-x", "t2"), None);
        assert_eq!(c.get("GHSA-x", ""), None);
        assert_eq!(c.get("GHSA-y", "t1"), None);
    }
}
