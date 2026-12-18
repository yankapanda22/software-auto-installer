//! DNS Test: from a middle name ("google") find live suffixes (google.gg) and/or
//! live prefixes (www.google.com), separating wildcard DNS answers.
use anyhow::{bail, Result};
use std::collections::BTreeSet;
use std::net::ToSocketAddrs;
use std::sync::Mutex;
use std::time::Instant;

pub const SUFFIXES: &str = "com net org io ai app dev me tv gg co uk de fr jp cn au ca us in vn xyz online site tech cloud shop store info biz pro live ly be ch se no fi dk nl es it ru br mx nz za eu top club one world digital agency solutions today space website art design social media network news wiki work zone blog mobi name travel kr tw hk sg my th id ph pl cz at pt gr tr ir ae sa il ar cl pe ve ua by kz ro hu bg hr rs si sk lt lv ee is ie lu";
pub const PREFIXES: &str = "www mail webmail smtp imap pop api app admin portal login auth sso account accounts my dashboard panel console vpn remote gateway dev test staging beta demo docs help support status shop store blog news m mobile cdn static assets images img media files download upload ftp sftp ns1 ns2 mx autodiscover intranet office cloud monitor git gitlab jira wiki crm erp hr secure vn en";

#[derive(Clone, Debug, serde::Serialize)]
pub struct Hit {
    pub host: String,
    pub records: Vec<String>,
    pub ms: u128,
    pub wildcard: bool,
    pub stage: &'static str,
}

fn valid_label(label: &str) -> bool {
    !label.is_empty() && label.len() <= 63 && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !label.starts_with('-') && !label.ends_with('-')
}

fn clean(value: &str) -> Result<String> {
    let mut text = value.trim().to_lowercase();
    if let Some(i) = text.find("://") { text = text[i + 3..].to_string(); }
    let text = text.split(['/', '?', '#']).next().unwrap_or("").trim_end_matches('.').to_string();
    if text.is_empty() || text.len() > 253 || !text.split('.').all(valid_label) { bail!("Nhập tên miền hợp lệ, ví dụ google hoặc google.com."); }
    Ok(text)
}

fn list(value: &str, fallback: &str) -> Vec<String> {
    let items: BTreeSet<String> = value.split([',', ';', ' ', '\n']).map(|s| s.trim().trim_start_matches('.').to_lowercase()).filter(|s| valid_label(s)).collect();
    if items.is_empty() { fallback.split(' ').map(String::from).collect() } else { items.into_iter().collect() }
}

fn resolve(host: &str) -> Option<(Vec<String>, u128)> {
    let started = Instant::now();
    let addresses = (host, 0u16).to_socket_addrs().ok()?;
    let mut records: Vec<String> = addresses.map(|a| a.ip().to_string()).collect();
    records.sort();
    records.dedup();
    if records.is_empty() { None } else { Some((records, started.elapsed().as_millis())) }
}

/// Resolve many hosts with a small thread pool; returns only responsive hosts, in input order.
fn resolve_many(hosts: &[String], stage: &'static str) -> Vec<Hit> {
    let next = Mutex::new(0usize);
    let found = Mutex::new(Vec::<(usize, Hit)>::new());
    std::thread::scope(|scope| {
        for _ in 0..24usize.min(hosts.len().max(1)) {
            scope.spawn(|| loop {
                let index = { let mut n = next.lock().unwrap_or_else(|e| e.into_inner()); let i = *n; *n += 1; i };
                if index >= hosts.len() { break; }
                if let Some((records, ms)) = resolve(&hosts[index]) {
                    found.lock().unwrap_or_else(|e| e.into_inner()).push((index, Hit { host: hosts[index].clone(), records, ms, wildcard: false, stage }));
                }
            });
        }
    });
    let mut hits = found.into_inner().unwrap_or_else(|e| e.into_inner());
    hits.sort_by_key(|(i, _)| *i);
    hits.into_iter().map(|(_, h)| h).collect()
}

/// mode: 0 = prefixes before (www.google.com), 1 = suffixes after (google.gg), 2 = both.
pub fn run(mode: i32, domain: &str, suffixes: &str, prefixes: &str, limit: usize) -> Result<(Vec<Hit>, usize)> {
    let domain = clean(domain)?;
    let labels: Vec<&str> = domain.split('.').collect();
    let middle = if labels.len() > 1 { labels[..labels.len() - 1].join(".") } else { domain.clone() };
    let limit = limit.clamp(1, 4000);
    let roots: Vec<String> = list(suffixes, SUFFIXES).into_iter().map(|s| format!("{middle}.{s}")).take(limit).collect();
    let mut tested = roots.len();
    let live_roots = resolve_many(&roots, "Đuôi sau");
    let mut result: Vec<Hit> = if mode != 0 { live_roots.clone() } else { Vec::new() };
    if mode != 1 {
        let prefixes = list(prefixes, PREFIXES);
        for root in &live_roots {
            let probe = format!("sai-{}.{}", uuid::Uuid::new_v4().simple(), root.host);
            let wildcard = resolve(&probe).map(|(r, _)| r);
            let candidates: Vec<String> = prefixes.iter().map(|p| format!("{p}.{}", root.host)).collect();
            tested += candidates.len() + 1;
            for mut hit in resolve_many(&candidates, "Sub đứng trước") {
                hit.wildcard = wildcard.as_ref() == Some(&hit.records);
                result.push(hit);
            }
            if tested > limit * 2 { break; }
        }
    }
    Ok((result, tested))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clean_accepts_and_rejects() {
        assert_eq!(clean(" HTTPS://Google.com/path?q=1 ").unwrap(), "google.com");
        assert!(clean("").is_err());
        assert!(clean("bad_name.com").is_err());
        assert!(clean("-x.com").is_err());
    }
    #[test]
    fn list_filters_invalid_labels() {
        assert_eq!(list("com, .net; bad!label", "x"), vec!["com".to_string(), "net".to_string()]);
        assert_eq!(list("", "a b"), vec!["a".to_string(), "b".to_string()]);
    }
}
