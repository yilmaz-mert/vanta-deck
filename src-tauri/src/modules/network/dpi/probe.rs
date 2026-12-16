//! Whether Discord and e-Devlet open from here, and which profile does it
//! best. Ordinary HTTPS requests through `core::net`, so the packets go the
//! same way as a browser's: through the service when it runs.
//!
//! An answer needs a completed TLS handshake with the site's own certificate,
//! so a provider's block page is never taken for one; what the answer *says*
//! (an error status, a page larger than we read) does not matter.

use std::time::{Duration, Instant};

use tokio::task::JoinSet;

use vanta_dpi_service::profiles::Profile;

use super::model::{AccessResult, AccessTarget, ProfileTrial};
use crate::core::error::{AppError, AppResult, ErrorCode};
use crate::core::net::{self, NetError, Validators};

/// For both sites together: they are asked at the same time.
const TIMEOUT: Duration = Duration::from_secs(4);
/// The page itself is not needed.
const MAX_BODY: usize = 64 * 1024;
const TARGETS: [(AccessTarget, &str); 2] = [(AccessTarget::Discord, "https://discord.com/"), (AccessTarget::EDevlet, "https://www.turkiye.gov.tr/")];

/// `None` for an error that came after the site had answered.
fn unreachable(err: &AppError) -> Option<ErrorCode> {
    match err {
        AppError::Net(NetError::Status(_) | NetError::TooLarge(_) | NetError::CloudflareChallenge) => None,
        other => Some(other.code().unwrap_or_else(|| ErrorCode::new("net.other"))),
    }
}

/// A new client each time: a connection that is already open would prove
/// nothing about opening one.
async fn ask(url: &str) -> Result<u32, ErrorCode> {
    let request = async {
        let client = net::client(concat!("VantaDeck/", env!("CARGO_PKG_VERSION")))?;
        let started = Instant::now();
        let answer: AppResult<_> = net::fetch_within(&client, url, MAX_BODY, &Validators::default(), TIMEOUT).await;
        let took = started.elapsed();
        answer.map(|_| took).or_else(|err| if unreachable(&err).is_none() { Ok(took) } else { Err(err) })
    };
    match tokio::time::timeout(TIMEOUT, request).await {
        Ok(Ok(took)) => Ok(u32::try_from(took.as_millis()).unwrap_or(u32::MAX).max(1)),
        Ok(Err(err)) => Err(unreachable(&err).unwrap_or_else(|| ErrorCode::new("net.other"))),
        Err(_) => Err(ErrorCode::new("net.timeout")),
    }
}

/// Both sites at once, in the order of [`TARGETS`]. At most [`TIMEOUT`].
pub async fn test_access() -> Vec<AccessResult> {
    let mut running = JoinSet::new();
    for (at, (target, url)) in TARGETS.into_iter().enumerate() {
        running.spawn(async move { (at, target, ask(url).await) });
    }
    let mut results: Vec<(usize, AccessResult)> = Vec::new();
    while let Some(joined) = running.join_next().await {
        let Ok((at, target, answer)) = joined else { continue };
        let (latency_ms, error) = match answer {
            Ok(ms) => (Some(ms), None),
            Err(code) => (None, Some(code)),
        };
        results.push((at, AccessResult { target, latency_ms, error }));
    }
    results.sort_by_key(|(at, _)| *at);
    results.into_iter().map(|(_, result)| result).collect()
}

/// Every ready-made profile, the one in use first: an equally good one is no
/// reason to change.
pub fn order(chosen: Profile) -> Vec<Profile> {
    std::iter::once(chosen).chain(Profile::READY_MADE.into_iter().filter(|p| *p != chosen)).collect()
}

/// The first profile that reaches the most sites, unless a later one is
/// clearly faster (a fifth, more than one measurement varies). Reaching
/// Discord is what the engine is for: without it there is no best.
pub fn best(trials: &[ProfileTrial]) -> Option<Profile> {
    let score = |trial: &ProfileTrial| {
        let answered: Vec<u64> = trial.results.iter().filter_map(|r| r.latency_ms).map(u64::from).collect();
        (answered.len(), answered.iter().sum::<u64>())
    };
    let mut best: Option<(Profile, usize, u64)> = None;
    let opens_discord = |trial: &&ProfileTrial| trial.results.iter().any(|r| r.target == AccessTarget::Discord && r.latency_ms.is_some());
    for trial in trials.iter().filter(opens_discord) {
        let (reached, total) = score(trial);
        let better = best.is_none_or(|(_, most, fastest)| reached > most || (reached == most && total * 5 < fastest * 4));
        if better {
            best = Some((trial.profile, reached, total));
        }
    }
    best.map(|(profile, ..)| profile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial(profile: Profile, discord: Option<u32>, edevlet: Option<u32>) -> ProfileTrial {
        let result = |target, latency_ms: Option<u32>| AccessResult { target, latency_ms, error: latency_ms.is_none().then(|| ErrorCode::new("net.timeout")) };
        ProfileTrial { profile, results: vec![result(AccessTarget::Discord, discord), result(AccessTarget::EDevlet, edevlet)] }
    }

    #[test]
    fn the_profile_in_use_is_tried_first_and_every_other_once() {
        let order = order(Profile::TurkeyMinimal);
        assert_eq!(order, [Profile::TurkeyMinimal, Profile::TurkeyBalanced, Profile::TurkeyDisorder, Profile::TurkeyFakeTtlLow]);
    }

    #[test]
    fn the_best_reaches_the_most_and_small_differences_do_not_count() {
        use Profile::{TurkeyBalanced as Balanced, TurkeyDisorder as Disorder, TurkeyMinimal as Minimal};
        let found = best(&[trial(Balanced, Some(200), None), trial(Disorder, Some(400), Some(300)), trial(Minimal, None, Some(20))]);
        assert_eq!(found, Some(Disorder), "both sites beat one fast one");
        assert_eq!(best(&[trial(Balanced, Some(100), Some(100)), trial(Disorder, Some(90), Some(95))]), Some(Balanced), "no reason to change");
        assert_eq!(best(&[trial(Balanced, Some(500), Some(500)), trial(Disorder, Some(90), Some(95))]), Some(Disorder));
        assert_eq!(best(&[trial(Balanced, None, Some(50)), ProfileTrial { profile: Minimal, results: vec![] }]), None, "nothing opened Discord");
    }

    #[test]
    fn any_answer_over_tls_counts_whatever_it_says() {
        for answered in [NetError::Status(403), NetError::TooLarge(0), NetError::CloudflareChallenge] {
            assert_eq!(unreachable(&answered.into()), None);
        }
        assert_eq!(unreachable(&NetError::Connect.into()).map(|c| c.code).as_deref(), Some("net.connect"));
        assert_eq!(unreachable(&NetError::Timeout.into()).map(|c| c.code).as_deref(), Some("net.timeout"));
    }

    /// The real sites, from wherever this runs; changes nothing:
    /// `cargo test -- --ignored real_sites --nocapture`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn real_sites_answer_or_say_why_not() {
        let results = test_access().await;
        println!("{results:#?}");
        assert_eq!(results.iter().map(|r| r.target).collect::<Vec<_>>(), [AccessTarget::Discord, AccessTarget::EDevlet]);
        assert!(results.iter().all(|r| r.latency_ms.is_some() != r.error.is_some()));
    }
}
