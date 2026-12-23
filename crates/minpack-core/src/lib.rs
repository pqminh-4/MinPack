pub mod crypto;
pub mod encoding;
pub mod error;
pub mod format;
pub mod preview;
pub mod progress;
pub mod security;
pub mod vfs;

pub use crypto::{PasswordStrength, evaluate_password_strength};

pub use encoding::{EncodingChoice, EncodingReport};
pub use error::{CoreError, CoreResult};
pub use format::{
    ArchiveFormat, ArchiveMutation, ModifyOptions, ModifyReport, OpenedArchive, create_archive,
    detect_format, detect_split_volumes, modify_archive, split_archive_file,
    split_archive_file_with_cancel,
    zip_fmt::{rewrite_zip_utf8, rewrite_zip_utf8_with_cancel},
};
pub use preview::{
    PreviewKind, RenderedPdfPage, RenderedRgba, classify_preview, decode_image_rgba,
    decode_preview_text, render_pdf_page_rgba, render_svg_rgba,
};
pub use progress::{
    Argon2Preset, CancelToken, CompressOptions, CompressReport, CreateFormat, ExtractOptions,
    ExtractReport, NoopProgress, OverwritePolicy, ProgressEvent, ProgressSink, SmartExtractMode,
    VerifyReport, num_threads_default,
};
pub use vfs::{ArchiveSummary, CategoryStat, FileCategory, TreemapNode, VfsItem, VfsTree};
