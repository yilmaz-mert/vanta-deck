//! What a notification says when "Play: …" in the tray icon's menu or a game's
//! desktop shortcut could not start the game, or that shortcut could not be
//! made after an install: no page asked for it, so none can tell. Pure.

use crate::core::appearance::Locale;
use crate::core::error::AppError;

/// `None`: nothing to tell. The user said no to Windows' question (UAC).
/// `held`: its folder is being moved or removed right now.
pub fn failure_text(locale: Locale, title: &str, err: &AppError, held: bool) -> Option<(String, String)> {
    if matches!(err, AppError::ElevationCancelled) {
        return None;
    }
    let head = match locale {
        Locale::Tr => format!("{title} başlatılamadı"),
        Locale::En => format!("Couldn't start {title}"),
    };
    let why = match (locale, err) {
        (Locale::Tr, _) if held => "Klasörü taşınıyor ya da siliniyor. Bitince yeniden dene.",
        (Locale::En, _) if held => "Its folder is being moved or removed. Try again when that is done.",
        (Locale::Tr, AppError::NotFound(_)) => "Programı yerinde yok. Kütüphaneyi açmak için tıkla.",
        (Locale::En, AppError::NotFound(_)) => "Its program is not where it was. Click to open the library.",
        (Locale::Tr, _) => "Kütüphaneyi açmak için tıkla.",
        (Locale::En, _) => "Click to open the library.",
    };
    Some((head, why.to_owned()))
}

/// A shortcut whose game is not in the library any more.
pub fn missing_text(locale: Locale) -> (String, String) {
    let (head, why) = match locale {
        Locale::Tr => ("Bu kısayolun oyunu kütüphanede yok", "Kısayolu silebilirsin. Kütüphaneyi açmak için tıkla."),
        Locale::En => ("This shortcut's game is not in the library", "You can delete the shortcut. Click to open the library."),
    };
    (head.to_owned(), why.to_owned())
}

/// The shortcut asked for with an install could not be put on the desktop.
pub fn no_shortcut_text(locale: Locale, title: &str) -> (String, String) {
    match locale {
        Locale::Tr => (format!("{title} için kısayol oluşturulamadı"), "Oyunun sayfasından yeniden deneyebilirsin. Kütüphaneyi açmak için tıkla.".to_owned()),
        Locale::En => (format!("Couldn't make a shortcut for {title}"), "You can try again on the game's page. Click to open the library.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_failed_is_told_in_the_interface_language_without_the_error_itself() {
        let missing = AppError::NotFound("Çalıştırılabilir dosya".into());
        let text = |locale, err: &AppError, held| failure_text(locale, "Hades", err, held).unwrap_or_default();
        assert_eq!(text(Locale::Tr, &missing, false).0, "Hades başlatılamadı");
        assert_eq!(text(Locale::En, &missing, false).0, "Couldn't start Hades");
        assert!(text(Locale::Tr, &missing, false).1.starts_with("Programı yerinde yok"));
        assert!(text(Locale::En, &missing, true).1.contains("moved or removed"));
        let private = AppError::Io(std::io::Error::other("C:\\Users\\someone\\Hades.exe"));
        assert_eq!(text(Locale::En, &private, false).1, "Click to open the library.");
    }

    #[test]
    fn a_no_to_windows_question_is_the_users_own() {
        assert_eq!(failure_text(Locale::Tr, "Hades", &AppError::ElevationCancelled, false), None);
    }
}
