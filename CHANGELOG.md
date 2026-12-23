# Changelog

All notable changes to MinPack are documented in this file.
Release workflows read bilingual notes for each tag directly from the matching `## [vX.Y.Z]` section below.

## [v0.4.2]

### Tiếng Việt
- **Sửa lỗi hiển thị trình cài đặt (`minpack-setup`) trên bộ vẽ CPU `iced_tiny_skia`**: Gỡ bỏ `Shadow` có `blur_radius` lớn trên thẻ tùy chỉnh và nút CTA gây vệt bóng đen đè lên danh sách checkbox và hào quang tràn xuống chân trang.
- **Tối ưu bố cục & thay đổi kích thước cửa sổ trình cài đặt**: Loại bỏ xung đột `scrollable(body)` với `Space::new().height(Length::Fill)`, tăng biên chiều cao an toàn khi mở rộng `Tùy chỉnh cài đặt`, và làm mới `AuroraBackdrop` cache ngay khi đổi kích thước cửa sổ.

### English
- **Fixed `minpack-setup` rendering glitches on `iced_tiny_skia` CPU renderer**: Removed large `blur_radius` `Shadow` styles on cards and CTA buttons that caused dark shadow artifacts over customization checkboxes and overflowing glow over the footer.
- **Installer layout & resize polish**: Removed conflicting outer `scrollable(body)` around `Length::Fill` layout spacers, increased expanded Customize height headroom, and cleared `AuroraBackdrop` cache on window resize and screen transitions.

## [v0.4.1]

### Tiếng Việt
- **Bảo mật & Toàn vẹn Lõi (`minpack-core`)**: Chặn Zip-Slip/ADS/ổ đĩa khi sửa kho nén; giới hạn bộ nhớ `/MediaBox` PDF chống OOM DoS; bảo toàn tệp đích hiện có khi giải nén sai mật khẩu (ZIP/7z/RAR); chống ghi đè qua symlink; hỗ trợ multi-stream `.gz`/`.bz2`, đọc tên tệp & `mtime` trong header Gzip; và **sửa `.mpk` v2 hoàn toàn trong RAM có zeroize** (`<= 256 MiB`, 0 byte plaintext ra `%TEMP%`, xoay salt + nonce mới).
- **Tính năng định dạng & Hủy tác vụ**: Hỗ trợ tạo mới `.tar` & `.tar.bz2`, nén ZIP Store (mức 0) & ánh xạ mức nén `ZipZstd`, phủ `CancelToken` đầy đủ, nạp font hệ thống cho xem trước SVG `<text>`, và định tuyến `.avif` an toàn sang Hex Viewer.
- **Trải nghiệm Giao diện Pro Workstation (`minpack-ui`)**: Thêm hộp thoại xác nhận xóa (`ConfirmDelete`), hộp thoại `About`, hộp thoại `Properties` (tính BLAKE3 & SHA-256 trên RAM), `Image Lightbox` (25%–400% + Fit + cuộn 2D), Menu chuột phải nội bộ cho tệp & thẻ Tab, bố cục **3 cột Miller thực thụ**, dropdown đủ **10 bảng mã**, zoom PDF trực quan 2D, chuyển tệp sang Explorer bằng Clipboard `CF_HDROP`, và lưu bền bỉ mọi tùy chọn Kính mờ / Dock / Inspector.
- **Kiến trúc & Trình cài đặt (`minpack-shared`, `minpack-setup`, `minpack-updater`)**: Tách crate siêu nhẹ `minpack-shared` hợp nhất đăng ký Windows Shell (Win11 Sparse Package vs HKCU fallback không trùng menu); thêm `--repair`, `--lang <vi|en>`, `--allow-downgrade`, chống hạ phiên bản âm thầm & nhận diện cài đặt ở `--target-dir` tùy chỉnh; gia cố chống rollback `highestSeenVersion` cho Auto-Update Ed25519 v2.

### English
- **Core Security & Integrity (`minpack-core`)**: Blocked Zip-Slip/ADS/drive prefixes during archive edits; bounded PDF `/MediaBox` rasterization against OOM DoS; preserved existing destination files on wrong-password extraction (ZIP/7z/RAR); blocked symlink overwrites; added multi-stream `.gz`/`.bz2` decoding, Gzip header filename/`mtime` restoration, and **zero-disk in-RAM zeroized `.mpk` v2 modify** (`<= 256 MiB`, zero temp plaintext, fresh salt + nonce).
- **Format & Cancellation Parity**: Added `.tar` & `.tar.bz2` creation, ZIP Store level 0 & `ZipZstd` level mapping, full `CancelToken` coverage, cached system font loading for SVG `<text>`, and safe `.avif` -> Hex Viewer routing.
- **Pro Workstation UI (`minpack-ui`)**: Added `ConfirmDelete`, `About`, `Properties` (on-demand RAM BLAKE3 & SHA-256), `Image Lightbox` (25%–400% + Fit + 2D pan), internal right-click context menu for entries & tabs, true **3-column Miller browser**, full **10-encoding** live dropdown, visual 2D PDF zoom, Windows Explorer `CF_HDROP` clipboard transfer, and persistent Glass / Dock / Inspector settings.
- **Architecture & Installer (`minpack-shared`, `minpack-setup`, `minpack-updater`)**: Extracted lightweight `minpack-shared` unifying Windows Shell registration (Win11 Sparse Package vs HKCU fallback); added `--repair`, `--lang <vi|en>`, `--allow-downgrade`, silent downgrade protection & custom `--target-dir` detection; hardened Ed25519 v2 Auto-Update with `highestSeenVersion` anti-rollback.

## [v0.4.0]

### Tiếng Việt
- Giao diện MinDesign v3.2 Pro Workstation không viền kính mờ xuyên thấu Windows 11 thật (DX12 DirectComposition + `WS_EX_NOREDIRECTIONBITMAP`) kèm tùy chọn lưu bền bỉ 5 chế độ hiển thị, Độ mờ nền và Độ đục Dock.
- Lớp bảo vệ cửa sổ không viền `WM_STYLECHANGING` ngăn hoàn toàn bóng nút `_ [] x` mặc định của Windows khi phóng to, khôi phục hay kéo Aero Snap.
- Gia cố toàn diện lõi `minpack-core`: chặn path traversal/symlink overwrite/PDF OOM DoS, sửa `.mpk` v2 in-RAM zeroized modify (0 byte plaintext ra `%TEMP%`), bổ sung nén `.tar` & `.tar.bz2`, và bảo vệ tệp đích khi giải nén sai mật khẩu (ZIP/7z/RAR).
- Hợp nhất đăng ký Windows Shell (Win11 Sparse Package + HKCU fallback không trùng menu) qua crate nội bộ `minpack-shared` và tăng cường bảo mật Ed25519 v2 Auto-Update.

### English
- MinDesign v3.2 Pro Workstation borderless UI with true Windows 11 see-through frosted glass (DX12 DirectComposition + `WS_EX_NOREDIRECTIONBITMAP`) and persistent glass, frost, dock, and inspector settings.
- Win32 `WM_STYLECHANGING` frameless guard preventing ghost native caption buttons across maximize, restore, minimize, and Aero Snap.
- Hardened `minpack-core`: blocked mutation path traversal, symlink overwrites, and PDF OOM DoS; added zero-disk in-RAM zeroized `.mpk` v2 modify, `.tar`/`.tar.bz2` creation, and wrong-password destination preservation (ZIP/7z/RAR).
- Unified Windows Shell integration (true Win11 Sparse Package vs HKCU fallback without duplicate menus) via `minpack-shared`, plus tightened Ed25519 v2 Auto-Update verification.
