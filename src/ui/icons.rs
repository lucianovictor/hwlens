#![allow(dead_code)]
//! Phosphor icon font (MIT, vendored in assets/fonts) — line icons with a uniform
//! stroke used everywhere in the UI instead of emoji.

pub const FONT: &[u8] = include_bytes!("../../assets/fonts/Phosphor.ttf");

pub const HOUSE: &str = "\u{E2C2}";
pub const THERMOMETER: &str = "\u{E5C6}";
pub const CPU: &str = "\u{E610}";
pub const GPU: &str = "\u{E612}";
pub const MEMORY: &str = "\u{E9C4}";
pub const DRIVE: &str = "\u{E29E}";
pub const NETWORK: &str = "\u{EDDE}";
pub const WIFI: &str = "\u{E4EA}";
pub const DESKTOP: &str = "\u{E560}";
pub const MONITOR: &str = "\u{E32E}";
pub const STETHOSCOPE: &str = "\u{E7EA}";
pub const GEAR: &str = "\u{E272}";
pub const LIGHTNING: &str = "\u{E2DE}";
pub const FAN: &str = "\u{E9F2}";
pub const BATTERY: &str = "\u{E0C2}";
pub const PLUG: &str = "\u{E946}";
pub const TIMER: &str = "\u{E492}";
pub const GAUGE: &str = "\u{E628}";
pub const CHART_BAR: &str = "\u{E150}";
pub const CHART_LINE: &str = "\u{E154}";
pub const ARROWS_DOWN_UP: &str = "\u{E098}";
pub const ARROW_DOWN: &str = "\u{E03E}";
pub const ARROW_UP: &str = "\u{E08E}";
pub const WARNING: &str = "\u{E4E0}";
pub const BELL: &str = "\u{E0CE}";
pub const LOCK: &str = "\u{E2FA}";
pub const LOCK_OPEN: &str = "\u{E306}";
pub const PIN: &str = "\u{E3E2}";
pub const PUZZLE: &str = "\u{E596}";
pub const PENCIL: &str = "\u{E3B4}";
pub const EYE: &str = "\u{E220}";
pub const EYE_SLASH: &str = "\u{E224}";
pub const RESET: &str = "\u{E1A0}";
pub const REFRESH: &str = "\u{E036}";
pub const RECORD: &str = "\u{E3EE}";
pub const STOP: &str = "\u{E46C}";
pub const SAVE: &str = "\u{E248}";
pub const FILE_TEXT: &str = "\u{E23A}";
pub const SEARCH: &str = "\u{E30C}";
pub const CARET_DOWN: &str = "\u{E136}";
pub const CARET_RIGHT: &str = "\u{E13A}";
pub const CARET_UP: &str = "\u{E13C}";
pub const CLOCK: &str = "\u{E19A}";
pub const HASH: &str = "\u{E2A2}";
pub const SIGNAL: &str = "\u{E142}";
pub const MOON: &str = "\u{E330}";
pub const SUN: &str = "\u{E472}";
pub const CHECK: &str = "\u{E184}";
pub const HOURGLASS: &str = "\u{E2B2}";
pub const SPEAKER: &str = "\u{E44A}";
pub const USB: &str = "\u{E956}";
pub const TREE: &str = "\u{E67C}";
pub const SQUARES: &str = "\u{E464}";
pub const WRENCH: &str = "\u{E5D4}";

/// Maps the emoji kept in the hardware tree (also used in text/HTML reports)
/// to the matching line icon.
pub fn for_node(emoji: &str) -> &'static str {
    match emoji {
        "🖥" => DESKTOP,
        "🔲" => CPU,
        "🎮" => GPU,
        "🧠" | "▬" => MEMORY,
        "💾" => DRIVE,
        "🌐" => NETWORK,
        "🔋" => BATTERY,
        "🔌" => PLUG,
        "🔊" => SPEAKER,
        "🖵" => MONITOR,
        "🚌" => TREE,
        "🟩" => SQUARES,
        _ => SQUARES,
    }
}
