# MinPack

Ứng dụng nén & giải nén hiện đại thay thế 7-Zip / WinRAR viết **100% thuần Rust**, giao diện **Native GPU DirectX 12 (`Iced 0.14`) — 0% WebView2**, hỗ trợ chuyển nóng **4 Theme Preset & 4 chế độ bố cục**, tự động sửa lỗi vỡ font tên tệp tiếng Việt & CJK, xem trước ảnh / mã nguồn / PDF / SVG / Markdown trực tiếp từ RAM không tạo tệp rác, và mã hóa két sắt **AES-256-GCM + Argon2id**.

## Điểm nổi bật

- **100% Native Rust `Iced 0.14` (DirectX 12 `wgpu`, không dùng WebView2/Node.js)**:
  - Khởi động tức thì, chỉ 1 tiến trình `MinPack.exe` (~20–30 MB RAM), không sinh `msedgewebview2.exe`.
  - **4 Theme Preset *Sequoia Tactile Craft* & 4 Bố cục chuyển nóng (`Ctrl+Shift+T`, `Alt+1..4`)**:
    1. **Sequoia** *(mặc định — Warm Terracotta `#CC6D44` + Bronze Slate `#6E7A8C` trên nền `#141312`)* — Cột Miller 3 tầng, vòng Sunburst tỷ trọng nén 2 lớp (`iced::widget::canvas`) và biểu đồ tải 16 luồng CPU Rust.
    2. **Slate** — Phông nền WGSL tĩnh siêu nhẹ (`iced::widget::shader`, 0% GPU nhàn rỗi) + lưới kiến trúc `64px`, Bản đồ dung lượng Space Treemap tương tác click-to-filter, sóng thông lượng MB/s trực tiếp và trình xem mã `iced_highlighter`.
    3. **Porcelain** *(Warm Porcelain Light `#F6F4F1` + Deep Terracotta `#B55830`)* — Giao diện sáng sứ ấm tối giản, thanh phân bổ thành phần kho nén chạy suốt đỉnh và Filmstrip xem nhanh.
    4. **Bronze** — Dual-Pane Commander hai khung song song, trục thao tác dọc, dải xác thực 32 khối AEAD 1 MiB và bảng lệnh nổi `Ctrl+K`.
  - **Song ngữ Tiếng Việt & English (`VI/EN`)** chuyển đổi trực tiếp không cần khởi động lại.
- **Lõi Rust đa nhân (`minpack-core`)**:
  - `.zip` (Deflate / Zstd đa luồng Rayon, WinZip AES-256, ghi đè header UTF-8 không nén lại `rewrite_zip_utf8`)
  - `.7z` (`sevenz-rust2` thuần Rust, LZMA2 đa luồng, AES-256 + mã hóa header `-mhe=on`)
  - `.rar` (`unrar-rs` thuần Rust, RAR4 & RAR5, giải mã header `-hp`, tự ghép `.part1.rar`/`.r00`)
  - `.tar.zst` / `.tar.gz` / `.tar.xz` / `.tar.bz2` / `.tar` (Zstd & XZ đa luồng)
  - `.iso` (`isomage` thuần Rust — ISO 9660, Joliet, Rock Ridge, UDF, trích xuất song song)
  - `.mpk` (**MinPack Vault** — Argon2id v1.3 + HKDF-SHA256 + AES-256-GCM phân khối 1 MiB + Zstd + BLAKE3 + giấu toàn bộ tên tệp + Keyfile 2FA + `zeroize`)
- **Tự sửa lỗi vỡ font tên tệp Tiếng Việt & CJK**:
  - Tự động phát hiện & khôi phục **CP1258 → UTF-8 NFC**, **macOS NFD → NFC**, **Double-Encoded UTF-8** (CP1252 `Tiáº¿ng Viá»‡t` & CP437 `Hß╗ìc tß║¡p`), **Shift-JIS**, **GB18030**, **EUC-KR**, **TCVN3**.
  - Cho phép chuyển bảng mã trực tiếp (Live Override) và lưu bản sao ZIP chuẩn UTF-8 vĩnh viễn.
- **Xem trước trực tiếp từ RAM (Zero-Disk-Write)**:
  - Bộ đệm RAM LRU 64 MiB — **0 tệp rác trên ổ đĩa**.
  - Xem ảnh (`PNG/JPEG/WebP/GIF/BMP/ICO/TIFF/TGA/QOI`) trực tiếp lên GPU Texture, **SVG** thuần Rust (`resvg`), **PDF** nhiều trang thuần Rust (`hayro`), mã nguồn tô màu cú pháp 60+ ngôn ngữ (`iced_highlighter` / `syntect`), **Markdown** gốc, và **Hex Viewer** kèm kiểm chứng BLAKE3.
- **Tự động Cập nhật an toàn (Auto-Update • Ed25519 + SHA-256 & BLAKE3)**:
  - Tự kiểm tra nền theo chu kỳ 6 giờ (hoặc thủ công qua `Ctrl+K` / `mpk update`), xác thực chữ ký **Ed25519 (`latest.json.sig`)** với khóa công khai nhúng trong binary + kiểm tra song song **SHA-256 & BLAKE3** + khóa tên miền GitHub chính chủ.
  - Tự nhận diện chế độ **Bản cài đặt 1 tệp thuần Rust (`MinPack_X.Y.Z_x64-setup.exe`, 0 UAC)** hoặc **Portable Swap** (tự sao lưu `.bak`, xử lý khóa DLL Explorer qua `.old` và tự rollback nếu lỗi).
  - Lưu bền vững cấu hình người dùng (Theme, Layout, VI/EN, `autoCheckUpdates`, bản bỏ qua) tại `%APPDATA%\MinPack\settings.json`.
- **Kiến trúc Workspace 7 crate & Tích hợp Windows 11**:
  - 7 crate độc lập: `minpack-shared` (cài đặt nguyên tử, swap tệp, registry Shell dùng chung), `minpack-core`, `minpack-updater`, `minpack-cli`, `minpack-shell-win`, `minpack-ui`, `minpack-setup`.
  - Hiệu ứng nền **Windows 11 Mica** (`window-vibrancy` ở `minpack-ui`, DWM bo góc trực tiếp ở `minpack-setup`), kéo-thả kho nén trực tiếp vào cửa sổ, CLI đa nhân `mpk.exe`, bộ cài đặt thuần Rust 1-file (`minpack-setup`), và Windows 11 Explorer Context Menu COM DLL (`minpack_shell_win.dll` thực thi `IExplorerCommand`).

## Lệnh phát triển & Đóng gói (100% Pure Rust)

```powershell
# Chạy toàn bộ kiểm thử Rust (Core + Encoding + PDF/SVG RAM Preview + Argon2id Vault + Auto-Update Ed25519)
cargo test --workspace

# Chạy ứng dụng Desktop Native Iced 0.14
cargo run --release -p minpack-ui

# Kiểm tra / cài đặt bản cập nhật từ dòng lệnh
.\target\release\mpk.exe update --check
.\target\release\mpk.exe update --yes

# Phát hành phiên bản mới lên GitHub Releases chỉ với 1 lệnh (build + 1-file setup + ký Ed25519 + upload)
powershell -ExecutionPolicy Bypass -File scripts\release-github.ps1 -Version "0.2.0"

# Chạy benchmark đa nhân
.\target\release\mpk.exe bench --size-mb 32

# Đăng ký Menu chuột phải Windows Explorer (HKCU hoặc Windows 11 Sparse Package)
.\target\release\mpk.exe shell install
# Hoặc cho menu tầng đầu Windows 11 (cần bật Developer Mode):
powershell -ExecutionPolicy Bypass -File scripts\register-win11-shell.ps1
```
