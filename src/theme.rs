//! Catppuccin Mocha palette (same as lazyissue) and file icons.
use ratatui::style::Color;
use std::sync::OnceLock;

pub const BASE: Color = Color::Rgb(0x1e, 0x1e, 0x2e);
pub const MANTLE: Color = Color::Rgb(0x18, 0x18, 0x25);
pub const SURFACE0: Color = Color::Rgb(0x31, 0x32, 0x44);
pub const SURFACE1: Color = Color::Rgb(0x45, 0x47, 0x5a);
pub const OVERLAY0: Color = Color::Rgb(0x6c, 0x70, 0x86);
pub const SUBTEXT: Color = Color::Rgb(0xa6, 0xad, 0xc8);
pub const TEXT: Color = Color::Rgb(0xcd, 0xd6, 0xf4);
pub const LAVENDER: Color = Color::Rgb(0xb4, 0xbe, 0xfe);
pub const BLUE: Color = Color::Rgb(0x89, 0xb4, 0xfa);
pub const SAPPHIRE: Color = Color::Rgb(0x74, 0xc7, 0xec);
pub const TEAL: Color = Color::Rgb(0x94, 0xe2, 0xd5);
pub const GREEN: Color = Color::Rgb(0xa6, 0xe3, 0xa1);
pub const YELLOW: Color = Color::Rgb(0xf9, 0xe2, 0xaf);
pub const PEACH: Color = Color::Rgb(0xfa, 0xb3, 0x87);
pub const RED: Color = Color::Rgb(0xf3, 0x8b, 0xa8);
pub const MAUVE: Color = Color::Rgb(0xcb, 0xa6, 0xf7);
pub const PINK: Color = Color::Rgb(0xf5, 0xc2, 0xe7);

/// `a` mixed into `b` by `k` (1.0 = all `a`).
pub fn blend(a: Color, b: Color, k: f32) -> Color {
    match (a, b) {
        (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) => {
            let k = k.clamp(0.0, 1.0);
            let m = |x: u8, y: u8| (y as f32 + (x as f32 - y as f32) * k).round() as u8;
            Color::Rgb(m(r1, r2), m(g1, g2), m(b1, b2))
        }
        _ => {
            if k > 0.5 {
                a
            } else {
                b
            }
        }
    }
}

/// How icons are drawn: Nerd Font glyphs, emoji, or plain ASCII.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum IconStyle {
    #[default]
    Nerd,
    Emoji,
    Ascii,
}

static STYLE: OnceLock<IconStyle> = OnceLock::new();

pub fn set_icon_style(s: IconStyle) {
    let _ = STYLE.set(if std::env::var("LF_NO_ICONS").is_ok() { IconStyle::Ascii } else { s });
}

pub fn icon_style() -> IconStyle {
    *STYLE.get_or_init(|| if std::env::var("LF_NO_ICONS").is_ok() { IconStyle::Ascii } else { IconStyle::Nerd })
}

/// What kind of file this is, by extension: decides icon, color and preview.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Dir,
    Image,
    Video,
    Audio,
    Pdf,
    Archive,
    Code,
    Text,
    Doc,
    Exec,
    Other,
}

pub fn kind_of(name: &str, is_dir: bool) -> Kind {
    if is_dir {
        return Kind::Dir;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "ico" | "svg" | "heic" | "heif" | "avif" | "tga" | "exr" | "hdr" | "qoi" | "jp2" | "j2k" | "j2c" | "jpx" | "jpf" | "jph" | "dcm" | "dicom" => Kind::Image,
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" => Kind::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "wma" => Kind::Audio,
        "pdf" => Kind::Pdf,
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "7z" | "rar" | "zst" | "deb" | "rpm" | "iso" | "dmg" => Kind::Archive,
        "rs" | "c" | "h" | "cpp" | "hpp" | "cc" | "cs" | "go" | "py" | "js" | "ts" | "tsx" | "jsx" | "java" | "kt" | "swift" | "rb" | "php" | "lua"
        | "sh" | "zsh" | "bash" | "fish" | "ps1" | "hlsl" | "glsl" | "wgsl" | "css" | "scss" | "html" | "htm" | "vue" | "svelte" | "sql" | "zig"
        | "nim" | "dart" | "ex" | "exs" | "hs" | "ml" | "clj" | "scala" | "r" | "jl" => Kind::Code,
        "txt" | "md" | "markdown" | "rst" | "log" | "csv" | "tsv" | "json" | "jsonl" | "toml" | "yaml" | "yml" | "xml" | "ini" | "cfg" | "conf"
        | "lock" | "env" | "gitignore" | "editorconfig" => Kind::Text,
        "doc" | "docx" | "odt" | "xls" | "xlsx" | "ods" | "ppt" | "pptx" | "odp" | "rtf" | "epub" | "fig" | "psd" | "blend" | "afdesign" => Kind::Doc,
        "exe" | "msi" | "appimage" | "bin" | "run" => Kind::Exec,
        _ => Kind::Other,
    }
}

/// A family of file colors: one hue, from strong to light.
struct Family {
    strong: Color,
    medium: Color,
    light: Color,
}

/// Media (video, sound, pictures): pink.
const MEDIA: Family = Family { strong: Color::Rgb(0xee, 0x72, 0xb8), medium: Color::Rgb(0xf2, 0x9c, 0xd2), light: Color::Rgb(0xf5, 0xc6, 0xe6) };
/// Text (prose, data, settings): green.
const WORDS: Family = Family { strong: Color::Rgb(0x7c, 0xd6, 0x74), medium: Color::Rgb(0xa6, 0xe3, 0xa1), light: Color::Rgb(0xcb, 0xea, 0xc4) };
/// Code: blue, toward cyan (folders have the plain blue).
const CODE: Family = Family { strong: Color::Rgb(0x45, 0xb4, 0xe8), medium: Color::Rgb(0x7c, 0xc8, 0xee), light: Color::Rgb(0xb2, 0xdf, 0xf3) };
/// Archives and disk images: orange.
const PACKED: Family = Family { strong: Color::Rgb(0xf5, 0x93, 0x5a), medium: Color::Rgb(0xfa, 0xb3, 0x87), light: Color::Rgb(0xf8, 0xd0, 0xb2) };
/// Documents (PDF, office): red.
const PAPERS: Family = Family { strong: Color::Rgb(0xf0, 0x6e, 0x88), medium: Color::Rgb(0xf3, 0x96, 0xab), light: Color::Rgb(0xf2, 0xbd, 0xc8) };

/// The color of a kind of file: its family's middle shade ([`file_color`] picks the shade
/// by the extension).
pub fn kind_color(k: Kind) -> Color {
    match k {
        Kind::Dir => BLUE,
        Kind::Image => MEDIA.medium,
        Kind::Video | Kind::Audio => MEDIA.strong,
        Kind::Pdf => PAPERS.strong,
        Kind::Archive => PACKED.strong,
        Kind::Code => CODE.medium,
        Kind::Text => WORDS.medium,
        Kind::Doc => PAPERS.medium,
        Kind::Exec => YELLOW,
        Kind::Other => SUBTEXT,
    }
}

/// The color of a file's icon: its kind's family (media pink, text green, code blue,
/// archives orange, documents red), strong to light by what it is: video and sound
/// strong, photos medium, GIFs and drawings light; compiled languages strong, scripts
/// medium, shell and markup light; prose strong, data medium, settings and logs light.
pub fn file_color(name: &str, kind: Kind) -> Color {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let e = ext.as_str();
    match kind {
        Kind::Video | Kind::Audio => MEDIA.strong,
        Kind::Image if matches!(e, "gif" | "svg" | "ico") => MEDIA.light,
        Kind::Image => MEDIA.medium,
        Kind::Code if matches!(e, "sh" | "zsh" | "bash" | "fish" | "ps1" | "html" | "htm" | "css" | "scss") => CODE.light,
        Kind::Code if matches!(e, "py" | "js" | "ts" | "tsx" | "jsx" | "rb" | "php" | "lua" | "ex" | "exs" | "clj" | "r" | "jl" | "sql" | "vue" | "svelte") => CODE.medium,
        Kind::Code => CODE.strong,
        Kind::Text if matches!(e, "txt" | "md" | "markdown" | "rst") => WORDS.strong,
        Kind::Text if matches!(e, "csv" | "tsv" | "json" | "jsonl" | "xml" | "yaml" | "yml") => WORDS.medium,
        Kind::Text => WORDS.light,
        Kind::Archive if matches!(e, "iso" | "dmg" | "deb" | "rpm") => PACKED.light,
        Kind::Archive => PACKED.strong,
        // design files are pictures in the making
        Kind::Doc if matches!(e, "psd" | "fig" | "blend" | "afdesign") => MEDIA.strong,
        Kind::Doc if matches!(e, "rtf" | "epub") => PAPERS.light,
        k => kind_color(k),
    }
}

/// The icon of a file or folder. Some well-known names get their own.
pub fn file_icon(name: &str, kind: Kind) -> &'static str {
    match icon_style() {
        IconStyle::Ascii => match kind {
            Kind::Dir => "/",
            _ => " ",
        },
        IconStyle::Emoji => match kind {
            Kind::Dir => "📁",
            Kind::Image => "🖼️",
            Kind::Video => "🎬",
            Kind::Audio => "🎵",
            Kind::Pdf => "📕",
            Kind::Archive => "📦",
            Kind::Code => "📜",
            Kind::Text => "📄",
            Kind::Doc => "📘",
            Kind::Exec => "⚙️",
            Kind::Other => "📄",
        },
        IconStyle::Nerd => {
            let lower = name.to_ascii_lowercase();
            let ext = lower.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
            match (kind, lower.as_str(), ext) {
                (Kind::Dir, ".git", _) => "\u{e5fb}",
                (Kind::Dir, "node_modules", _) => "\u{e5fa}",
                (Kind::Dir, _, _) => "\u{f07b}",
                (_, "cargo.toml" | "cargo.lock", _) => "\u{e7a8}",
                (_, "license" | "license.md" | "license.txt", _) => "\u{f02d}",
                (_, "dockerfile", _) => "\u{f308}",
                (_, _, "rs") => "\u{e7a8}",
                (_, _, "py") => "\u{e73c}",
                (_, _, "js" | "jsx") => "\u{e74e}",
                (_, _, "ts" | "tsx") => "\u{e628}",
                                (_, _, "md" | "markdown") => "\u{e73e}",
                (_, _, "json" | "jsonl") => "\u{e60b}",
                (_, _, "toml" | "yaml" | "yml" | "ini" | "cfg" | "conf") => "\u{e615}",
                (_, _, "sh" | "zsh" | "bash" | "fish") => "\u{f489}",
                (_, _, "html" | "htm") => "\u{e736}",
                (_, _, "css" | "scss") => "\u{e749}",
                (Kind::Image, _, _) => "\u{f03e}",
                (Kind::Video, _, _) => "\u{f03d}",
                (Kind::Audio, _, _) => "\u{f001}",
                (Kind::Pdf, _, _) => "\u{f1c1}",
                (Kind::Archive, _, _) => "\u{f410}",
                (Kind::Code, _, _) => "\u{f121}",
                (Kind::Text, _, _) => "\u{f15c}",
                (Kind::Doc, _, _) => "\u{f1c2}",
                (Kind::Exec, _, _) => "\u{f489}",
                (Kind::Other, _, _) => "\u{f016}",
            }
        }
    }
}

pub struct Icons {
    pub search: &'static str,
    pub filter: &'static str,
    pub link: &'static str,
    pub warn: &'static str,
    /// The pointed end of a tab (the space's name in the list's title).
    pub point: &'static str,
    /// An external drive (a USB stick, a card, a disk), before its name in the path.
    pub drive: &'static str,
}

const NERD: Icons = Icons {
    search: "\u{f422}",
    filter: "\u{f422}",
    link: "\u{f0337}", // (a level chain; f0c1 leans)
    warn: "\u{f071}",
    point: "\u{e0b0}",
    drive: "\u{f287}",
};

const PLAIN: Icons = Icons { search: "/", filter: ">", link: "@", warn: "!", point: "▌", drive: "" };

pub fn icons() -> &'static Icons {
    if icon_style() == IconStyle::Nerd { &NERD } else { &PLAIN }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension() {
        assert_eq!(kind_of("a.PNG", false), Kind::Image);
        assert_eq!(kind_of("movie.mkv", false), Kind::Video);
        assert_eq!(kind_of("main.rs", false), Kind::Code);
        assert_eq!(kind_of("README", false), Kind::Other);
        assert_eq!(kind_of("photos.jpg", true), Kind::Dir);
    }

    #[test]
    fn blend_ends() {
        assert_eq!(blend(TEXT, BASE, 1.0), TEXT);
        assert_eq!(blend(TEXT, BASE, 0.0), BASE);
    }
}
