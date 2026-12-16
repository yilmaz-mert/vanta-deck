//! How fast each encrypted DNS provider answers from here.
//!
//! One real lookup (`example.com`, RFC 8484 `application/dns-message`, the
//! only form every provider speaks) through `core::net`, at the very IPv4
//! addresses Windows would be given: a network that blocks `1.1.1.1` shows as
//! unreachable here even when the provider's website opens. The first answer
//! opens the connection and is not counted — Windows keeps its connection
//! open too; the median of the next three is the latency.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use tokio::task::JoinSet;

use super::model::{DnsProfile, ProbeReport, ProbeResult, ProfileId};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::net::{self, NetError};

const MEDIA_TYPE: &str = "application/dns-message";
/// A DNS answer is a few hundred bytes.
const MAX_ANSWER: usize = 16 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);
const SAMPLES: usize = 3;

/// The question: `example.com`, type A, recursion desired. Id 0, as RFC 8484
/// recommends.
fn question() -> Vec<u8> {
    let mut message = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    for label in ["example", "com"] {
        message.push(u8::try_from(label.len()).unwrap_or(0));
        message.extend_from_slice(label.as_bytes());
    }
    message.extend_from_slice(&[0, 0, 1, 0, 1]);
    message
}

/// A DNS message that answers our question: a response, no error, at least
/// one record. A login page or a blocked site's notice is none.
fn is_answer(message: &[u8]) -> bool {
    match message {
        [0, 0, flags, code, _, _, high, low, ..] if message.len() > 12 => flags & 0x80 != 0 && code & 0x0f == 0 && (*high, *low) != (0, 0),
        _ => false,
    }
}

fn median(mut samples: Vec<Duration>) -> Option<u32> {
    samples.sort_unstable();
    let middle = samples.get(samples.len() / 2)?;
    // Rounded, and never "0 ms".
    Some(u32::try_from((middle.as_micros() + 500) / 1000).unwrap_or(u32::MAX).max(1))
}

async fn lookup(client: &reqwest::Client, url: &str) -> AppResult<Duration> {
    let started = Instant::now();
    let answer = net::fetch_typed(client, url, MEDIA_TYPE, MAX_ANSWER, TIMEOUT).await?;
    let took = started.elapsed();
    if is_answer(&answer) { Ok(took) } else { Err(NetError::Other.into()) }
}

async fn measure(profile: &DnsProfile, template: &str) -> AppResult<u32> {
    let url = net::parse_https_url(template)?;
    let host = url.host_str().unwrap_or_default().to_owned();
    let addresses: Vec<IpAddr> = profile.servers.ipv4.iter().map(|ip| IpAddr::V4(*ip)).collect();
    let client = net::pinned_client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")), &host, &addresses)?;
    let url = format!("{template}?dns={}", URL_SAFE_NO_PAD.encode(question()));
    lookup(&client, &url).await?;
    let mut samples = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        samples.push(lookup(&client, &url).await?);
    }
    median(samples).ok_or_else(|| NetError::Other.into())
}

/// The provider with the shortest answer time, if any answered.
fn fastest(results: &[ProbeResult]) -> Option<ProfileId> {
    results.iter().filter_map(|r| r.latency_ms.map(|ms| (ms, r.profile))).min_by_key(|(ms, _)| *ms).map(|(_, id)| id)
}

/// Measures every profile with a DoH address, all at once; results in the
/// order of `profiles`. A provider that fails has its reason instead.
pub async fn run(profiles: Vec<DnsProfile>) -> ProbeReport {
    let mut running = JoinSet::new();
    for (at, profile) in profiles.into_iter().enumerate() {
        let Some(template) = profile.doh_template.clone() else { continue };
        running.spawn(async move {
            let result = measure(&profile, &template).await;
            (at, profile.id, result)
        });
    }
    let mut results: Vec<(usize, ProbeResult)> = Vec::new();
    while let Some(joined) = running.join_next().await {
        let Ok((at, profile, result)) = joined else { continue };
        let coded = |err: &AppError| err.code().unwrap_or_else(|| ErrorCode::new("net.other"));
        let result = match result {
            Ok(ms) => ProbeResult { profile, latency_ms: Some(ms), error: None },
            Err(err) => {
                tracing::debug!(?profile, error = %err, "a DNS provider did not answer the probe");
                ProbeResult { profile, latency_ms: None, error: Some(coded(&err)) }
            }
        };
        results.push((at, result));
    }
    results.sort_by_key(|(at, _)| *at);
    let results: Vec<ProbeResult> = results.into_iter().map(|(_, r)| r).collect();
    let fastest = fastest(&results);
    ProbeReport { results, fastest }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::network::doh_presets;
    use crate::modules::network::model::CustomInput;

    #[test]
    fn the_question_is_a_plain_dns_message() {
        assert_eq!(URL_SAFE_NO_PAD.encode(question()), "AAABAAABAAAAAAAAB2V4YW1wbGUDY29tAAABAAE");
    }

    #[test]
    fn only_a_dns_answer_counts_as_one() {
        let answer = |flags: u8, code: u8, count: u8| {
            let mut m = question();
            m[2] = flags;
            m[3] = code;
            m[7] = count;
            m
        };
        assert!(is_answer(&answer(0x81, 0x80, 2)));
        assert!(!is_answer(&answer(0x01, 0x00, 0)), "the question itself");
        assert!(!is_answer(&answer(0x81, 0x83, 1)), "no such name");
        assert!(!is_answer(&answer(0x81, 0x80, 0)), "an empty answer");
        for junk in [&b""[..], b"\0\0\x81\x80", b"<html>Blocked by your provider</html>"] {
            assert!(!is_answer(junk));
        }
    }

    #[test]
    fn the_latency_is_the_median_in_whole_milliseconds() {
        let ms = |list: &[u64]| median(list.iter().map(|us| Duration::from_micros(*us)).collect());
        assert_eq!(ms(&[90_000, 12_400, 13_000]), Some(13), "one slow answer does not count");
        assert_eq!(ms(&[12_600, 12_600, 12_600]), Some(13));
        assert_eq!(ms(&[90, 90, 90]), Some(1));
        assert_eq!(ms(&[]), None);
    }

    #[test]
    fn the_fastest_is_one_that_answered() {
        let result = |profile, latency_ms| ProbeResult { profile, latency_ms, error: None };
        let list = [result(ProfileId::Cloudflare, None), result(ProfileId::Quad9, Some(30)), result(ProfileId::Google, Some(21))];
        assert_eq!(fastest(&list), Some(ProfileId::Google));
        assert_eq!(fastest(&list[..1]), None);
    }

    #[tokio::test]
    async fn a_resolver_at_home_is_never_contacted() -> AppResult<()> {
        let home = CustomInput { ipv4: vec!["192.168.1.2".into()], ipv6: vec![], doh_template: Some("https://dns.home.test/dns-query".into()) }.checked()?;
        let plain = CustomInput { ipv4: vec!["9.9.9.9".into()], ipv6: vec![], doh_template: None }.checked()?;
        let report = run(vec![home, plain]).await;
        assert_eq!(report.results.len(), 1, "a profile without DoH has nothing to measure");
        assert!(report.results.iter().all(|r| r.latency_ms.is_none() && r.error.is_some()));
        assert_eq!(report.fastest, None);
        Ok(())
    }

    /// The real providers: `cargo test -- --ignored real_providers --nocapture`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn real_providers_answer() {
        let report = run(doh_presets::all()).await;
        println!("{report:#?}");
        assert_eq!(report.results.len(), 5);
        assert!(report.fastest.is_some());
    }
}
