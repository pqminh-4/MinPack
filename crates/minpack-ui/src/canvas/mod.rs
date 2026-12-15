pub mod sunburst;
pub mod telemetry;
pub mod treemap;

use crate::theme::Palette;
use iced::Color;
use minpack_core::FileCategory;

pub fn category_color(cat: FileCategory, p: Palette) -> Color {
    match cat {
        FileCategory::ArchivesAndIso => p.accent,
        FileCategory::Vault => p.warning,
        FileCategory::DocumentsAndPdf => p.danger,
        FileCategory::ImagesAndVector => p.blue,
        FileCategory::SourceCode => p.purple,
        FileCategory::Other => p.success,
    }
}
