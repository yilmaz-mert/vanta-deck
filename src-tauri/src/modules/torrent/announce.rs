//! Windows notifications for downloads and planned installs (0.2.3,
//! `docs/ARCHITECTURE.md` §3.5.3): what a newly published list says that a
//! user away from the window wants to know. Pure: the service shows them
//! (`core::toast`) only while `main` is out of view, and holds them while a
//! game is open.
//!
//! # Interface
//! - [`Announcer::seen`]: the news a list brings, once each: a download that
//!   just finished (and what comes next), a "Kur ve unut" chain that just
//!   ended (done, stopped, or turned out to need the user) and a plan that was
//!   let go. The first list after start brings no chain news: those ended in
//!   an earlier run.
//! - [`Announcer::hold`] / [`Announcer::take_held`]: kept while a game runs.
//! - [`toast_text`]: the words of one notification for all of it, in the
//!   app's language. Names are the downloads' own (what was installed, or
//!   not, goes by the game's: the release's is so long that the end of the
//!   title is cut); nothing else goes in.

use std::collections::HashMap;

use super::installer::suggested_name;
use super::model::{AfterDownload, AutoInstallStage as Stage, AutoInstallStop as Stop, JustFinished, PayloadKind, PlanDrop, PlanDropped};
use crate::core::appearance::Locale;
use crate::core::event_bus::InstallLibraryOutcome;

/// One finished download as the announcer reads it.
#[derive(Debug, Clone, Copy)]
pub struct Card<'a> {
    pub id: i64,
    pub name: &'a str,
    pub kind: PayloadKind,
    pub chain: Option<Chain>,
}

/// A chain's state on its card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain {
    pub stage: Stage,
    pub stop: Option<Stop>,
    pub library: Option<InstallLibraryOutcome>,
}

/// What comes after a download that finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// It installs by itself.
    Install,
    /// The user goes on from its card.
    User,
    /// A film: nothing to install.
    Film,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    Finished { name: String, next: Next },
    /// Its plan was let go: nothing in it installs. Also says that it finished.
    PlanDropped { name: String, why: PlanDrop },
    Installed { name: String, library: Option<InstallLibraryOutcome> },
    /// Installed, but files failed the engine's check: not in the library.
    Damaged { name: String },
    NeedsWizard { name: String, why: Option<Stop> },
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
    pub fn seen(&mut self, cards: &[Card<'_>], just_finished: &[JustFinished], plans_dropped: &[PlanDropped]) -> Vec<News> {
        let mut news: Vec<News> = just_finished
            .iter()
            .map(|done| {
                let film = cards.iter().any(|card| card.id == done.id && matches!(card.kind, PayloadKind::Video | PayloadKind::Disc));
                finished(done, film)
            })
            .collect();
        news.extend(plans_dropped.iter().map(|plan| News::PlanDropped { name: plan.name.clone(), why: plan.why }));
        // Its finish has just said what its card says.
        let told = |id: i64| just_finished.iter().any(|done| done.id == id && done.after == AfterDownload::OwnSetup);
        if let Some(last) = &self.last {
            for card in cards {
                let Some(chain) = card.chain else { continue };
                if last.get(&card.id) == Some(&(chain.stage, chain.stop)) || told(card.id) {
                    continue;
                }
                let name = card.name.to_owned();
                news.push(match chain.stage {
                    Stage::Done => News::Installed { name, library: chain.library },
                    Stage::NeedsWizard => News::NeedsWizard { name, why: chain.stop },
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

/// The one piece of news of a download that just finished.
fn finished(done: &JustFinished, film: bool) -> News {
    let name = done.name.clone();
    match done.after {
        AfterDownload::User => News::Finished { name, next: if film { Next::Film } else { Next::User } },
        AfterDownload::Install => News::Finished { name, next: Next::Install },
        AfterDownload::OwnSetup => News::NeedsWizard { name, why: Some(Stop::OwnSetup) },
        AfterDownload::Dropped(why) => News::PlanDropped { name, why },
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
    let game = suggested_name;
    match (locale, news) {
        (Locale::Tr, News::Finished { name, next }) => (
            format!("İndirme tamamlandı: {name}"),
            match next {
                Next::Install => "Sırada kurulumu var, kendiliğinden başlar. Windows izin isteyince onayla.",
                Next::User => "Kurmak ya da klasörünü açmak için tıkla.",
                Next::Film => "Klasörünü açmak için tıkla.",
            }
            .to_owned(),
        ),
        (Locale::En, News::Finished { name, next }) => (
            format!("Download finished: {name}"),
            match next {
                Next::Install => "Its install comes next, by itself. Approve it when Windows asks for permission.",
                Next::User => "Click to install it or open its folder.",
                Next::Film => "Click to open its folder.",
            }
            .to_owned(),
        ),

        (Locale::Tr, News::PlanDropped { name, why }) => (
            // Nothing went wrong with a film: it is told as finished.
            if *why == PlanDrop::Video { format!("İndirme tamamlandı: {name}") } else { format!("{} kendiliğinden kurulmadı", game(name)) },
            match why {
                PlanDrop::Archive => "İndirme bitti. İçinde yalnızca arşiv var; klasörü açıp dosyaları çıkarman gerekiyor.",
                PlanDrop::Ready => "İndirme bitti. Oyun zaten oynanmaya hazır; kurulacak bir şey yok.",
                PlanDrop::Video => "Bu bir film ya da dizi; kurulacak bir şey yok. Klasörünü açmak için tıkla.",
                PlanDrop::Unknown => "İndirme bitti, ama içinde kurulum dosyası ya da oyun bulunamadı.",
            }
            .to_owned(),
        ),
        (Locale::En, News::PlanDropped { name, why }) => (
            if *why == PlanDrop::Video { format!("Download finished: {name}") } else { format!("{} didn't install by itself", game(name)) },
            match why {
                PlanDrop::Archive => "The download is done. It only holds archives; open the folder and unpack them.",
                PlanDrop::Ready => "The download is done. The game is ready to play as it is; there is nothing to install.",
                PlanDrop::Video => "It's a film or series, so there is nothing to install. Click to open its folder.",
                PlanDrop::Unknown => "The download is done, but no installer or game was found in it.",
            }
            .to_owned(),
        ),
        (Locale::Tr, News::Installed { name, library }) => (
            format!("{} kuruldu", game(name)),
            match library {
                Some(L::Added) => "Kütüphaneye eklendi",
                Some(L::Already) => "Zaten kütüphanedeydi",
                Some(L::Pick) => "Oyunu açan dosya belli değil; kütüphaneye eklerken sen seç",
                None => "Kurulum tamamlandı",
            }
            .to_owned(),
        ),
        (Locale::En, News::Installed { name, library }) => (
            format!("{} installed", game(name)),
            match library {
                Some(L::Added) => "Added to the library",
                Some(L::Already) => "Already in the library",
                Some(L::Pick) => "It isn't clear which file starts the game; choose it when you add it to the library",
                None => "The install is complete",
            }
            .to_owned(),
        ),
        (Locale::Tr, News::Damaged { name }) => (
            format!("{} kuruldu, ama dosyalarında sorun var", game(name)),
            "Bazı dosyalar sağlam görünmüyor; oyun kütüphaneye eklenmedi. Yeniden kurmayı dene.".to_owned(),
        ),
        (Locale::En, News::Damaged { name }) => (
            format!("{} installed, but some files have problems", game(name)),
            "Some files don't look intact, so the game wasn't added to the library. Try installing it again.".to_owned(),
        ),
        (Locale::Tr, News::NeedsWizard { name, why }) => (
            format!("{} kurulmak için seni bekliyor", game(name)),
            match why {
                Some(Stop::OwnSetup) => "İndirme hazır. Bu kurulum kendi penceresinde yapılıyor; Kur'a bas, adımları orada tamamla.",
                Some(Stop::MissingFiles) => "Kurulumun istediği bazı dosyalar indirilmemiş. Kur'a bas, neyin kurulacağını sen seç.",
                _ => "Vanta bu repack'i kendi başına kuramıyor. Kur'a bas, kurulum penceresinden devam et.",
            }
            .to_owned(),
        ),
        (Locale::En, News::NeedsWizard { name, why }) => (
            format!("{} is waiting for you to install it", game(name)),
            match why {
                Some(Stop::OwnSetup) => "The download is ready. This one installs in its own window; press Install and finish the steps there.",
                Some(Stop::MissingFiles) => "Some files the install needs were not downloaded. Press Install and choose what goes in.",
                _ => "Vanta can't install this repack by itself. Press Install and carry on in the install window.",
            }
            .to_owned(),
        ),
        (Locale::Tr, News::Stopped { name, stop }) => (
            format!("{} kurulmadı", game(name)),
            match stop {
                Some(Stop::PermissionDenied) => "Windows izni verilmedi, kurulum başlamadı. «İzin ver ve kur»a basarsan aynı seçimlerle başlar",
                Some(Stop::VerifyFailed) => "Doğrulama sorun buldu; kurulum dosyaları silinmedi",
                Some(Stop::NoTarget) => "Kurulacağı klasör kullanılamıyor; kurulum başlamadı",
                Some(Stop::NotEmpty) => "Kurulacağı klasörde zaten dosyalar var; Vanta üstüne kendiliğinden kurmaz",
                Some(Stop::NoSpace) => "Oyun sürücüye sığmıyor; kurulum başlamadı. Yer açınca «Yeniden dene»ye bas",
                _ => "Kurulum tamamlanamadı; kurulum dosyaları silinmedi",
            }
            .to_owned(),
        ),
        (Locale::En, News::Stopped { name, stop }) => (
            format!("{} wasn't installed", game(name)),
            match stop {
                Some(Stop::PermissionDenied) => "Windows permission was not given, so the install didn't start. Press «Allow and install» to start it with the same choices",
                Some(Stop::VerifyFailed) => "Verification found a problem; the setup files were kept",
                Some(Stop::NoTarget) => "The install folder can't be used; the install didn't start",
                Some(Stop::NotEmpty) => "The folder it goes into already holds files; Vanta doesn't install over them by itself",
                Some(Stop::NoSpace) => "The game doesn't fit on the drive; the install didn't start. Make room, then press «Try again»",
                _ => "The install didn't finish; the setup files were kept",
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
        Card { id, name, kind: PayloadKind::Repack, chain: stage.map(|stage| Chain { stage, stop: (stage == Stage::Stopped).then_some(Stop::InstallFailed), library: None }) }
    }

    fn done(id: i64, name: &str, after: AfterDownload) -> JustFinished {
        JustFinished { id, name: name.into(), after }
    }

    #[test]
    fn a_list_announces_finished_downloads_and_chains_that_just_ended_once() {
        let mut a = Announcer::default();
        // The first list: chains that ended before are not news, a finished download is.
        let first = a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Installing))], &[done(9, "Celeste", AfterDownload::User)], &[]);
        assert_eq!(first, [News::Finished { name: "Celeste".into(), next: Next::User }]);
        let second = a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Done)), card(3, "Waltz", Some(Stage::NeedsWizard))], &[], &[]);
        assert_eq!(second, [News::Installed { name: "Hades".into(), library: None }, News::NeedsWizard { name: "Waltz".into(), why: None }]);
        // The same list again says nothing.
        assert_eq!(a.seen(&[card(1, "Old", Some(Stage::Done)), card(2, "Hades", Some(Stage::Done)), card(3, "Waltz", Some(Stage::NeedsWizard))], &[], &[]), []);
        // A chain in the middle, or a download without one, is not news.
        assert_eq!(a.seen(&[card(4, "Fogg", Some(Stage::Verifying)), card(5, "Plain", None)], &[], &[]), []);
        assert_eq!(a.seen(&[card(4, "Fogg", Some(Stage::Stopped))], &[], &[]), [News::Stopped { name: "Fogg".into(), stop: Some(Stop::InstallFailed) }]);
    }

    #[test]
    fn a_planned_download_is_told_once_by_what_comes_next() {
        let waiting = |id: i64, name: &'static str, stage: Stage, stop: Option<Stop>| Card { id, name, kind: PayloadKind::Repack, chain: Some(Chain { stage, stop, library: None }) };
        let mut a = Announcer::default();
        a.seen(&[], &[], &[]);
        let gog = waiting(2, "Gog", Stage::NeedsWizard, Some(Stop::OwnSetup));
        let cards = [waiting(1, "Hades", Stage::Queued, None), gog, card(3, "Rar", None)];
        let finished = [done(1, "Hades", AfterDownload::Install), done(2, "Gog", AfterDownload::OwnSetup), done(3, "Rar", AfterDownload::Dropped(PlanDrop::Archive))];
        assert_eq!(
            a.seen(&cards, &finished, &[]),
            [
                News::Finished { name: "Hades".into(), next: Next::Install },
                News::NeedsWizard { name: "Gog".into(), why: Some(Stop::OwnSetup) },
                News::PlanDropped { name: "Rar".into(), why: PlanDrop::Archive },
            ]
        );
        assert_eq!(a.seen(&cards, &[], &[]), []);
        // Found out only at the start: its finish was told before.
        let dropped = [PlanDropped { name: "Hades".into(), why: PlanDrop::Ready }];
        assert_eq!(a.seen(&[card(1, "Hades", None), gog], &[], &dropped), [News::PlanDropped { name: "Hades".into(), why: PlanDrop::Ready }]);
        // The very first list after a start says it all the same.
        let mut fresh = Announcer::default();
        assert_eq!(fresh.seen(&cards, &finished, &[]).len(), 3);
    }

    #[test]
    fn a_finished_film_is_not_offered_for_installing() {
        let film = |id: i64, kind: PayloadKind| Card { kind, ..card(id, "Show", None) };
        let mut a = Announcer::default();
        let cards = [film(1, PayloadKind::Video), film(2, PayloadKind::Disc), film(3, PayloadKind::Unknown)];
        let news = a.seen(&cards, &[1, 2, 3].map(|id| done(id, "Show", AfterDownload::User)), &[]);
        assert_eq!(news, [Next::Film, Next::Film, Next::User].map(|next| News::Finished { name: "Show".into(), next }));
    }

    #[test]
    fn a_missed_permission_is_told_each_time_and_names_the_button() {
        let at = |stage: Stage, stop: Option<Stop>| [Card { id: 1, name: "Hades", kind: PayloadKind::Repack, chain: Some(Chain { stage, stop, library: None }) }];
        let mut a = Announcer::default();
        a.seen(&at(Stage::Permission, None), &[], &[]);
        for _ in 0..2 {
            assert_eq!(a.seen(&at(Stage::Stopped, Some(Stop::PermissionDenied)), &[], &[]).len(), 1);
            assert_eq!(a.seen(&at(Stage::Queued, None), &[], &[]), [], "pressed: back in line");
        }
        let text = |locale, stop| toast_text(locale, &[News::Stopped { name: "Hades".into(), stop: Some(stop) }]).map(|(_, text)| text).unwrap_or_default();
        assert!(text(Locale::Tr, Stop::PermissionDenied).contains("«İzin ver ve kur»"));
        assert!(text(Locale::En, Stop::PermissionDenied).contains("«Allow and install»"));
        assert!(text(Locale::Tr, Stop::NoSpace).contains("«Yeniden dene»"));
        assert!(text(Locale::En, Stop::NoSpace).contains("«Try again»"));
        assert_ne!(text(Locale::Tr, Stop::NotEmpty), text(Locale::Tr, Stop::NoTarget));
    }

    #[test]
    fn the_words_of_a_finished_download_follow_its_plan() {
        let text = |locale, news| toast_text(locale, &[news]).map(|(_, text)| text).unwrap_or_default();
        let finished = |next| News::Finished { name: "Hades".into(), next };
        assert!(text(Locale::Tr, finished(Next::User)).starts_with("Kurmak"));
        assert!(text(Locale::Tr, finished(Next::Install)).contains("kendiliğinden") && text(Locale::Tr, finished(Next::Install)).contains("Windows izin"));
        assert!(!text(Locale::En, finished(Next::Install)).contains("Click to install") && text(Locale::En, finished(Next::Install)).contains("permission"));
        for locale in [Locale::Tr, Locale::En] {
            assert_ne!(text(locale, finished(Next::Film)), text(locale, finished(Next::User)), "a film is not installed");
            let title = |news| toast_text(locale, &[news]).map(|(title, _)| title);
            assert_eq!(title(News::PlanDropped { name: "Hades".into(), why: PlanDrop::Video }), title(finished(Next::Film)), "nothing went wrong");
            let reasons = [Stop::OwnSetup, Stop::MissingFiles, Stop::Unsupported].map(|why| text(locale, News::NeedsWizard { name: "Hades".into(), why: Some(why) }));
            assert!(reasons[0] != reasons[1] && reasons[1] != reasons[2] && reasons[0] != reasons[2]);
            assert!(!reasons[0].contains("repack"), "a GOG installer is no repack");
            let drops = [PlanDrop::Archive, PlanDrop::Ready, PlanDrop::Unknown].map(|why| text(locale, News::PlanDropped { name: "Hades".into(), why }));
            assert!(drops[0] != drops[1] && drops[1] != drops[2] && drops[0] != drops[2]);
        }
    }

    #[test]
    fn what_comes_after_a_download_reads_the_same_in_the_webview() {
        let word = |after: AfterDownload| serde_json::to_value(after).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default();
        assert_eq!([AfterDownload::User, AfterDownload::Install, AfterDownload::OwnSetup].map(word), ["user", "install", "ownSetup"]);
        assert_eq!([PlanDrop::Archive, PlanDrop::Ready, PlanDrop::Video, PlanDrop::Unknown].map(|why| word(AfterDownload::Dropped(why))), ["archive", "ready", "video", "unknown"]);
    }

    #[test]
    fn held_news_wait_for_the_game_and_only_the_newest_are_kept() {
        let mut a = Announcer::default();
        a.hold((0..25).map(|i| News::Finished { name: i.to_string(), next: Next::User }).collect());
        let held = a.take_held();
        assert_eq!(held.len(), HELD_MAX);
        assert_eq!(held.first(), Some(&News::Finished { name: "5".into(), next: Next::User }));
        assert!(a.take_held().is_empty());
    }

    #[test]
    fn one_notification_carries_one_or_many() {
        assert_eq!(toast_text(Locale::En, &[]), None);
        let one = toast_text(Locale::Tr, &[News::Installed { name: "Hades".into(), library: Some(InstallLibraryOutcome::Added) }]);
        assert_eq!(one, Some(("Hades kuruldu".to_owned(), "Kütüphaneye eklendi".to_owned())));
        let many = toast_text(Locale::En, &[News::Finished { name: "A".into(), next: Next::User }, News::Stopped { name: "B".into(), stop: Some(Stop::PermissionDenied) }]);
        assert_eq!(many, Some(("Downloads: 2 updates".to_owned(), "Download finished: A · B wasn't installed".to_owned())));
    }

    #[test]
    fn a_damaged_install_never_reads_like_a_good_one() {
        let name = || "Hades".to_owned();
        for locale in [Locale::Tr, Locale::En] {
            let (title, text) = toast_text(locale, &[News::Damaged { name: name() }]).unwrap_or_default();
            let (pick_title, pick_text) = toast_text(locale, &[News::Installed { name: name(), library: Some(InstallLibraryOutcome::Pick) }]).unwrap_or_default();
            assert!(title.starts_with("Hades") && title != pick_title, "among other news only the title is shown: {title}");
            assert_ne!(text, pick_text);
        }
    }

    #[test]
    fn what_happened_to_a_game_stands_behind_its_own_name() {
        let release = "Trails through Daybreak II - Ultimate Edition (v1.2 + 41 DLCs, MULTi6) [FitGirl Repack]";
        let title = |news| toast_text(Locale::Tr, &[news]).map(|(title, _)| title).unwrap_or_default();
        assert_eq!(title(News::Stopped { name: release.into(), stop: None }), "Trails through Daybreak II - Ultimate Edition kurulmadı");
        assert_eq!(title(News::Installed { name: release.into(), library: None }), "Trails through Daybreak II - Ultimate Edition kuruldu");
        assert_eq!(title(News::Finished { name: release.into(), next: Next::User }), format!("İndirme tamamlandı: {release}"), "the download keeps its name");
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
