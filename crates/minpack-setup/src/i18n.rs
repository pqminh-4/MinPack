//! Complete Bilingual VI / EN Copy for MinPack Setup & Maintenance UI.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Vi,
    En,
}

impl Lang {
    pub fn detect() -> Self {
        if crate::engine::detect_system_is_vietnamese() {
            Self::Vi
        } else {
            Self::En
        }
    }

    pub fn window_title(self) -> &'static str {
        match self {
            Self::Vi => "MinPack Setup",
            Self::En => "MinPack Setup",
        }
    }

    pub fn hero_subtitle(self) -> &'static str {
        match self {
            Self::Vi => "Trình nén & giải nén thuần Rust đa nhân",
            Self::En => "Multi-core pure-Rust archive manager",
        }
    }

    pub fn pill_no_uac(self) -> &'static str {
        match self {
            Self::Vi => "Không cần UAC",
            Self::En => "No UAC Required",
        }
    }

    pub fn customize_label(self, expanded: bool) -> &'static str {
        match (self, expanded) {
            (Self::Vi, true) => "Tùy chỉnh cài đặt  ▴",
            (Self::Vi, false) => "Tùy chỉnh cài đặt  ▾",
            (Self::En, true) => "Customize installation  ▴",
            (Self::En, false) => "Customize installation  ▾",
        }
    }

    pub fn browse_btn(self) -> &'static str {
        match self {
            Self::Vi => "Chọn...",
            Self::En => "Browse...",
        }
    }

    pub fn space_info(self, req: &str, free: Option<&str>) -> String {
        match (self, free) {
            (Self::Vi, Some(f)) => format!("Cần {req} • Còn trống {f}"),
            (Self::Vi, None) => format!("Cần khoảng {req} dung lượng trống"),
            (Self::En, Some(f)) => format!("Requires {req} • {f} available"),
            (Self::En, None) => format!("Requires approx. {req} free space"),
        }
    }

    pub fn opt_start_menu(self) -> &'static str {
        match self {
            Self::Vi => "Phím tắt Start Menu",
            Self::En => "Start Menu shortcut",
        }
    }

    pub fn opt_desktop(self) -> &'static str {
        match self {
            Self::Vi => "Phím tắt Desktop",
            Self::En => "Desktop shortcut",
        }
    }

    pub fn opt_path(self) -> &'static str {
        match self {
            Self::Vi => "Thêm CLI 'mpk' vào PATH",
            Self::En => "Add 'mpk' CLI to PATH",
        }
    }

    pub fn opt_context_menu(self) -> &'static str {
        match self {
            Self::Vi => "Menu chuột phải Explorer",
            Self::En => "Explorer Context Menu",
        }
    }

    pub fn opt_file_assoc(self) -> &'static str {
        match self {
            Self::Vi => "Gán định dạng kho nén (.mpk, Open With .zip/.7z/.rar)",
            Self::En => "Register archive associations (.mpk, Open With .zip/.7z/.rar)",
        }
    }

    pub fn downgrade_now(self, to_ver: &str) -> String {
        match self {
            Self::Vi => format!("Hạ phiên bản về v{to_ver}"),
            Self::En => format!("Downgrade to v{to_ver}"),
        }
    }

    pub fn downgrade_banner(self, from: &str, to: &str) -> String {
        match self {
            Self::Vi => format!("Cảnh báo: Máy đang cài bản mới hơn v{from} → Hạ về v{to}"),
            Self::En => {
                format!("Warning: Newer version v{from} is installed → Downgrading to v{to}")
            }
        }
    }

    pub fn insufficient_space_err(self, req: &str, free: &str) -> String {
        match self {
            Self::Vi => format!("Không đủ dung lượng ổ đĩa (cần {req}, chỉ còn trống {free})."),
            Self::En => format!("Insufficient disk space (requires {req}, only {free} available)."),
        }
    }

    pub fn install_now(self) -> &'static str {
        match self {
            Self::Vi => "Cài đặt ngay",
            Self::En => "Install Now",
        }
    }

    pub fn upgrade_now(self, to_ver: &str) -> String {
        match self {
            Self::Vi => format!("Nâng cấp lên v{to_ver}"),
            Self::En => format!("Upgrade to v{to_ver}"),
        }
    }

    pub fn repair_now(self, ver: &str) -> String {
        match self {
            Self::Vi => format!("Sửa chữa / Cài lại v{ver}"),
            Self::En => format!("Repair / Reinstall v{ver}"),
        }
    }

    pub fn upgrade_banner(self, from: &str, to: &str) -> String {
        match self {
            Self::Vi => {
                format!("Phát hiện MinPack v{from} → Nâng cấp giữ nguyên cấu hình lên v{to}")
            }
            Self::En => format!("Detected MinPack v{from} → In-place upgrade to v{to}"),
        }
    }

    pub fn installed_banner(self, ver: &str) -> String {
        match self {
            Self::Vi => format!("MinPack v{ver} hiện đã được cài đặt trên máy này"),
            Self::En => format!("MinPack v{ver} is already installed on this PC"),
        }
    }

    pub fn license_note(self) -> &'static str {
        match self {
            Self::Vi => "Bằng việc cài đặt, bạn đồng ý với giấy phép MIT / Apache-2.0",
            Self::En => "By installing, you agree to the MIT / Apache-2.0 open-source license",
        }
    }

    pub fn uninstall_link(self) -> &'static str {
        match self {
            Self::Vi => "Gỡ cài đặt",
            Self::En => "Uninstall",
        }
    }

    pub fn installing_title(self, ver: &str) -> String {
        match self {
            Self::Vi => format!("Đang cài đặt MinPack v{ver}..."),
            Self::En => format!("Installing MinPack v{ver}..."),
        }
    }

    pub fn uninstalling_title(self) -> &'static str {
        match self {
            Self::Vi => "Đang gỡ cài đặt MinPack...",
            Self::En => "Uninstalling MinPack...",
        }
    }

    pub fn extracting_file(self, fname: &str, size: Option<&str>) -> String {
        match (self, size) {
            (Self::Vi, Some(s)) => format!("Đang giải nén: {fname} ({s})"),
            (Self::Vi, None) => format!("Đang xử lý: {fname}"),
            (Self::En, Some(s)) => format!("Extracting: {fname} ({s})"),
            (Self::En, None) => format!("Processing: {fname}"),
        }
    }

    pub fn install_step_labels(self, zstd_size: &str) -> [String; 4] {
        match self {
            Self::Vi => [
                format!("Giải nén gói cài đặt Zstd ({zstd_size})"),
                "Cài đặt tệp hệ thống & chống khóa tiến trình".to_string(),
                "Tạo phím tắt & cấu hình biến PATH".to_string(),
                "Đăng ký Menu chuột phải Windows Explorer".to_string(),
            ],
            Self::En => [
                format!("Extract Zstd package ({zstd_size})"),
                "Install binaries with lock-safe swap".to_string(),
                "Create shortcuts & configure User PATH".to_string(),
                "Register Windows Explorer Context Menu".to_string(),
            ],
        }
    }

    pub fn uninstall_step_labels(self) -> [String; 3] {
        match self {
            Self::Vi => [
                "Gỡ Registry, Menu chuột phải & biến PATH".to_string(),
                "Xóa phím tắt Start Menu & Desktop".to_string(),
                "Gỡ sạch tệp ứng dụng MinPack".to_string(),
            ],
            Self::En => [
                "Remove Registry, Context Menu & PATH".to_string(),
                "Remove Start Menu & Desktop shortcuts".to_string(),
                "Clean up MinPack application binaries".to_string(),
            ],
        }
    }

    pub fn step_done(self) -> &'static str {
        match self {
            Self::Vi => "Hoàn tất",
            Self::En => "Done",
        }
    }

    pub fn running_footer(self) -> &'static str {
        match self {
            Self::Vi => "Không cần quyền quản trị (Per-User) • Tự động kiểm toàn vẹn",
            Self::En => "No administrator privileges (Per-User) • Integrity verified",
        }
    }

    pub fn done_install_title(self) -> &'static str {
        match self {
            Self::Vi => "Cài đặt thành công!",
            Self::En => "Installation Complete!",
        }
    }

    pub fn done_install_sub(self, ver: &str, dir: &str) -> String {
        match self {
            Self::Vi => format!("MinPack v{ver} đã sẵn sàng tại {dir}"),
            Self::En => format!("MinPack v{ver} is ready at {dir}"),
        }
    }

    pub fn done_uninstall_title(self) -> &'static str {
        match self {
            Self::Vi => "Đã gỡ cài đặt MinPack",
            Self::En => "MinPack Uninstalled",
        }
    }

    pub fn done_uninstall_sub(self) -> &'static str {
        match self {
            Self::Vi => "Toàn bộ tệp ứng dụng, phím tắt và khóa Registry đã được dọn sạch.",
            Self::En => {
                "All application files, shortcuts, and Registry entries have been cleaned up."
            }
        }
    }

    pub fn pill_shortcuts(self) -> &'static str {
        match self {
            Self::Vi => "✓ Phím tắt Start & Desktop",
            Self::En => "✓ Start Menu & Desktop",
        }
    }

    pub fn pill_start_only(self) -> &'static str {
        match self {
            Self::Vi => "✓ Phím tắt Start Menu",
            Self::En => "✓ Start Menu Shortcut",
        }
    }

    pub fn pill_desktop_only(self) -> &'static str {
        match self {
            Self::Vi => "✓ Phím tắt Desktop",
            Self::En => "✓ Desktop Shortcut",
        }
    }

    pub fn pill_path(self) -> &'static str {
        match self {
            Self::Vi => "✓ CLI mpk trong PATH",
            Self::En => "✓ mpk CLI in PATH",
        }
    }

    pub fn pill_explorer(self) -> &'static str {
        match self {
            Self::Vi => "✓ Menu chuột phải Explorer",
            Self::En => "✓ Explorer Context Menu",
        }
    }

    pub fn pill_file_assoc(self) -> &'static str {
        match self {
            Self::Vi => "✓ Định dạng tệp (.mpk/.zip)",
            Self::En => "✓ File Associations",
        }
    }

    pub fn launch_now_check(self) -> &'static str {
        match self {
            Self::Vi => "Khởi chạy MinPack ngay sau khi đóng",
            Self::En => "Launch MinPack immediately after closing",
        }
    }

    pub fn open_folder_btn(self) -> &'static str {
        match self {
            Self::Vi => "Mở thư mục",
            Self::En => "Open Folder",
        }
    }

    pub fn finish_btn(self) -> &'static str {
        match self {
            Self::Vi => "Hoàn tất",
            Self::En => "Finish",
        }
    }

    pub fn close_btn(self) -> &'static str {
        match self {
            Self::Vi => "Đóng",
            Self::En => "Close",
        }
    }

    pub fn manage_title(self) -> &'static str {
        match self {
            Self::Vi => "Quản lý & Gỡ cài đặt MinPack",
            Self::En => "Manage & Uninstall MinPack",
        }
    }

    pub fn manage_sub(self, ver: &str, dir: &str) -> String {
        match self {
            Self::Vi => format!("Đang cài phiên bản v{ver} • {dir}"),
            Self::En => format!("Installed v{ver} • {dir}"),
        }
    }

    pub fn uninstall_bullet_1(self) -> &'static str {
        match self {
            Self::Vi => "Gỡ tệp ứng dụng (MinPack.exe, mpk.exe, Shell DLL)",
            Self::En => "Remove application files (MinPack.exe, mpk.exe, Shell DLL)",
        }
    }

    pub fn uninstall_bullet_2(self) -> &'static str {
        match self {
            Self::Vi => "Xóa phím tắt Start Menu, Desktop & biến PATH",
            Self::En => "Delete Start Menu, Desktop shortcuts & User PATH entry",
        }
    }

    pub fn uninstall_bullet_3(self) -> &'static str {
        match self {
            Self::Vi => "Gỡ các mục Menu chuột phải Windows Explorer",
            Self::En => "Unregister Windows Explorer Context Menu entries",
        }
    }

    pub fn remove_data_check(self) -> &'static str {
        match self {
            Self::Vi => "Xóa luôn cài đặt cá nhân & cấu hình (%APPDATA%\\MinPack)",
            Self::En => "Also delete personal settings & config (%APPDATA%\\MinPack)",
        }
    }

    pub fn remove_data_hint(self) -> &'static str {
        match self {
            Self::Vi => "Bỏ chọn để giữ lại giao diện và lịch sử khi cài lại sau.",
            Self::En => "Leave unchecked to keep your theme and history if you reinstall later.",
        }
    }

    pub fn repair_btn(self) -> &'static str {
        match self {
            Self::Vi => "Sửa chữa / Cài lại",
            Self::En => "Repair / Reinstall",
        }
    }

    pub fn uninstall_btn(self) -> &'static str {
        match self {
            Self::Vi => "Gỡ cài đặt",
            Self::En => "Uninstall",
        }
    }

    pub fn error_title(self) -> &'static str {
        match self {
            Self::Vi => "Không thể hoàn tất thao tác",
            Self::En => "Operation Could Not Complete",
        }
    }

    pub fn retry_btn(self) -> &'static str {
        match self {
            Self::Vi => "Thử lại",
            Self::En => "Try Again",
        }
    }
}
