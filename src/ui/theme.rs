use std::{path::PathBuf, process::Command, sync::OnceLock};

use gpui::{App, Rgba, SharedString, rgb, rgba};

/// The colour tokens. Every colour in the UI reads from here.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Header, sidebar, footer and keycap chip background.
    pub chrome: Rgba,
    /// Main panel and dialog background.
    pub surface: Rgba,
    /// Raised controls: keys, the close button.
    pub raised: Rgba,
    pub line: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub accent: Rgba,
    /// Text and icons drawn on `accent`.
    pub onaccent: Rgba,
    pub selected: Rgba,
    /// Text on `selected`.
    pub seltext: Rgba,
    pub warn: Rgba,
    pub warnbg: Rgba,
    /// "On" status dots.
    pub ok: Rgba,
    /// The ring around the D-pad and the OK button, and activity tile backgrounds.
    pub well: Rgba,
    /// The D-pad disc.
    pub pad: Rgba,
    /// The 2 px bottom edge under keycaps.
    pub edge: Rgba,
    /// Dims the window behind a dialog.
    pub scrim: Rgba,
    pub font: SharedString,
    /// Dark surfaces; drives gpui-component's light or dark base theme.
    pub dark: bool,
}

/// What the desktop says, read once at startup by [`probe`].
#[derive(Clone, Debug, Default)]
pub struct System {
    /// The portal's colour scheme: `Some(true)` dark, `Some(false)` light or no preference, `None`
    /// when no portal answered.
    pub dark: Option<bool>,
    /// The UI font family the portal names (GNOME's or KDE's setting), installed.
    pub portal_font: Option<String>,
}

/// Fonts found without the portal, so a portal that hangs never holds them up.
#[derive(Clone, Debug, Default)]
pub struct Fonts {
    /// KDE's configured font, else what fontconfig resolves `sans-serif` to, installed.
    pub ui: Option<String>,
    /// The family fontconfig resolves `monospace` to (Omarchy sets it), installed.
    pub mono: Option<String>,
}

static SYSTEM: OnceLock<System> = OnceLock::new();
static FONTS: OnceLock<Fonts> = OnceLock::new();

/// The portal's answer once it has arrived.
pub fn system() -> Option<&'static System> {
    SYSTEM.get()
}

/// Asks the desktop portal for the colour scheme and UI font, and records the answer for
/// [`system`]. Fonts are resolved separately by [`probe_fonts`]. `installed` is GPUI's font list:
/// GPUI matches families by exact name, so only an installed family is worth naming.
pub async fn probe(installed: Vec<String>) {
    let (dark, font) = portal().await;
    let _ = SYSTEM.set(System {
        dark,
        portal_font: font.filter(|family| installed.contains(family)),
    });
}

/// Finds the UI and monospace fonts from KDE's settings file and fontconfig. Both may be missing
/// (inside a Flatpak there is no kdeglobals and maybe no `fc-match`): then GPUI's own stack is used.
pub fn probe_fonts(installed: &[String]) {
    let usable = |family: Option<String>| family.filter(|family| installed.contains(family));
    let _ = FONTS.set(Fonts {
        ui: usable(kde_font()).or_else(|| usable(fc_match("sans-serif"))),
        mono: usable(fc_match("monospace")),
    });
}

/// The portal has answered (or given up) and the fonts are known.
pub fn probed() -> bool {
    SYSTEM.get().is_some() && FONTS.get().is_some()
}

async fn portal() -> (Option<bool>, Option<String>) {
    use ashpd::desktop::settings::{ColorScheme, Settings};
    let Ok(settings) = Settings::new().await else {
        return (None, None);
    };
    let dark = settings
        .color_scheme()
        .await
        .ok()
        .map(|scheme| scheme == ColorScheme::PreferDark);
    // GNOME and the GTK portal: "Adwaita Sans 11". KDE: "Noto Sans,10,-1,5,…".
    let font = match settings
        .read::<String>("org.gnome.desktop.interface", "font-name")
        .await
    {
        Ok(name) => Some(strip_size(&name)),
        Err(_) => settings
            .read::<String>("org.kde.kdeglobals.General", "font")
            .await
            .ok()
            .map(|name| kde_family(&name)),
    };
    (dark, font.filter(|name| !name.is_empty()))
}

/// "Adwaita Sans 11" -> "Adwaita Sans".
pub(super) fn strip_size(name: &str) -> String {
    let name = name.trim();
    match name.rsplit_once(' ') {
        Some((family, size)) if size.parse::<f32>().is_ok() => family.trim().to_owned(),
        _ => name.to_owned(),
    }
}

/// "Noto Sans,10,-1,5,50,0,0,0,0,0" -> "Noto Sans".
pub(super) fn kde_family(value: &str) -> String {
    value
        .split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// `font=` in the `[General]` group of KDE's kdeglobals, when the file exists.
fn kde_font() -> Option<String> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    let text = std::fs::read_to_string(config.join("kdeglobals")).ok()?;
    let mut general = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        } else if general && let Some(value) = line.strip_prefix("font=") {
            return Some(kde_family(value)).filter(|family| !family.is_empty());
        }
    }
    None
}

fn fc_match(pattern: &str) -> Option<String> {
    let output = Command::new("fc-match")
        .args(["-f", "%{family[0]}", pattern])
        .output()
        .ok()?;
    let family = String::from_utf8(output.stdout).ok()?;
    (output.status.success() && !family.trim().is_empty()).then(|| family.trim().to_owned())
}

impl Theme {
    pub fn dark() -> Self {
        Self {
            chrome: rgb(0x222730),
            surface: rgb(0x2e3440),
            raised: rgb(0x3b4252),
            line: rgb(0x434c5e),
            text: rgb(0xe5e9f0),
            dim: rgb(0xadb5c4),
            accent: rgb(0x98bcdf),
            onaccent: rgb(0x191c23),
            selected: rgb(0x37465b),
            seltext: rgb(0xa9cbec),
            warn: rgb(0xff9599),
            warnbg: rgb(0x3a2930),
            ok: rgb(0xa3be8c),
            well: rgb(0x191c23),
            pad: rgb(0x434c5e),
            edge: rgb(0x171b22),
            scrim: rgba(0x0a0c129e),
            font: ui_font(),
            dark: true,
        }
    }

    pub fn light() -> Self {
        Self {
            chrome: rgb(0xe5e9f0),
            surface: rgb(0xf4f6fa),
            raised: rgb(0xffffff),
            line: rgb(0xcfd6e2),
            text: rgb(0x2e3440),
            dim: rgb(0x586377),
            accent: rgb(0x355f93),
            onaccent: rgb(0xffffff),
            selected: rgb(0xd5e0ef),
            seltext: rgb(0x24477a),
            warn: rgb(0xb3261e),
            warnbg: rgb(0xf6dedd),
            ok: rgb(0x3d7a3a),
            well: rgb(0xc5cedb),
            pad: rgb(0xdfe5ee),
            edge: rgb(0xb8c2d1),
            scrim: rgba(0x2e344061),
            font: ui_font(),
            dark: false,
        }
    }

    /// `ROOMIE_THEME=light|dark` when set (for tests and screenshots), else the active Omarchy
    /// theme when there is one, else the system preference (`system_dark`).
    pub fn load(system_dark: bool) -> Self {
        match std::env::var("ROOMIE_THEME").as_deref() {
            Ok("light") => return Self::light(),
            Ok("dark") => return Self::dark(),
            _ => {}
        }
        let omarchy = std::env::var_os("HOME")
            .map(PathBuf::from)
            .and_then(|home| {
                std::fs::read_to_string(home.join(".local/state/omarchy/current/theme/colors.toml"))
                    .ok()
            })
            .and_then(|source| source.parse::<toml::Table>().ok());
        match omarchy {
            Some(table) => Self::omarchy(&table),
            None if system_dark => Self::dark(),
            None => Self::light(),
        }
    }

    /// Maps an Omarchy colors.toml. Tokens it has no key for are mixed from its colours, and every
    /// text colour is nudged until it reads at 4.5:1 on the colour it sits on.
    pub(super) fn omarchy(table: &toml::Table) -> Self {
        let color = |key: &str| {
            table
                .get(key)
                .and_then(toml::Value::as_str)
                .and_then(|value| value.strip_prefix('#'))
                .filter(|value| value.len() == 6)
                .and_then(|value| u32::from_str_radix(value, 16).ok())
                .map(rgb)
        };
        let surface = color("background").unwrap_or(Self::dark().surface);
        let dark = luminance(surface) < 0.4;
        let base = if dark { Self::dark() } else { Self::light() };
        let text = color("foreground").unwrap_or(base.text);
        let line = color("lighter_background").unwrap_or_else(|| mix(surface, text, 0.12));
        let chrome = color("dark_background").unwrap_or_else(|| mix(surface, BLACK, 0.2));
        let well = color("darker_background").unwrap_or_else(|| mix(surface, BLACK, 0.4));
        let accent = color("accent").or(color("color4")).unwrap_or(base.accent);
        let selected = color("selection").unwrap_or_else(|| mix(surface, accent, 0.25));
        let raised = mix(surface, line, 0.5);
        let warn = color("color1").unwrap_or(base.warn);
        let warnbg = mix(surface, warn, 0.15);
        Self {
            chrome,
            surface,
            raised,
            line,
            text: readable(text, raised),
            dim: readable(color("light_foreground").unwrap_or(base.dim), chrome),
            accent,
            onaccent: readable(well, accent),
            selected,
            seltext: readable(accent, selected),
            warn: readable(warn, warnbg),
            warnbg,
            ok: color("color2").unwrap_or(base.ok),
            well,
            pad: line,
            edge: mix(well, BLACK, 0.3),
            scrim: Rgba { a: 0.62, ..well },
            font: mono_font(),
            dark,
        }
    }

    /// Points gpui-component's own theme (text inputs, tooltips, scrollbars, the client-side
    /// window border) at the same colours and font.
    pub fn apply_to_components(&self, cx: &mut App) {
        use gpui_component::{Theme as Components, ThemeMode};
        let mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        if Components::global(cx).mode != mode {
            Components::change(mode, None, cx);
        }
        Components::update(cx, |components| {
            components.font_family = self.font.clone();
            components.background = self.surface.into();
            components.foreground = self.text.into();
            components.border = self.line.into();
            components.input = self.line.into();
            components.ring = self.accent.into();
            components.caret = self.text.into();
            components.selection = Rgba {
                a: 0.5,
                ..self.accent
            }
            .into();
            components.muted = self.raised.into();
            components.muted_foreground = self.dim.into();
            components.popover = self.raised.into();
            components.popover_foreground = self.text.into();
            components.accent = self.selected.into();
            components.accent_foreground = self.seltext.into();
            components.primary = self.accent.into();
            components.primary_foreground = self.onaccent.into();
            components.list_active = self.selected.into();
            components.scrollbar = Rgba {
                a: 0.0,
                ..self.surface
            }
            .into();
            components.scrollbar_thumb = self.line.into();
            components.scrollbar_thumb_hover = self.dim.into();
            components.title_bar = self.chrome.into();
            components.window_border = self.line.into();
        });
    }
}

/// The user's UI font, or GPUI's own system-font stack when none could be named.
fn ui_font() -> SharedString {
    system()
        .and_then(|system| system.portal_font.clone())
        .or_else(|| FONTS.get().and_then(|fonts| fonts.ui.clone()))
        .map_or(".SystemUIFont".into(), Into::into)
}

/// The user's monospace font (Omarchy sets fontconfig's), else the UI font.
fn mono_font() -> SharedString {
    FONTS
        .get()
        .and_then(|fonts| fonts.mono.clone())
        .map_or_else(ui_font, Into::into)
}

const BLACK: Rgba = Rgba {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
};
const WHITE: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 1.0,
};

fn mix(from: Rgba, to: Rgba, amount: f32) -> Rgba {
    let blend = |a: f32, b: f32| a + (b - a) * amount;
    Rgba {
        r: blend(from.r, to.r),
        g: blend(from.g, to.g),
        b: blend(from.b, to.b),
        a: 1.0,
    }
}

/// WCAG relative luminance.
fn luminance(color: Rgba) -> f32 {
    let channel = |c: f32| {
        if c <= 0.039_28 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

/// WCAG contrast ratio, 1 to 21.
pub(super) fn contrast(a: Rgba, b: Rgba) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `color`, moved toward white or black (away from `background`) just far enough to reach 4.5:1.
fn readable(color: Rgba, background: Rgba) -> Rgba {
    let target = if luminance(background) < 0.18 {
        WHITE
    } else {
        BLACK
    };
    (0..=20)
        .map(|step| mix(color, target, step as f32 / 20.0))
        .find(|candidate| contrast(*candidate, background) >= 4.5)
        .unwrap_or(target)
}

#[cfg(test)]
#[path = "../../tests/unit/theme.rs"]
mod tests;
