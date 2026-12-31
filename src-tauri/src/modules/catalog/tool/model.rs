//! What the page is told of the tool, and why it can fail.

use serde::Serialize;

use crate::core::error::{AppError, ErrorCode};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolPhase {
    /// The tool itself, or a newer version of it.
    Downloading,
    /// It reads the site.
    Reading,
    /// What it read goes into the catalog.
    Storing,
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ToolError {
    #[error("Oyun sitesine ulaşılamadı")]
    Unreachable,
    /// Refused us, or answered with something that is no answer.
    #[error("Oyun sitesi isteği yanıtlamadı")]
    Refused,
    /// A new version of the tool is needed, and there is none yet.
    #[error("Oyun sitesinin yapısı değişti; katalog aracının yeni sürümü gerekiyor")]
    SiteChanged,
    /// The signature or a checksum does not fit.
    #[error("Katalog aracının indirilen dosyası doğrulanamadı")]
    Signature,
    #[error("Virüs programı katalog aracını engelledi")]
    Antivirus,
    /// The tool, or its newest version, talks to a newer Vanta Deck.
    #[error("Katalog aracı daha yeni bir Vanta Deck istiyor")]
    NeedsApp,
    /// It did not start, broke off or gave no sign of life.
    #[error("Katalog aracı çalışmadı")]
    Failed,
}

impl ToolError {
    pub fn code(self) -> ErrorCode {
        ErrorCode::new(match self {
            Self::Unreachable => "catalogTool.unreachable",
            Self::Refused => "catalogTool.refused",
            Self::SiteChanged => "catalogTool.siteChanged",
            Self::Signature => "catalogTool.signature",
            Self::Antivirus => "catalogTool.antivirus",
            Self::NeedsApp => "catalogTool.needsApp",
            Self::Failed => "catalogTool.failed",
        })
    }
}

impl From<ToolError> for AppError {
    fn from(err: ToolError) -> Self {
        Self::RemoteCoded { message: err.to_string(), code: err.code() }
    }
}
