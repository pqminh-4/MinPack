# Changelog

All notable changes to MinPack are documented in this file.
Release workflows read bilingual notes for each tag directly from the matching `## [vX.Y.Z]` section below.

## [v0.3.0]

### Tiếng Việt
- **Giao diện Tactile Archive Studio — Sequoia Craft (`minpack-ui`, `minpack-setup`)**: Thiết kế mới với bảng màu Warm Terracotta (`#CC6D44` / `#B55830`) + Bronze Slate (`#6E7A8C`) trên nền `#141312` & Warm Porcelain Light (`#F6F4F1`), 4 chủ đề `Sequoia` / `Slate` / `Porcelain` / `Bronze`, phông WGSL tĩnh siêu nhẹ + lưới kiến trúc `64px` (0% GPU nhàn rỗi) và logo `MinLogo v2.0` giải mã đồng bộ ngay Frame 0.
- **Bảo mật & Toàn vẹn Lõi (`minpack-core`, `minpack-cli`, `minpack-shell-win`, `minpack-updater`)**: Chặn Zip-Slip/ADS/ổ đĩa khi sửa kho nén; giới hạn `/MediaBox` PDF chống OOM DoS; bảo toàn tệp đích khi giải nén sai mật khẩu (ZIP/7z/RAR); chặn ghi đè qua symlink; sửa `.mpk` v2 hoàn toàn trong RAM có `zeroize`; chuẩn hóa đường dẫn ngắn Windows 8.3 ở `mpk`; khóa kiểm thử COM `ACTIVE_OBJECTS` và gia cố Auto-Update Ed25519 v2.
- **Trình cài đặt thuần Rust 1-file (`minpack-setup`, `minpack-shared`)**: Tách sang `minpack-shared`, khắc phục hoàn toàn vệt nhòe bóng `iced_tiny_skia` & cắt khung cuộn khi mở rộng Customize, thêm cờ CLI `--repair`, `--allow-downgrade`, `--no-system-integration`, `--lang <vi|en>`, lớp bảo vệ `WM_STYLECHANGING` và bo góc Windows 11.

### English
- **Tactile Archive Studio — Sequoia Craft UI (`minpack-ui`, `minpack-setup`)**: New Warm Terracotta (`#CC6D44` / `#B55830`) + Bronze Slate (`#6E7A8C`) palette over `#141312` & Warm Porcelain Light (`#F6F4F1`), 4 streamlined themes (`Sequoia`, `Slate`, `Porcelain`, `Bronze`), static WGSL backdrop + `64px` architectural grid (0% idle GPU), and synchronous Frame-0 `MinLogo v2.0` rendering.
- **Core Security & Integrity (`minpack-core`, `minpack-cli`, `minpack-shell-win`, `minpack-updater`)**: Blocked Zip-Slip/ADS/drive prefixes on archive modification, bounded PDF `/MediaBox` rasterization, preserved destination files on wrong-password extraction (ZIP/7z/RAR), blocked symlink overwrites, added in-RAM zeroized `.mpk` v2 modification, canonicalized Windows 8.3 short paths in `mpk`, serialized COM `ACTIVE_OBJECTS` refcount tests, and hardened Ed25519 v2 Auto-Update.
- **1-File Pure-Rust Installer (`minpack-setup`, `minpack-shared`)**: Decoupled onto `minpack-shared`, fixed `iced_tiny_skia` shadow smear and scrollable clipping when expanding Customize, added `--repair`, `--allow-downgrade`, `--no-system-integration`, and `--lang <vi|en>` flags, plus Win11 rounded corners and `WM_STYLECHANGING` borderless guard.
