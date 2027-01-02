//! What the page is told of the tool, and the words for why it can fail.

use serde::Serialize;

use crate::core::error::{AppError, ErrorCode};
pub use crate::core::source_tool::Phase as ToolPhase;
use crate::core::source_tool::{Step, ToolFault};

/// What a run is doing now. Mirrored by `CatalogToolStep` in `src/lib/tauri.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStep {
    pub phase: ToolPhase,
    /// While reading: posts read so far, and all of them if the site said so.
    pub posts: u64,
    /// Games found so far; not every version of the tool counts them.
    pub games: Option<u64>,
    pub total: Option<u64>,
}

impl From<Step> for ToolStep {
    fn from(Step { phase, progress }: Step) -> Self {
        Self { phase, posts: progress.read, games: progress.found, total: progress.total }
    }
}

/// Mirrored by `CatalogToolState` in `src/lib/tauri.ts`. How its last run went
/// says its row among the sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogToolState {
    pub source_id: i64,
    /// `None` while it does not run.
    pub step: Option<ToolStep>,
    /// The whole archive has been read at least once.
    pub ready: bool,
    /// The version of the tool that is installed.
    pub version: Option<String>,
    /// JSON catalogs its first reading switched off, until the user has seen it.
    pub switched_off: u32,
}

/// Each has a code the frontend words (`src/lib/error-text.ts`).
pub fn words(fault: ToolFault) -> AppError {
    let (code, message) = match fault {
        ToolFault::Unreachable => ("catalogTool.unreachable", "Oyun sitesine ulaşılamadı"),
        ToolFault::Refused => ("catalogTool.refused", "Oyun sitesi isteği yanıtlamadı"),
        ToolFault::SiteChanged => ("catalogTool.siteChanged", "Oyun sitesinin yapısı değişti; katalog aracının yeni sürümü gerekiyor"),
        ToolFault::Signature => ("catalogTool.signature", "Katalog aracının indirilen dosyası doğrulanamadı"),
        ToolFault::Antivirus => ("catalogTool.antivirus", "Virüs programı katalog aracını engelledi"),
        ToolFault::NeedsApp => ("catalogTool.needsApp", "Katalog aracı daha yeni bir Vanta Deck istiyor"),
        ToolFault::Failed => ("catalogTool.failed", "Katalog aracı çalışmadı"),
    };
    AppError::RemoteCoded { message: message.into(), code: ErrorCode::new(code) }
}
