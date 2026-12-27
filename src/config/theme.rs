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
            bg_window: ColorRgba::from_hex(0x14161B, 1.0),
            bg_surface: ColorRgba::from_hex(0x1A1C22, 1.0),
            bg_toolbar: ColorRgba::from_hex(0x16181D, 1.0),
            bg_tab_inactive: ColorRgba::from_hex(0x121419, 1.0),
            bg_tab_active: ColorRgba::from_hex(0x1A1C22, 1.0),
            bg_row_alt: ColorRgba::from_hex(0x1A1C22, 1.0),
            bg_hover: ColorRgba::from_hex(0xFFFFFF, 0.055),
            bg_selected: ColorRgba::from_hex(0x5E9EFF, 0.20),
            bg_selected_inactive: ColorRgba::from_hex(0x94A3B8, 0.14),
            bg_input: ColorRgba::from_hex(0x0F1115, 1.0),
            border: ColorRgba::from_hex(0xFFFFFF, 0.075),
            border_active: ColorRgba::from_hex(0x5E9EFF, 0.85),
            accent: ColorRgba::from_hex(0x5E9EFF, 1.0),
            text_primary: ColorRgba::from_hex(0xECEEF4, 1.0),
            text_secondary: ColorRgba::from_hex(0x9AA0AE, 1.0),
            text_muted: ColorRgba::from_hex(0x6E7585, 1.0),
            text_folder: ColorRgba::from_hex(0xFBBF24, 1.0),
            text_hidden: ColorRgba::from_hex(0x9AA0AE, 0.58),
            danger: ColorRgba::from_hex(0xF87171, 1.0),
            success: ColorRgba::from_hex(0x34D399, 1.0),
            scrollbar_track: ColorRgba::from_hex(0x000000, 0.0),
            scrollbar_thumb: ColorRgba::from_hex(0x94A3B8, 0.36),
        }
    }

    pub fn light() -> Self {
        Self {
            bg_window: ColorRgba::from_hex(0xF1F3F8, 1.0),
            bg_surface: ColorRgba::from_hex(0xFFFFFF, 1.0),
            bg_toolbar: ColorRgba::from_hex(0xF8F9FC, 1.0),
            bg_tab_inactive: ColorRgba::from_hex(0xECEEF4, 1.0),
            bg_tab_active: ColorRgba::from_hex(0xFFFFFF, 1.0),
            bg_row_alt: ColorRgba::from_hex(0xFFFFFF, 1.0),
            bg_hover: ColorRgba::from_hex(0x0F172A, 0.045),
            bg_selected: ColorRgba::from_hex(0x2563EB, 0.13),
            bg_selected_inactive: ColorRgba::from_hex(0x64748B, 0.14),
            bg_input: ColorRgba::from_hex(0xFFFFFF, 1.0),
            border: ColorRgba::from_hex(0x0F172A, 0.09),
            border_active: ColorRgba::from_hex(0x2563EB, 0.85),
            accent: ColorRgba::from_hex(0x2563EB, 1.0),
            text_primary: ColorRgba::from_hex(0x111827, 1.0),
            text_secondary: ColorRgba::from_hex(0x475569, 1.0),
            text_muted: ColorRgba::from_hex(0x94A3B8, 1.0),
            text_folder: ColorRgba::from_hex(0xD97706, 1.0),
            text_hidden: ColorRgba::from_hex(0x64748B, 0.60),
            danger: ColorRgba::from_hex(0xDC2626, 1.0),
            success: ColorRgba::from_hex(0x059669, 1.0),
            scrollbar_track: ColorRgba::from_hex(0x000000, 0.0),
            scrollbar_thumb: ColorRgba::from_hex(0x64748B, 0.36),
        }
    }
}
