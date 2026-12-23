# MinPack v0.4.1

Ứng dụng nén & giải nén hiện đại thay thế 7-Zip / WinRAR viết **100% thuần Rust**, giao diện **MinDesign v3.2 Pro Workstation** chạy **Native GPU DirectX 12 (`Iced 0.14`) — 0% WebView2**, hỗ trợ **5 chế độ Kính mờ VisionOS (`ThemeMode`) & 4 bố cục chuyển nóng**, tự động sửa lỗi vỡ font tên tệp tiếng Việt & CJK, xem trước ảnh / mã nguồn / PDF / SVG / Markdown trực tiếp từ RAM không tạo tệp rác, và mã hóa két sắt **AES-256-GCM + Argon2id**.

## Điểm nổi bật

- **100% Native Rust `Iced 0.14` (DirectX 12 `wgpu` + `MinDesign v3.2 Pro Workstation`, không dùng WebView2/Node.js)**:
  - Khởi động tức thì, chỉ 1 tiến trình `MinPack.exe` (~20–30 MB RAM), không sinh `msedgewebview2.exe`.
  - **5 chế độ hiển thị VisionOS (`ThemeMode`)**: `Vision` (Acrylic xuyên thấu tối), `Mist` (Acrylic sáng), `Obsidian`, `Pearl`, `Lite` — kèm tùy chỉnh `Win11 Acrylic` / `ClearGlass 0-Blur`, thanh trượt độ mờ nền & độ mờ Dock/Inspector lưu bền bỉ trong `settings.json`.
  - **4 Bố cục chuyển nóng (`Alt+1..4`) & 4 bảng màu (`Ctrl+Shift+T`)**:
    1. **Cột Miller (`MillerColumns`)** — Duyệt 3 cột trượt (`Gốc/Cha` → `Thư mục hiện tại` → `Thư mục con / Xem nhanh`) kèm bộ lọc thông minh.
    2. **Treemap (`TreemapList`)** — Bản đồ dung lượng Squarified Space Treemap tương tác click-to-filter, sóng thông lượng MB/s thực tế và WGSL Shader.
    3. **Sáng tối giản (`SwissEditorial`)** — KPI tỷ trọng nén, thanh phân bổ thành phần tương tác, dải ảnh Filmstrip RAM và bảng tệp ảo hóa hỗ trợ 500.000+ mục.
    4. **Hai khung (`DualPane`)** — Dual-Pane Commander (Kho nén ↔ Thư mục máy tính / Kho nén thứ hai), so sánh chênh lệch trực tiếp, truyền 2 chiều `L → R` / `R → L` và dải xác thực 32 khối AEAD 1 MiB.
  - **Song ngữ Tiếng Việt & English (`VI/EN`)** chuyển đổi tức thì không cần khởi động lại.
- **Lõi Rust đa nhân (`minpack-core`)**:
  - `.zip` (Store mức 0 / Deflate / Zstd đa luồng Rayon, WinZip AES-256, sửa trực tiếp không nén lại `modify_zip_lossless` & ghi lại header UTF-8 `rewrite_zip_utf8`)
  - `.7z` (`sevenz-rust2` thuần Rust, LZMA2 đa luồng, AES-256 + mã hóa header `-mhe=on`, hỗ trợ nén Solid hoặc Non-Solid)
  - `.rar` (`unrar-rs` thuần Rust, đọc & giải nén RAR4 & RAR5, giải mã header `-hp`, tự ghép `.part1.rar`/`.r00`)
  - `.tar` / `.tar.zst` / `.tar.gz` / `.tar.xz` / `.tar.bz2` (tạo mới & giải nén đầy đủ, Zstd & XZ đa luồng, kiểm tra checksum trailer toàn luồng)
  - Tệp nén đơn lẻ `.gz` / `.zst` / `.xz` / `.bz2` (đọc tên gốc & `mtime` từ header Gzip, hỗ trợ multi-stream `.gz`/`.bz2`)
  - `.iso` / `.udf` (`isomage` thuần Rust — ISO 9660, Joliet, Rock Ridge, UDF, trích xuất song song)
  - `.mpk` (**MinPack Vault v2** — Argon2id v1.3 + HKDF-SHA256 + AES-256-GCM phân khối 1 MiB + Zstd + BLAKE3 + giấu toàn bộ tên tệp + Keyfile 2FA + `zeroize`; chỉnh sửa trực tiếp **100% trong RAM zeroized** tối đa 256 MiB, **0 byte plaintext ra `%TEMP%`**)
  - Phòng vệ toàn diện: chống **Zip-Slip / symlink overwrite / ADS / thiết bị dự trữ Windows**, chống **Zip-Bomb** đa tầng, và bảo vệ tệp đích nguyên vẹn khi nhập sai mật khẩu (ZIP/7z/RAR).
- **Tự sửa lỗi vỡ font tên tệp Tiếng Việt & CJK**:
  - Tự động phát hiện & khôi phục **CP1258 → UTF-8 NFC**, **macOS NFD → NFC**, **Double-Encoded UTF-8** (CP1252 `Tiáº¿ng Viá»‡t` & CP437 `Hß╗ìc tß║¡p`), **Shift-JIS**, **GB18030**, **EUC-KR**, **Windows-1252**, **CP850**, **TCVN3**.
  - Cho phép chuyển tất cả 10 bảng mã trực tiếp trong RAM (Live Override) và lưu vĩnh viễn thành ZIP chuẩn UTF-8.
- **Xem trước trực tiếp từ RAM (Zero-Disk-Write)**:
  - Bộ đệm RAM LRU 64 MiB — **0 tệp rác trên ổ đĩa**.
  - Xem ảnh (`PNG/JPEG/WebP/GIF/BMP/ICO/TIFF/TGA/QOI/PNM`) trực tiếp lên GPU Texture kèm Lightbox phóng to/thu nhỏ, **SVG** thuần Rust (`resvg` kèm nạp font hệ thống), **PDF** nhiều trang thuần Rust (`hayro` có giới hạn chống OOM), tô màu cú pháp mã nguồn (`iced_highlighter` / `syntect` ~30+ ngôn ngữ lập trình & cấu hình), **Markdown** gốc, và **Hex Viewer** kèm kiểm chứng BLAKE3.
- **Tự động Cập nhật an toàn (Auto-Update • Ed25519 v2 + SHA-256 & BLAKE3)**:
  - Xác thực chữ ký **Ed25519 v2 (`latest.json.sig`)** tách miền với khóa công khai nhúng, đối chiếu `keyId`, giới hạn thời hạn manifest (`<= 366` ngày), chống hạ phiên bản (`highestSeenVersion`) và kiểm tra song song **SHA-256 & BLAKE3**.
  - Tự nhận diện chế độ **Bản cài đặt 1 tệp thuần Rust (`MinPack_X.Y.Z_x64-setup.exe`, 0 UAC)** hoặc **Portable Swap** (sao lưu an toàn bằng hậu tố riêng `.minpack-upd-*.old`, tự rollback khi lỗi, dọn dẹp an toàn không đụng tệp người dùng).
  - Lưu bền vững cấu hình (khóa liên tiến trình `.json.lock`) tại `%APPDATA%\MinPack\settings.json`.
- **Tích hợp Windows 11 hợp nhất (`minpack-shared` + `minpack-shell-win`)**:
  - Một cơ chế đăng ký Shell duy nhất cho cả `minpack-setup` và `mpk shell install`: ưu tiên Windows 11 Sparse Package (`minpack_shell_win.dll` — `IExplorerCommand` tầng đầu), tự động dọn menu HKCU cổ điển để không trùng lặp; tự hạ về menu HKCU phân tầng sạch (gọi `MinPack.exe --action ...`, không nháy cửa sổ console) trên Windows 10 hoặc khi tắt Developer Mode.

## Cấu trúc Workspace (7 crates)

- `crates/minpack-shared` — Cấu hình `AppSettings`, hằng số phần mở rộng, swap/rollback nguyên tử và đăng ký Windows Shell hợp nhất (không phụ thuộc `minpack-core`).
- `crates/minpack-core` — Lõi nén/giải nén đa nhân, VFS, sửa vỡ font Tiếng Việt/CJK, mật mã `.mpk` v2 và xem trước RAM.
- `crates/minpack-updater` — Tự động cập nhật Ed25519 v2, tải xác thực SHA-256 + BLAKE3 và hoán đổi Portable an toàn.
- `crates/minpack-cli` — Công cụ dòng lệnh đa nhân `mpk.exe`.
- `crates/minpack-shell-win` — COM DLL `minpack_shell_win.dll` (`IExplorerCommand`) cho menu tầng đầu Windows 11.
- `crates/minpack-ui` — Ứng dụng Desktop Native `MinPack.exe` (`Iced 0.14` + `MinDesign v3.2`).
- `crates/minpack-setup` — Bộ cài đặt & gỡ cài đặt 1 tệp thuần Rust (`minpack-setup.exe`, 0 UAC, nhúng payload nén Zstd).

## Lệnh phát triển & Đóng gói (100% Pure Rust)

```powershell
# Kiểm tra định dạng, lint nghiêm ngặt và chạy toàn bộ test suite (7 crates)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Chạy ứng dụng Desktop Native Iced 0.14
cargo run --release -p minpack-ui

# Build bộ cài 1 tệp minpack-setup.exe có nhúng payload Zstd hoàn chỉnh
cargo build --release --locked -p minpack-ui -p minpack-cli -p minpack-shell-win
powershell -ExecutionPolicy Bypass -File scripts\release-github.ps1 -Version "0.4.0" -AllowDirty -SkipTests
# (Hoặc đặt $env:MINPACK_SETUP_PAYLOAD_DIR tới thư mục chứa MinPack.exe, mpk.exe, minpack_shell_win.dll, AppxManifest.xml, icons/, register-win11-shell.ps1 rồi chạy `cargo build --release --locked -p minpack-setup`)

# Chạy thử silent setup hoàn toàn cô lập (không chạm Registry/Shortcut máy thật)
.\target\release\minpack-setup.exe --silent --no-system-integration --target-dir "$env:TEMP\minpack-smoke"

# Kiểm tra / cài đặt bản cập nhật từ dòng lệnh
.\target\release\mpk.exe update --check
.\target\release\mpk.exe update --yes

# Chuẩn bị phát hành & đẩy tag kích hoạt GitHub Actions (.github/workflows/release.yml)
powershell -ExecutionPolicy Bypass -File scripts\release-github.ps1 -Version "0.4.0" -TriggerTag

# Chạy benchmark đa nhân
.\target\release\mpk.exe bench --size-mb 32

# Đăng ký Menu chuột phải Windows Explorer (HKCU hoặc Windows 11 Sparse Package)
.\target\release\mpk.exe shell install --file-assoc --windows11
# Hoặc chạy script đăng ký thủ công:
powershell -ExecutionPolicy Bypass -File scripts\register-win11-shell.ps1
```
