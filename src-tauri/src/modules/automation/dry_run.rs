//! "Test": what a rule *would* do, checked against this PC without doing it.
//! No game is needed and nothing changes — no download is paused, no plan
//! switched, no program closed, the PC does not sleep. Pure: the service
//! gathers a [`Probe`] (facts about this PC) and this words the result.

use serde::Serialize;

use super::focus;
use super::model::{Action, Rule, Trigger, dpi_command, dpi_label, fan_label, format_rate};
use super::sleep::COUNTDOWN_SECS;
use crate::core::event_bus::NetworkDpiCommand;

/// Facts about this PC the preview needs; `None` = could not be checked.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// Whether the plan the rule switches to exists on this PC.
    pub power_plan_available: Option<bool>,
    /// The programs running right now (names).
    pub running: Vec<String>,
}

/// One line of the preview; `ok: false` = the rule would not work as set up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryLine {
    pub ok: bool,
    pub text: String,
}

/// The preview of one rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DryRun {
    pub rule_name: String,
    /// Every line is `ok`.
    pub ok: bool,
    pub lines: Vec<DryLine>,
}

fn line(ok: bool, text: impl Into<String>) -> DryLine {
    DryLine { ok, text: text.into() }
}

pub fn trigger_text(trigger: Trigger) -> &'static str {
    match trigger {
        Trigger::GameLaunched => "Oyun açıldığında",
        Trigger::GameExited => "Oyun kapandığında",
        Trigger::SaveSynced => "Kayıt yedeklendiğinde",
        Trigger::SaveSyncFailed => "Kayıt yedeklenemediğinde",
        Trigger::AllDownloadsCompleted => "Tüm indirmeler bitince",
    }
}

/// The preview lines of `rule` under `probe`.
pub fn describe(rule: &Rule, probe: &Probe) -> DryRun {
    let mut lines = Vec::new();
    let scope = rule.game_title.as_deref().map_or_else(|| "herhangi bir oyunda".to_owned(), |t| format!("{t} için"));
    lines.push(line(true, if rule.trigger.has_game() { format!("{} ({scope}) tetiklenir", trigger_text(rule.trigger)) } else { format!("{} tetiklenir", trigger_text(rule.trigger)) }));
    if !rule.enabled {
        lines.push(line(true, "Kural şu an kapalı: gerçek bir olayda çalışmaz"));
    }
    match &rule.action {
        Action::PauseDownloads => lines.push(line(true, "Çalışan indirmeler duraklatılır; oyun kapanınca yalnızca bu kuralın duraklattıkları sürdürülür")),
        Action::LimitDownloads { kbps } => {
            lines.push(line(true, format!("İndirme hızı geçici olarak {} ile sınırlanır; oyun kapanınca kayıtlı sınır geri gelir", format_rate(*kbps))));
        }
        Action::PowerPlan { plan } => match probe.power_plan_available {
            Some(true) => lines.push(line(true, format!("Güç planı \"{}\" olur; oyun kapanınca önceki plan geri yüklenir", plan.label()))),
            Some(false) => lines.push(line(false, format!("Bu bilgisayarda \"{}\" güç planı yok; adım başarısız olurdu", plan.label()))),
            None => lines.push(line(false, "Güç planları okunamadı (powercfg)")),
        },
        Action::Notify => lines.push(line(true, "Uygulama içi bir bildirim gösterilir")),
        Action::CloudBackup => lines.push(line(true, "Oyunun kayıtları Google Drive'a yedeklenir (hesap bağlı ve oyun yok sayılmamış olmalı)")),
        Action::SystemSleep => {
            lines.push(line(true, format!("{COUNTDOWN_SECS} saniyelik iptal edilebilir bir geri sayım açılır; iptal edilmezse sistem uyutulur")));
            lines.push(line(true, "Açık oyun, kurulum, taşıma ya da yedek varsa geri sayım ancak o bitince başlar"));
            lines.push(line(true, "Test sırasında sistem uyutulmaz"));
        }
        Action::CloseProcesses { names } => {
            let protected = focus::protected_among(names);
            for name in names {
                if protected.contains(name) {
                    lines.push(line(false, format!("{name} korumalı bir program; asla kapatılmaz")));
                } else if probe.running.iter().any(|r| r.eq_ignore_ascii_case(name)) {
                    lines.push(line(true, format!("{name} şu an çalışıyor; oyun açılınca kapatılırdı")));
                } else {
                    lines.push(line(true, format!("{name} şu an çalışmıyor; çalışıyor olsaydı kapatılırdı")));
                }
            }
        }
        Action::NetworkDpiProfile { profile } => {
            lines.push(match dpi_command(profile) {
                Some(NetworkDpiCommand::Stop) => line(true, "DPI motoru çalışıyorsa durdurulur; oyun kapanınca yeniden başlatılır"),
                Some(command) => line(true, format!("DPI motoru çalışıyorsa \"{}\" profiline geçer; oyun kapanınca önceki profile döner", dpi_label(command))),
                None => line(false, "Bilinmeyen DPI profili; çalışmaz"),
            });
            lines.push(line(true, "DPI motoru kurulu değilse ya da çalışmıyorsa bu kural hiçbir şey yapmaz"));
        }
        Action::FanProfile { profile } => {
            lines.push(match fan_label(profile) {
                Some(label) => line(true, format!("Donanım servisi çalışıyorsa fanlar \"{label}\" profiline geçer; oyun kapanınca kendi profilinize döner")),
                None => line(false, "Bilinmeyen fan profili; çalışmaz"),
            });
            lines.push(line(true, "Servis kurulu değilse, çalışmıyorsa ya da fanları BIOS'a bıraktıysanız bu kural hiçbir şey yapmaz"));
        }
    }
    lines.push(line(true, "Hiçbir şey değiştirilmedi (kuru çalıştırma)"));
    DryRun { rule_name: rule.name.clone(), ok: lines.iter().all(|l| l.ok), lines }
}

/// Whether `probe` needs the PC's running programs (only focus mode does).
pub fn needs_processes(action: &Action) -> bool {
    matches!(action, Action::CloseProcesses { .. })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::automation::model::PowerPlan;

    fn rule(trigger: Trigger, action: Action) -> Rule {
        Rule { id: "r".into(), name: "Kural".into(), trigger, game_id: None, game_title: None, action, enabled: true, created_at: 0 }
    }

    fn texts(run: &DryRun) -> Vec<&str> {
        run.lines.iter().map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn a_dry_run_always_says_nothing_was_changed() {
        let run = describe(&rule(Trigger::GameLaunched, Action::PauseDownloads), &Probe::default());
        assert!(run.ok);
        assert_eq!(texts(&run).last().copied(), Some("Hiçbir şey değiştirilmedi (kuru çalıştırma)"));
        assert!(run.lines[0].text.starts_with("Oyun açıldığında (herhangi bir oyunda)"));
    }

    #[test]
    fn a_power_plan_missing_on_this_pc_fails_the_preview() {
        let high = Action::PowerPlan { plan: PowerPlan::HighPerformance };
        let ok = describe(&rule(Trigger::GameLaunched, high.clone()), &Probe { power_plan_available: Some(true), ..Probe::default() });
        assert!(ok.ok);
        let missing = describe(&rule(Trigger::GameLaunched, high.clone()), &Probe { power_plan_available: Some(false), ..Probe::default() });
        assert!(!missing.ok && texts(&missing).iter().any(|t| t.contains("güç planı yok")));
        assert!(!describe(&rule(Trigger::GameLaunched, high), &Probe::default()).ok, "unknown = not verified");
    }

    #[test]
    fn the_sleep_preview_names_the_countdown_and_never_sleeps() {
        let run = describe(&rule(Trigger::AllDownloadsCompleted, Action::SystemSleep), &Probe::default());
        assert!(run.ok);
        assert!(texts(&run).iter().any(|t| t.contains("60 saniyelik")));
        assert!(texts(&run).contains(&"Test sırasında sistem uyutulmaz"));
        assert!(texts(&run).iter().any(|t| t.contains("ancak o bitince")), "and what it waits for");
        assert!(run.lines[0].text.starts_with("Tüm indirmeler bitince tetiklenir"), "no game scope for downloads");
    }

    #[test]
    fn focus_mode_preview_reports_running_idle_and_protected_programs() {
        let action = Action::CloseProcesses { names: vec!["onedrive.exe".into(), "spotify.exe".into(), "csrss.exe".into()] };
        let probe = Probe { running: vec!["OneDrive.exe".into(), "explorer.exe".into()], ..Probe::default() };
        let run = describe(&rule(Trigger::GameLaunched, action), &probe);
        assert!(texts(&run).contains(&"onedrive.exe şu an çalışıyor; oyun açılınca kapatılırdı"));
        assert!(texts(&run).iter().any(|t| t.starts_with("spotify.exe şu an çalışmıyor")));
        assert!(texts(&run).contains(&"csrss.exe korumalı bir program; asla kapatılmaz"));
        assert!(!run.ok, "a protected name makes the rule not work as set up");
    }

    #[test]
    fn a_disabled_rule_is_called_out() {
        let mut off = rule(Trigger::SaveSynced, Action::Notify);
        off.enabled = false;
        assert!(texts(&describe(&off, &Probe::default())).iter().any(|t| t.contains("şu an kapalı")));
    }

    #[test]
    fn the_fan_preview_says_what_happens_and_when_nothing_does() {
        let fans = |profile: &str| describe(&rule(Trigger::GameLaunched, Action::FanProfile { profile: profile.into() }), &Probe::default());
        let gaming = fans("gaming");
        assert!(gaming.ok && texts(&gaming).iter().any(|t| t.contains("\"Oyun\"")) && texts(&gaming).iter().any(|t| t.contains("kurulu değilse")));
        assert!(!fans("Quiet").ok, "a rule stored before Step 9.2");
    }

    #[test]
    fn the_dpi_preview_says_what_happens_and_when_nothing_does() {
        let dpi = |profile: &str| describe(&rule(Trigger::GameLaunched, Action::NetworkDpiProfile { profile: profile.into() }), &Probe::default());
        let stop = dpi("stop");
        assert!(stop.ok && texts(&stop).iter().any(|t| t.contains("durdurulur")) && texts(&stop).iter().any(|t| t.contains("kurulu değilse")));
        assert!(texts(&dpi("turkey_minimal")).iter().any(|t| t.contains("\"Hafif\"")));
        assert!(!dpi("tr").ok, "a rule stored before Step 8.2b");
    }
}
