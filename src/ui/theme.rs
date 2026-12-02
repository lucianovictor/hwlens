//! Visual design: dark (primary) and light palettes, category colors and fonts
//! (Inter for UI text, JetBrains Mono for metrics), following the HWLens design.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};

#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub bg: Color32,
    pub sidebar: Color32,
    pub card: Color32,
    pub card_hi: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    pub accent: Color32,
    pub nav_sel: Color32,
    pub grid: Color32,
    pub group_bg: Color32,
}

pub const DARK: Pal = Pal {
    dark: true,
    bg: Color32::from_rgb(10, 15, 26),
    sidebar: Color32::from_rgb(13, 20, 34),
    card: Color32::from_rgb(17, 25, 41),
    card_hi: Color32::from_rgb(22, 33, 53),
    border: Color32::from_rgb(30, 42, 64),
    text: Color32::from_rgb(226, 234, 245),
    weak: Color32::from_rgb(132, 148, 172),
    accent: Color32::from_rgb(34, 211, 238),
    nav_sel: Color32::from_rgb(21, 45, 78),
    grid: Color32::from_rgb(28, 39, 60),
    group_bg: Color32::from_rgb(20, 31, 52),
};

pub const LIGHT: Pal = Pal {
    dark: false,
    bg: Color32::from_rgb(243, 246, 251),
    sidebar: Color32::from_rgb(255, 255, 255),
    card: Color32::from_rgb(255, 255, 255),
    card_hi: Color32::from_rgb(246, 249, 253),
    border: Color32::from_rgb(223, 230, 240),
    text: Color32::from_rgb(15, 23, 42),
    weak: Color32::from_rgb(100, 116, 139),
    accent: Color32::from_rgb(14, 165, 233),
    nav_sel: Color32::from_rgb(224, 242, 254),
    grid: Color32::from_rgb(232, 237, 245),
    group_bg: Color32::from_rgb(234, 241, 251),
};

pub fn pal(dark: bool) -> Pal {
    if dark { DARK } else { LIGHT }
}

// Category colors (design system swatches).
pub const CPU: Color32 = Color32::from_rgb(56, 189, 248);
pub const GPU: Color32 = Color32::from_rgb(74, 222, 128);
pub const RAM: Color32 = Color32::from_rgb(167, 139, 250);
pub const STORAGE: Color32 = Color32::from_rgb(251, 191, 36);
pub const NETWORK: Color32 = Color32::from_rgb(34, 211, 238);
pub const TEMP: Color32 = Color32::from_rgb(251, 146, 60);
pub const POWER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ALERT: Color32 = Color32::from_rgb(244, 63, 94);
pub const OK: Color32 = Color32::from_rgb(34, 197, 94);

/// Font family for metric values (JetBrains Mono).
pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Semibold UI font (Inter SemiBold when available).
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn apply(ctx: &egui::Context, p: Pal, size: f32) {
    let mut v = if p.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.card;
    v.window_stroke = Stroke::new(1.0, p.border);
    v.extreme_bg_color = if p.dark { Color32::from_rgb(8, 12, 21) } else { Color32::from_rgb(248, 250, 253) };
    v.faint_bg_color = p.card_hi;
    v.selection.bg_fill = p.accent.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, p.accent);
    v.hyperlink_color = p.accent;
    v.window_corner_radius = CornerRadius::same(10);
    v.menu_corner_radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    w.noninteractive.bg_fill = p.card;
    w.noninteractive.weak_bg_fill = p.card;
    w.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    w.noninteractive.fg_stroke = Stroke::new(1.0, p.text);
    for (s, fill) in [(&mut w.inactive, p.card_hi), (&mut w.hovered, p.nav_sel), (&mut w.active, p.nav_sel), (&mut w.open, p.nav_sel)] {
        s.bg_fill = fill;
        s.weak_bg_fill = fill;
        s.corner_radius = CornerRadius::same(6);
        s.fg_stroke = Stroke::new(1.0, p.text);
    }
    w.inactive.bg_stroke = Stroke::new(1.0, p.border);
    w.hovered.bg_stroke = Stroke::new(1.0, p.accent.gamma_multiply(0.6));
    w.active.bg_stroke = Stroke::new(1.0, p.accent);
    ctx.set_visuals_of(if p.dark { egui::Theme::Dark } else { egui::Theme::Light }, v);
    ctx.set_theme(if p.dark { egui::Theme::Dark } else { egui::Theme::Light });

    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::new(size - 2.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(size, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(size, FontFamily::Proportional)),
            (TextStyle::Heading, semibold(size + 7.0)),
            (TextStyle::Monospace, mono(size)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(8.0, 4.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.interaction.selectable_labels = false;
    });
}

/// Finds a system font file with fontconfig; only accepts it if the family matches.
fn fc_font(pattern: &str, family_must_contain: &str) -> Option<(Vec<u8>, u32)> {
    let out = std::process::Command::new("fc-match").args(["-f", "%{file}|%{index}|%{family}", pattern]).output().ok()?;
    let s = String::from_utf8(out.stdout).ok()?;
    let mut it = s.splitn(3, '|');
    let (file, index, family) = (it.next()?, it.next()?, it.next()?);
    if !family.to_lowercase().contains(&family_must_contain.to_lowercase()) {
        return None;
    }
    Some((std::fs::read(file).ok()?, index.parse().unwrap_or(0)))
}

fn first_font(candidates: &[(&str, &str)]) -> Option<(Vec<u8>, u32)> {
    candidates.iter().find_map(|(p, f)| fc_font(p, f))
}

/// Installs Inter / JetBrains Mono (or close system fallbacks) in front of egui's fonts,
/// keeping egui's own fonts as fallbacks for symbols and emoji.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, data: Option<(Vec<u8>, u32)>, family: FontFamily| {
        if let Some((bytes, index)) = data {
            let mut fd = egui::FontData::from_owned(bytes);
            fd.index = index;
            fonts.font_data.insert(name.into(), std::sync::Arc::new(fd));
            fonts.families.entry(family).or_default().insert(0, name.into());
            true
        } else {
            false
        }
    };
    let sans = first_font(&[("Inter:style=Regular", "Inter"), ("Noto Sans:style=Regular", "Noto Sans")]);
    let sans_sb = first_font(&[("Inter:style=SemiBold", "Inter"), ("Noto Sans:style=SemiBold", "Noto Sans"), ("Noto Sans:style=Bold", "Noto Sans")]);
    let mono_f = first_font(&[
        ("JetBrains Mono:style=Regular", "JetBrains"),
        ("JetBrainsMono Nerd Font Mono:style=Regular", "JetBrains"),
        ("JetBrainsMono Nerd Font:style=Regular", "JetBrains"),
    ]);
    add("ui-sans", sans, FontFamily::Proportional);
    add("ui-mono", mono_f, FontFamily::Monospace);

    // "semibold" family: semibold face first, then the regular proportional chain.
    let mut chain = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some((bytes, index)) = sans_sb {
        let mut fd = egui::FontData::from_owned(bytes);
        fd.index = index;
        fonts.font_data.insert("ui-semibold".into(), std::sync::Arc::new(fd));
        chain.insert(0, "ui-semibold".into());
    }
    fonts.families.insert(FontFamily::Name("semibold".into()), chain);

    // Icon font: right after the text font in every family so icons resolve from
    // Phosphor before egui's emoji fonts. (The Nerd Font used for metrics also
    // uses the private-use area, so icons are never placed inside mono text.)
    fonts.font_data.insert("phosphor".into(), std::sync::Arc::new(egui::FontData::from_static(super::icons::FONT)));
    for fam in [FontFamily::Proportional, FontFamily::Name("semibold".into()), FontFamily::Monospace] {
        let keys = fonts.families.entry(fam).or_default();
        let at = keys.len().min(1);
        keys.insert(at, "phosphor".into());
    }
    ctx.set_fonts(fonts);
}
