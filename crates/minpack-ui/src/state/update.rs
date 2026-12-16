//! Auto-Update UI state (Ed25519 v2 + Dual SHA-256/BLAKE3 + async applier).

use iced::widget::markdown;
use minpack_updater::UpdateOffer;

pub enum UpdateState {
    Idle,
    Checking,
    Available {
        offer: UpdateOffer,
        notes_vi: markdown::Content,
        notes_en: markdown::Content,
    },
    Downloading {
        offer: UpdateOffer,
        notes_vi: markdown::Content,
        notes_en: markdown::Content,
        done: u64,
        total: u64,
        speed_bps: u64,
    },
    Applying,
    Error(String),
}
