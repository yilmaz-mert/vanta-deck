//! Windows notifications for downloads and planned installs (0.2.3,
//! `docs/ARCHITECTURE.md` §3.5.3): what a newly published list says that a
//! user away from the window wants to know. Pure: the service shows them
//! (`core::toast`) only while `main` is out of view, and holds them while a
//! game is open.
//!
//! # Interface
//! - [`Announcer::seen`]: the news a list brings, once each: a download that
//!   just finished, and a "Kur ve unut" chain that just ended (done, stopped,
//!   or turned out to need the wizard). The first list after start brings no
//!   chain news: those ended in an earlier run.
//! - [`Announcer::hold`] / [`Announcer::take_held`]: kept while a game runs.
//! - [`toast_text`]: the words of one notification for all of it, in the
//!   app's language. Names are the downloads' own; nothing else goes in.

use std::collections::HashMap;

use super::model::{AutoInstallStage as Stage, AutoInstallStop as Stop};
use crate::core::appearance::Locale;
use crate::core::event_bus::InstallLibraryOutcome;

/// One finished download as the announcer reads it.
#[derive(Debug, Clone, Copy)]
pub struct Card<'a> {
    pub id: i64,
    pub name: &'a str,
    pub chain: Option<Chain>,
}

/// A chain's state on its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain {
    pub stage: Stage,
    pub stop: Option<Stop>,
    pub library: Option<InstallLibraryOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Finished { name: String },
    Installed { name: String, library: Option<InstallLibraryOutcome> },
    NeedsWizard { name: String },
    Stopped { name: String, stop: Option<Stop> },
    /// The list of downloads was damaged; this many came back from its copy, paused.
    ListRestored { count: usize },
    /// The list of downloads was damaged and there was no copy of it.
    ListLost,
    /// The list of downloads could not be put in order: no room on its drive.
    ListStuck,
}

/// What is kept for after a game, at most; the oldest go first.
const HELD_MAX: usize = 20;

#[derive(Debug, Default)]
pub struct Announcer {
    /// Each chain's stage and stop in the last list; `None` before the first.
    last: Option<HashMap<i64, (Stage, Option<Stop>)>>,
    held: Vec<News>,
}

impl Announcer {
    pub fn seen(&mut self, cards: &[Card<'_>], just_finished: &[String]) -> Vec<News> {
        let mut news: Vec<News> = just_finished.iter().map(|name| News::Finished { name: name.clone() }).collect();
        if let Some(last) = &self.last {
            for card in cards {
                let Some(chain) = card.chain else { continue };
                if last.get(&card.id) == Some(&(chain.stage, chain.stop)) {
                    continue;
                }
                let name = card.name.to_owned();
                news.push(match chain.stage {
                    Stage::Done => News::Installed { name, library: chain.library },
                    Stage::NeedsWizard => News::NeedsWizard { name },
                    Stage::Stopped => News::Stopped { name, stop: chain.stop },
                    _ => continue,
                });
            }
        }
        self.last = Some(cards.iter().filter_map(|card| card.chain.map(|chain| (card.id, (chain.stage, chain.stop)))).collect());
        news
    }

    pub fn hold(&mut self, news: Vec<News>) {
        self.held.extend(news);
        let over = self.held.len().saturating_sub(HELD_MAX);
        self.held.drain(..over);
    }

    pub fn take_held(&mut self) -> Vec<News> {
        std::mem::take(&mut self.held)
    }
}

/// One notification for `news`: its own words when it is one, its titles
/// one after the other when there are more. `None` = nothing to say.
pub fn toast_text(locale: Locale, news: &[News]) -> Option<(String, String)> {
    match news {
        [] => None,
        [one] => Some(words(locale, one)),
        many => {
            let title = match locale {
                Locale::Tr => format!("İndirilenler: {} yeni durum", many.len()),
                Locale::En => format!("Downloads: {} updates", many.len()),
            };
            let titles: Vec<String> = many.iter().map(|news| words(locale, news).0).collect();
            Some((title, titles.join(" · ")))
        }
    }
}

fn words(locale: Locale, news: &News) -> (String, String) {
    use InstallLibraryOutcome as L;
    match (locale, news) {
        (Locale::Tr, News::Finished { name }) => (format!("İndirme tamamlandı: {name}"), "Kurmak ya da klasörünü açmak için tıkla.".to_owned()),
        (Locale::En, News::Finished { name }) => (format!("Download finished: {name}"), "Click to install it or open its folder.".to_owned()),
        (Locale::Tr, News::Installed { name, library }) => (
            format!("{name} kuruldu"),
            match library {
                Some(L::Added) => "Kütüphaneye eklendi",
                Some(L::Already) => "Zaten kütüphanedeydi",
                Some(L::Pick) => "Kütüphaneye eklemek için seç",
                None => "Kurulum tamamlandı",
            }
            .to_owned(),
        ),
        (Locale::En, News::Installed { name, library }) => (
            format!("{name} installed"),
            match library {
                Some(L::Added) => "Added to the library",
                Some(L::Already) => "Already in the library",
                Some(L::Pick) => "Pick it to add it to the library",
                None => "The install is complete",
            }
            .to_owned(),
        ),
        (Locale::Tr, News::NeedsWizard { name }) => (
            format!("{name} sihirbazla kurulur"),
            "İndirme hazır; bu repack'i yalnızca kendi sihirbazı kurabilir. Kur'a bastığında açılır.".to_owned(),
        ),
        (Locale::En, News::NeedsWizard { name }) => (
            format!("{name} installs with its wizard"),
            "The download is ready; only this repack's own wizard can install it. It opens when you press Install.".to_owned(),
        ),
        (Locale::Tr, News::Stopped { name, stop }) => (
            format!("{name} kurulmadı"),
            match stop {
                Some(Stop::PermissionDenied) => "Windows izni verilmedi; kurulum başlamadı, hiçbir şey silinmedi",
                Some(Stop::VerifyFailed) => "Doğrulama sorun buldu; kurulum dosyaları silinmedi",
                Some(Stop::NoTarget) => "Kurulacağı klasör kullanılamıyor; kurulum başlamadı",
                Some(Stop::NoSpace) => "Oyun sürücüye sığmıyor; kurulum başlamadı. Yer açınca Kur'a bas",
                Some(Stop::InstallFailed) | None => "Kurulum tamamlanamadı; kurulum dosyaları silinmedi",
            }
            .to_owned(),
        ),
        (Locale::En, News::Stopped { name, stop }) => (
            format!("{name} wasn't installed"),
            match stop {
                Some(Stop::PermissionDenied) => "Windows permission was not given; the install didn't start and nothing was deleted",
                Some(Stop::VerifyFailed) => "Verification found a problem; the setup files were kept",
                Some(Stop::NoTarget) => "The install folder can't be used; the install didn't start",
                Some(Stop::NoSpace) => "The game doesn't fit on the drive; the install didn't start. Make room, then press Install",
                Some(Stop::InstallFailed) | None => "The install didn't finish; the setup files were kept",
            }
            .to_owned(),
        ),
        (Locale::Tr, News::ListRestored { count }) => (
            "İndirme listesi onarıldı".to_owned(),
            format!("Listenin dosyası bozulmuştu. {count} indirme yedekten geri geldi ve duraklatıldı; sürdürmek için tıkla."),
        ),
        (Locale::En, News::ListRestored { count }) => (
            "The download list was repaired".to_owned(),
            format!("Its file was damaged. Downloads brought back from the copy, paused: {count}. Click to resume them."),
        ),
        (Locale::Tr, News::ListStuck) => (
            "İndirme listesi açılamadı".to_owned(),
            "Listenin dosyası yazılamadı; sürücü dolu olabilir. Windows sürücüsünde yer aç, sonra Vanta Deck'i yeniden başlat.".to_owned(),
        ),
        (Locale::En, News::ListStuck) => (
            "The download list couldn't be opened".to_owned(),
            "Its file couldn't be written; the drive may be full. Free up space on the Windows drive, then restart Vanta Deck.".to_owned(),
        ),
        (Locale::Tr, News::ListLost) => (
            "İndirme listesi kayboldu".to_owned(),
            "Listenin dosyası bozulmuştu. İnen dosyaların diskte duruyor; yarım kalanları yeniden eklemen gerekir, onlar baştan iner.".to_owned(),
        ),
        (Locale::En, News::ListLost) => (
            "The download list was lost".to_owned(),
            "Its file was damaged. The files you downloaded are still on the disk; add the unfinished ones again, they download from the start.".to_owned(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: i64, name: &str, stage: Option<Stage>) -> Card<'_> {
        Card { id, name, chain: stage.map(|stage| Chain { stage, stop: (stage == Stage::Stopped).then_some(Stop::InstallFailed), library: None }) }
    }

    #[test]
    fn a_list_announces_finished_downloads_and_chains_that_just_ended_once() {
        let mut a = Announcer::default();
        // The first list: chains that ended before are not news, a finished download is.
        let first = a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Installing))], &["Celeste".to_owned()]);
        assert_eq!(first, [News::Finished { name: "Celeste".into() }]);
        let second = a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Done)), card(3, "Waltz", Some(Stage::NeedsWizard))], &[]);
        assert_eq!(second, [News::Installed { name: "Hades".into(), library: None }, News::NeedsWizard { name: "Waltz".into() }]);
        // The same list again says nothing.
        assert_eq!(a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Done)), card(3, "Waltz", Some(Stage::NeedsWizard))], &[]), []);
        // A chain in the middle, or a download without one, is not news.
        assert_eq!(a.seen(&[card(4, "Fogg", Some(Stage::Verifying)), card(5, "Plain", None)], &[]), []);
        assert_eq!(a.seen(&[card(4, "Fogg", Some(Stage::Stopped))], &[]), [News::Stopped { name: "Fogg".into(), stop: Some(Stop::InstallFailed) }]);
    }

    #[test]
    fn held_news_wait_for_the_game_and_only_the_newest_are_kept() {
        let mut a = Announcer::default();
        a.hold((0..25).map(|i| News::Finished { name: i.to_string() }).collect());
        let held = a.take_held();
        assert_eq!(held.len(), HELD_MAX);
        assert_eq!(held.first(), Some(&News::Finished { name: "5".into() }));
        assert!(a.take_held().is_empty());
    }

    #[test]
    fn one_notification_carries_one_or_many() {
        assert_eq!(toast_text(Locale::En, &[]), None);
        let one = toast_text(Locale::Tr, &[News::Installed { name: "Hades".into(), library: Some(InstallLibraryOutcome::Added) }]);
        assert_eq!(one, Some(("Hades kuruldu".to_owned(), "Kütüphaneye eklendi".to_owned())));
        let many = toast_text(Locale::En, &[News::Finished { name: "A".into() }, News::Stopped { name: "B".into(), stop: Some(Stop::PermissionDenied) }]);
        assert_eq!(many, Some(("Downloads: 2 updates".to_owned(), "Download finished: A · B wasn't installed".to_owned())));
    }

    #[test]
    fn a_repaired_list_says_what_became_of_the_downloads() {
        let text = |locale, news| toast_text(locale, &[news]).map(|(_, text)| text).unwrap_or_default();
        assert!(text(Locale::Tr, News::ListRestored { count: 3 }).contains("3 indirme yedekten geri geldi ve duraklatıldı"));
        assert!(text(Locale::En, News::ListRestored { count: 3 }).contains("paused: 3"));
        for (locale, words) in [(Locale::Tr, ["diskte duruyor", "baştan iner"]), (Locale::En, ["still on the disk", "from the start"])] {
            let lost = text(locale, News::ListLost);
            assert!(words.iter().all(|word| lost.contains(word)), "{lost}");
        }
    }
}
