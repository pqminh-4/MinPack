# Changelog

All notable changes to MinPack are documented in this file.
Release workflows read bilingual notes for each tag directly from the matching `## [vX.Y.Z]` section below.

## [v0.5.0]

### Tiếng Việt
- **Giao diện mới *Tactile Archive Studio — Sequoia Tactile Craft* (`minpack-ui`, `minpack-setup`)**:
  - Bảng màu 2 tông riêng của MinPack: **Warm Terracotta (`#CC6D44` / `#B55830`) + Bronze Slate (`#6E7A8C`)** trên nền Dark Charcoal/Bronze (`#141312`) và **Warm Porcelain Light (`#F6F4F1`)**, đạt chuẩn tương phản WCAG AA/AAA tự động trên cả 4 chủ đề `Sequoia`, `Slate`, `Porcelain`, `Bronze` (tương thích đọc ngược khóa cài đặt cũ).
  - Phông nền WGSL tĩnh siêu nhẹ kèm lưới kiến trúc `64px` — tắt hoàn toàn vòng tick nhàn rỗi (0% GPU lãng phí khi đứng yên), thẻ kính mờ viền `1px`, nút chính Satin Terracotta và logo thống nhất `MinLogo v2.0` giải mã đồng bộ ngay Frame 0.
  - Gỡ bỏ hoàn toàn phụ thuộc đồ họa trung gian cũ (100% Pure Rust `Iced 0.14` + `wgpu` DX12 gốc).
- **Gia cố Windows 11 & Trình cài đặt 1-file (`minpack-ui`, `minpack-setup`, `minpack-shared`)**:
  - Port lớp bảo vệ Win32 `WM_STYLECHANGING` borderless maximize guard + `DWMWA_USE_IMMERSIVE_DARK_MODE` và chuyển toàn bộ sang `window::latest()`.
  - Đồng bộ `minpack-setup` sang `minpack-shared`, sửa triệt để vệt nhòe bóng `iced_tiny_skia`, cắt khung cuộn khi mở rộng Customize, lỗi kẹt thanh tiến trình ở 72% và lỗi treo `MessageBoxW` khi chạy CLI trong pipe/CI; bổ sung cờ `--repair`, `--allow-downgrade`, `--no-system-integration`, `--lang <vi|en>` cùng bộ test ràng buộc bố cục cửa sổ.
- **Bảo mật Lõi & CI/Release tự động (`minpack-core`, `minpack-cli`, `minpack-shell-win`, `minpack-updater`)**:
  - Giữ toàn bộ bản vá bảo mật P0–P3 (Zip-Slip/ADS/symlink guard, giới hạn `/MediaBox` PDF, sửa `.mpk` v2 trong RAM có `zeroize`, chuẩn hóa đường dẫn ngắn Windows 8.3 ở `mpk`, khóa kiểm thử COM `ACTIVE_OBJECTS`, Auto-Update Ed25519 v2).
  - Bổ sung quy trình phát hành tự động GitHub Actions Ed25519 OTA kiểm tra fail-fast khóa ký không BOM.

### English
- **Redesigned *Tactile Archive Studio — Sequoia Tactile Craft* UI (`minpack-ui`, `minpack-setup`)**:
  - Crafted MinPack 2-tone palette: **Warm Terracotta (`#CC6D44` / `#B55830`) + Bronze Slate (`#6E7A8C`)** over Dark Charcoal/Bronze (`#141312`) and **Warm Porcelain Light (`#F6F4F1`)**, with automated WCAG AA/AAA contrast tests across all 4 themes (`Sequoia`, `Slate`, `Porcelain`, `Bronze`) and backward-compatible legacy theme loading.
  - Static lightweight WGSL backdrop with `64px` architectural hairline grid (0% idle GPU draw ticks), crisp `1px`-rimmed frosted surfaces, Satin Terracotta CTAs, and synchronous Frame-0 `MinLogo v2.0` rendering.
  - Zero external UI shim dependencies — 100% stock Pure Rust `Iced 0.14` + DirectX 12 `wgpu`.
- **Windows 11 Chrome & 1-File Installer Hardening (`minpack-ui`, `minpack-setup`, `minpack-shared`)**:
  - Ported native Win32 `WM_STYLECHANGING` borderless maximize guard + `DWMWA_USE_IMMERSIVE_DARK_MODE` and switched window targeting to `window::latest()`.
  - Decoupled `minpack-setup` onto `minpack-shared`, eliminated `iced_tiny_skia` shadow blur smears, fixed Customize expand clipping, fixed 72% extraction progress clamp, prevented `MessageBoxW` hangs on piped CLI invocations, and added `--repair`, `--allow-downgrade`, `--no-system-integration`, `--lang <vi|en>` plus automated window layout tests.
- **Core Security & Automated OTA Releases (`minpack-core`, `minpack-cli`, `minpack-shell-win`, `minpack-updater`)**:
  - Preserves all P0–P3 security hardening (Zip-Slip/ADS/symlink guards, bounded PDF `/MediaBox`, in-RAM zeroized `.mpk` v2 editing, Windows 8.3 short-path canonicalization in `mpk`, serialized COM `ACTIVE_OBJECTS` tests, and Ed25519 v2 Auto-Update).
  - Automated GitHub Actions release pipeline with fail-fast BOM-free Ed25519 key validation and dual SHA-256 + BLAKE3 manifest signing.

## [v0.4.2]

### Tiếng Việt
- Khắc phục lỗi nhòe bóng `iced_tiny_skia` và cắt khung cuộn khi mở rộng Customize trong `minpack-setup`.

### English
- Fixed `iced_tiny_skia` shadow blur artifacts and Customize scrollable clipping in `minpack-setup`.

## [v0.4.1]

### Tiếng Việt
- Gia cố bảo mật P0–P3 (`minpack-core`, `minpack-cli`, `minpack-shell-win`, `minpack-updater`) và tách crate dùng chung `minpack-shared`.

### English
- P0–P3 security hardening across core, CLI, shell extension, and updater, plus extraction of `minpack-shared`.

## [v0.4.0]

### Tiếng Việt
- Nâng cấp lõi xử lý đa nhân, lớp bảo vệ `WM_STYLECHANGING` và quy trình ký phát hành Ed25519 v2 trên GitHub Actions.

### English
- Core engine upgrades, Win32 `WM_STYLECHANGING` guard, and GitHub Actions Ed25519 v2 release pipeline.

## [v0.3.0]

### Tiếng Việt
- Gia cố bảo mật lõi, `.mpk` v2 Vault, xem trước trực tiếp từ RAM và Windows 11 Explorer Context Menu COM DLL.

### English
- Core security hardening, `.mpk` v2 Vault, zero-disk RAM previews, and Windows 11 Explorer Context Menu COM DLL.
