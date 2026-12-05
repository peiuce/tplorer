use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Debug, Clone, Copy)]
pub struct ColorRgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ColorRgba {
    pub const fn from_hex(hex: u32, a: f32) -> Self {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Self { r, g, b, a }
    }

    pub const fn to_d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub mode: ThemeMode,
    pub bg_window: ColorRgba,
    pub bg_surface: ColorRgba,
    pub bg_toolbar: ColorRgba,
    pub bg_tab_inactive: ColorRgba,
    pub bg_tab_active: ColorRgba,
    pub bg_row_alt: ColorRgba,
    pub bg_hover: ColorRgba,
    pub bg_selected: ColorRgba,
    pub bg_selected_inactive: ColorRgba,
    pub bg_input: ColorRgba,
    pub border: ColorRgba,
    pub border_active: ColorRgba,
    pub accent: ColorRgba,
    pub text_primary: ColorRgba,
    pub text_secondary: ColorRgba,
    pub text_muted: ColorRgba,
    pub text_folder: ColorRgba,
    pub text_hidden: ColorRgba,
    pub danger: ColorRgba,
    pub success: ColorRgba,
    pub scrollbar_track: ColorRgba,
    pub scrollbar_thumb: ColorRgba,
}

impl Theme {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    pub fn dark() -> Self {
        Self {
            mode: ThemeMode::Dark,
            bg_window: ColorRgba::from_hex(0x18181B, 1.0),
            bg_surface: ColorRgba::from_hex(0x1E1E22, 1.0),
            bg_toolbar: ColorRgba::from_hex(0x232329, 1.0),
            bg_tab_inactive: ColorRgba::from_hex(0x18181B, 1.0),
            bg_tab_active: ColorRgba::from_hex(0x27272E, 1.0),
            bg_row_alt: ColorRgba::from_hex(0x212126, 1.0),
            bg_hover: ColorRgba::from_hex(0x2C2C35, 1.0),
            bg_selected: ColorRgba::from_hex(0x1D4ED8, 0.45),
            bg_selected_inactive: ColorRgba::from_hex(0x3F3F46, 0.55),
            bg_input: ColorRgba::from_hex(0x141417, 1.0),
            border: ColorRgba::from_hex(0x2E2E36, 1.0),
            border_active: ColorRgba::from_hex(0x3B82F6, 1.0),
            accent: ColorRgba::from_hex(0x60A5FA, 1.0),
            text_primary: ColorRgba::from_hex(0xF4F4F5, 1.0),
            text_secondary: ColorRgba::from_hex(0xA1A1AA, 1.0),
            text_muted: ColorRgba::from_hex(0x71717A, 1.0),
            text_folder: ColorRgba::from_hex(0xFBBF24, 1.0),
            text_hidden: ColorRgba::from_hex(0x888894, 0.72),
            danger: ColorRgba::from_hex(0xEF4444, 1.0),
            success: ColorRgba::from_hex(0x22C55E, 1.0),
            scrollbar_track: ColorRgba::from_hex(0x18181B, 0.6),
            scrollbar_thumb: ColorRgba::from_hex(0x52525B, 0.85),
        }
    }

    pub fn light() -> Self {
        Self {
            mode: ThemeMode::Light,
            bg_window: ColorRgba::from_hex(0xF3F4F6, 1.0),
            bg_surface: ColorRgba::from_hex(0xFFFFFF, 1.0),
            bg_toolbar: ColorRgba::from_hex(0xF9FAFB, 1.0),
            bg_tab_inactive: ColorRgba::from_hex(0xE5E7EB, 1.0),
            bg_tab_active: ColorRgba::from_hex(0xFFFFFF, 1.0),
            bg_row_alt: ColorRgba::from_hex(0xF9FAFB, 1.0),
            bg_hover: ColorRgba::from_hex(0xEFF6FF, 1.0),
            bg_selected: ColorRgba::from_hex(0x2563EB, 0.22),
            bg_selected_inactive: ColorRgba::from_hex(0xD1D5DB, 0.55),
            bg_input: ColorRgba::from_hex(0xFFFFFF, 1.0),
            border: ColorRgba::from_hex(0xE5E7EB, 1.0),
            border_active: ColorRgba::from_hex(0x2563EB, 1.0),
            accent: ColorRgba::from_hex(0x2563EB, 1.0),
            text_primary: ColorRgba::from_hex(0x111827, 1.0),
            text_secondary: ColorRgba::from_hex(0x4B5563, 1.0),
            text_muted: ColorRgba::from_hex(0x9CA3AF, 1.0),
            text_folder: ColorRgba::from_hex(0xD97706, 1.0),
            text_hidden: ColorRgba::from_hex(0x6B7280, 0.68),
            danger: ColorRgba::from_hex(0xDC2626, 1.0),
            success: ColorRgba::from_hex(0x16A34A, 1.0),
            scrollbar_track: ColorRgba::from_hex(0xF3F4F6, 0.8),
            scrollbar_thumb: ColorRgba::from_hex(0x9CA3AF, 0.85),
        }
    }
}
