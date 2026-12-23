//! Shared theme palette loader for MiniShell.
//! Reads `%USERPROFILE%\.config\minishell\theme.ini` (falls back to `soft-pink`).

use crate::win32::COLORREF;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn colorref(self) -> COLORREF {
        (self.r as u32) | ((self.g as u32) << 8) | ((self.b as u32) << 16)
    }

    pub const fn bgra(self) -> u32 {
        0xFF00_0000 | ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Rgb,
    pub item_bg: Rgb,
    pub item_hover: Rgb,
    pub item_active: Rgb,
    pub border: Rgb,
    pub text_primary: Rgb,
    pub text_secondary: Rgb,
    pub accent: Rgb,
    pub accent_soft: Rgb,
    pub close_hover: Rgb,
}

impl Palette {
    pub fn preset(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "nord" => Self {
                bg: Rgb::new(46, 52, 64),             // #2e3440
                item_bg: Rgb::new(59, 66, 82),        // #3b4252
                item_hover: Rgb::new(67, 76, 94),     // #434c5e
                item_active: Rgb::new(76, 86, 106),   // #4c566a
                border: Rgb::new(94, 129, 172),       // #5e81ac
                text_primary: Rgb::new(236, 239, 244),// #eceff4
                text_secondary: Rgb::new(165, 178, 198),
                accent: Rgb::new(136, 192, 208),      // #88c0d0
                accent_soft: Rgb::new(129, 161, 193), // #81a1c1
                close_hover: Rgb::new(191, 97, 106),  // #bf616a
            },
            "catppuccin-mocha" | "catppuccin" => Self {
                bg: Rgb::new(30, 30, 46),             // #1e1e2e
                item_bg: Rgb::new(49, 50, 68),        // #313244
                item_hover: Rgb::new(69, 71, 90),     // #45475a
                item_active: Rgb::new(88, 91, 112),   // #585b70
                border: Rgb::new(108, 112, 134),      // #6c7086
                text_primary: Rgb::new(205, 214, 244),// #cdd6f4
                text_secondary: Rgb::new(166, 173, 200),
                accent: Rgb::new(245, 194, 231),      // #f5c2e7
                accent_soft: Rgb::new(203, 166, 247), // #cba6f7
                close_hover: Rgb::new(243, 139, 168), // #f38ba8
            },
            "dracula" => Self {
                bg: Rgb::new(40, 42, 54),             // #282a36
                item_bg: Rgb::new(52, 55, 70),        // #343746
                item_hover: Rgb::new(68, 71, 90),     // #44475a
                item_active: Rgb::new(82, 85, 108),   // #52556c
                border: Rgb::new(98, 114, 164),       // #6272a4
                text_primary: Rgb::new(248, 248, 242),// #f8f8f2
                text_secondary: Rgb::new(162, 172, 200),
                accent: Rgb::new(255, 121, 198),      // #ff79c6
                accent_soft: Rgb::new(189, 147, 249), // #bd93f9
                close_hover: Rgb::new(255, 85, 85),   // #ff5555
            },
            "tokyo-night" | "tokyonight" => Self {
                bg: Rgb::new(26, 27, 38),             // #1a1b26
                item_bg: Rgb::new(36, 40, 59),        // #24283b
                item_hover: Rgb::new(47, 53, 73),     // #2f3549
                item_active: Rgb::new(59, 66, 97),    // #3b4261
                border: Rgb::new(86, 95, 137),        // #565f89
                text_primary: Rgb::new(192, 202, 245),// #c0caf5
                text_secondary: Rgb::new(132, 140, 178),
                accent: Rgb::new(122, 162, 247),      // #7aa2f7
                accent_soft: Rgb::new(187, 154, 247), // #bb9af7
                close_hover: Rgb::new(247, 118, 142), // #f7768e
            },
            "gruvbox-dark" | "gruvbox" => Self {
                bg: Rgb::new(40, 40, 40),             // #282828
                item_bg: Rgb::new(60, 56, 54),        // #3c3836
                item_hover: Rgb::new(80, 73, 69),     // #504945
                item_active: Rgb::new(102, 92, 84),   // #665c54
                border: Rgb::new(124, 111, 100),      // #7c6f64
                text_primary: Rgb::new(235, 219, 178),// #ebdbb2
                text_secondary: Rgb::new(168, 153, 132),
                accent: Rgb::new(250, 189, 47),       // #fabd2f
                accent_soft: Rgb::new(254, 128, 25),  // #fe8019
                close_hover: Rgb::new(204, 36, 29),   // #cc241d
            },
            _ => Self {
                // soft-pink (default)
                bg: Rgb::new(30, 20, 30),             // #1e141e
                item_bg: Rgb::new(42, 27, 41),        // #2a1b29
                item_hover: Rgb::new(50, 32, 49),     // #322031
                item_active: Rgb::new(64, 34, 52),    // #402234
                border: Rgb::new(77, 51, 75),         // #4d334b
                text_primary: Rgb::new(255, 230, 236),// #ffe6ec
                text_secondary: Rgb::new(168, 134, 152), // #a88698
                accent: Rgb::new(255, 179, 198),      // #ffb3c6
                accent_soft: Rgb::new(212, 112, 142), // #d4708e
                close_hover: Rgb::new(138, 48, 72),   // #8a3048
            },
        }
    }
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some(Rgb::new(r, g, b))
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".config").join("minishell").join("theme.ini"))
}

fn load_palette() -> Palette {
    let mut pal = Palette::preset("soft-pink");
    let Some(path) = config_path() else {
        return pal;
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return pal;
    };
    let mut in_colors = false;
    let mut overrides = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with(';') || trimmed.starts_with('#') {
            continue;
        }
        let header = trimmed.split(';').next().unwrap_or("").split('#').next().unwrap_or("").trim();
        if header.starts_with('[') && header.ends_with(']') {
            in_colors = header[1..header.len() - 1].trim().eq_ignore_ascii_case("colors");
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            if !in_colors && key == "theme" {
                let val = v.split(';').next().unwrap_or("").split('#').next().unwrap_or("").trim();
                pal = Palette::preset(val);
            } else if in_colors {
                let val = v.split(';').next().unwrap_or("").trim();
                if let Some(rgb) = parse_hex(val) {
                    overrides.push((key, rgb));
                }
            }
        }
    }
    for (k, rgb) in overrides {
        match k.as_str() {
            "bg" => pal.bg = rgb,
            "item_bg" => pal.item_bg = rgb,
            "item_hover" => pal.item_hover = rgb,
            "item_active" => pal.item_active = rgb,
            "border" => pal.border = rgb,
            "text_primary" => pal.text_primary = rgb,
            "text_secondary" => pal.text_secondary = rgb,
            "accent" => pal.accent = rgb,
            "accent_soft" => pal.accent_soft = rgb,
            "close_hover" => pal.close_hover = rgb,
            _ => {}
        }
    }
    pal
}

static PALETTE: OnceLock<Palette> = OnceLock::new();

#[inline]
pub fn palette() -> &'static Palette {
    PALETTE.get_or_init(load_palette)
}

#[inline] pub fn bg_color() -> Rgb { palette().bg }
#[inline] pub fn item_bg() -> Rgb { palette().item_bg }
#[inline] pub fn item_hover() -> Rgb { palette().item_hover }
#[inline] pub fn item_active() -> Rgb { palette().item_active }
#[inline] pub fn border_color() -> Rgb { palette().border }
#[inline] pub fn text_primary() -> Rgb { palette().text_primary }
#[inline] pub fn text_secondary() -> Rgb { palette().text_secondary }
#[inline] pub fn accent_color() -> Rgb { palette().accent }
#[inline] pub fn accent_soft() -> Rgb { palette().accent_soft }
#[inline] pub fn close_hover() -> Rgb { palette().close_hover }
